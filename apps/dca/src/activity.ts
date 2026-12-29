// A single visible History panel owns the shell's one live traversal.
export type Filter = { kind?: "allowed" | "blocked" | "change"; search?: string };

type Event = {
  id: string;
  first: number;
  last: number;
  count: number;
} & (
  | { kind: "change"; change: string }
  | {
      kind: "allowed" | "blocked";
      target: { kind: "application" | "container"; id: string };
      destination?: string;
      domain?: string;
      reason?: string;
    }
);

export type Request =
  | { op: "activity"; filter: Filter; before?: string; limit: number }
  | { op: "activity_changes"; cursor: string; limit: number }
  | { op: "activity_close" };

export type Reply = { generation: string } & (
  | { entries: Event[]; older_cursor: string | null; changes_cursor: string | null }
  | { upserts: Event[]; deleted: string[]; has_more: boolean; changes_cursor: string }
);

export type Display =
  | { phase: "loading" }
  | { phase: "error"; message: string }
  | { phase: "ready"; rows: Event[]; older: boolean; historical: boolean; reset: boolean };

type Transport = (request: Request) => Promise<Reply | null>;

const limit = 50;
const tooLarge = "Too many changes. Narrow the search or refresh history.";

// Keep one historical page plus live updates, never a cache of older pages.
// A retained deletion wins over stale pages and repeated updates for this ID.
export class Feed {
  private generation?: string;
  private page = new Map<string, Event>();
  private updates = new Map<string, Event>();
  private deleted = new Set<string>();
  private batches = 0;
  historical = false;
  older?: string;
  changes?: string;

  apply(reply: Reply) {
    if (this.generation && this.generation !== reply.generation) throw new Error("cursor_reset");
    this.generation = reply.generation;
    if ("entries" in reply) {
      this.historical = Boolean(this.older);
      this.page.clear();
      for (const row of reply.entries) {
        if (!this.deleted.has(row.id) && !this.updates.has(row.id)) this.page.set(row.id, row);
      }
      this.older = reply.older_cursor ?? undefined;
      // Only the first page supplies the delta cursor.
      this.changes ??= reply.changes_cursor ?? undefined;
      if (!this.changes) throw new Error("unsupported");
    } else {
      this.update(reply);
    }
    return this.rows();
  }

  private update(reply: Extract<Reply, { upserts: Event[] }>) {
    this.changes = reply.changes_cursor;
    this.batches = reply.has_more ? this.batches + 1 : 0;
    for (const id of reply.deleted) {
      this.deleted.add(id);
      this.page.delete(id);
      this.updates.delete(id);
    }
    for (const row of reply.upserts) {
      this.page.delete(row.id);
      if (!this.deleted.has(row.id)) this.updates.set(row.id, row);
    }
  }

  private rows() {
    const rows = [...this.page.values(), ...this.updates.values()];
    if (
      rows.length + this.deleted.size > 512 ||
      this.batches > 8 ||
      JSON.stringify([rows, ...this.deleted]).length > 256_000
    )
      throw new Error("capacity");
    return rows.sort((a, b) => b.last - a.last || a.id.localeCompare(b.id));
  }
}

type View = {
  filter: Filter;
  feed: Feed;
  publish: (state: Display) => void;
  reset: boolean;
  sent: boolean;
  paging?: boolean;
  next?: "first" | "older" | "changes";
};

function errorCode(error: unknown) {
  if (error instanceof Error) return error.message;
  return error && typeof error === "object" && "code" in error ? error.code : null;
}

function failure(code: unknown) {
  switch (code) {
    case "permission_denied":
      return "Access denied. Ask an administrator for Activity read access.";
    case "invalid_request":
    case "invalid_response":
    case "unsupported":
      return "Device history requires a Palladium update with live Activity support.";
    case "stale_read":
      return "Access or firewall settings changed. Refresh to check access.";
    case "cursor_reset":
      return "History expired or was cleared. Refresh to start again.";
    case "capacity":
      return tooLarge;
    case "timeout":
      return "Palladium took too long to respond. Refresh to try again.";
    default:
      return "Cannot read Activity. Check that the local Palladium service is running.";
  }
}

export class ActivityReader {
  private view?: View;
  private reading = false;
  private closing = false;
  private closeAgain = false;
  private timer?: ReturnType<typeof setTimeout>;
  private readonly send: Transport;

  constructor(send: Transport) {
    this.send = send;
  }

  start(filter: Filter, publish: View["publish"], reset = false) {
    this.stop();
    this.view = { filter, publish, reset, sent: false, feed: new Feed(), next: "first" };
    publish({ phase: "loading" });
    this.deadline();
    void this.read();
  }

  stop() {
    clearTimeout(this.timer);
    const old = this.view;
    this.view = undefined;
    if (!old) return;
    old.feed = new Feed();
    old.filter = {};
    if (old.sent) this.close();
  }

  private close() {
    if (this.closing) {
      this.closeAgain = true;
      return;
    }
    this.closing = true;
    const finished = () => {
      this.closing = false;
      if (this.closeAgain) {
        this.closeAgain = false;
        this.close();
      } else void this.read();
    };
    this.send({ op: "activity_close" }).then(finished, finished);
  }

  older() {
    const view = this.view;
    if (!view?.feed.older || view.paging) return;
    view.paging = true;
    view.publish({ phase: "loading" });
    if (this.reading) return;
    view.next = "older";
    void this.read();
  }

  private fail(code: unknown) {
    const view = this.view;
    this.stop();
    view?.publish({ phase: "error", message: failure(code) });
  }

  private deadline() {
    clearTimeout(this.timer);
    const view = this.view;
    this.timer = setTimeout(() => {
      if (this.view === view) this.fail("timeout");
    }, 5000);
  }

  private receive(view: View, reply: Reply | null) {
    if (!reply) throw new Error("invalid_response");
    const rows = view.feed.apply(reply);
    clearTimeout(this.timer);
    if ("has_more" in reply && (reply.has_more || view.paging)) {
      view.publish({ phase: "loading" });
      view.next = reply.has_more ? "changes" : "older";
      return;
    }
    view.paging = false;
    view.publish({
      phase: "ready",
      rows,
      older: Boolean(view.feed.older),
      historical: view.feed.historical,
      reset: view.reset,
    });
    this.timer = setTimeout(() => {
      view.next = "changes";
      void this.read();
    }, 3000);
  }

  // At most one page and one cancellation in progress. Replacing a view
  // only changes the latest pending first page. Late replies cannot publish.
  private async read() {
    const view = this.view;
    if (!view?.next || this.reading || this.closing) return;
    const next = view.next;
    view.next = undefined;
    this.reading = true;
    view.sent = true;
    this.deadline();
    try {
      const reply = await this.send(
        next === "changes" && view.feed.changes
          ? { op: "activity_changes", cursor: view.feed.changes, limit }
          : { op: "activity", filter: view.filter, before: view.feed.older, limit }
      );
      if (view !== this.view) {
        // A close may have reached the shell before this request.
        this.close();
        return;
      }
      this.receive(view, reply);
    } catch (error) {
      if (view !== this.view) return;
      const code = errorCode(error);
      if (code === "cursor_reset" && next !== "first" && !view.reset)
        this.start(view.filter, view.publish, true);
      else this.fail(code);
    } finally {
      this.reading = false;
      void this.read();
    }
  }
}

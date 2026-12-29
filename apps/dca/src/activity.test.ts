import { ActivityReader, type Display, Feed, type Reply, type Request } from "@app/activity";
import { afterEach, beforeEach, expect, rs, test } from "@rstest/core";

const record = (id: string, count = 1) =>
  ({
    id,
    kind: "blocked",
    first: 1,
    last: count,
    count,
    target: { kind: "application", id: "example-browser" },
    reason: "app",
  }) as const;

const page = {
  generation: "g",
  entries: [record("2")],
  older_cursor: "older",
  changes_cursor: "live",
};
const delta = {
  generation: "g",
  upserts: [record("2", 2)],
  deleted: ["1"],
  has_more: false,
  changes_cursor: "next",
};

test("live folds and tombstones win over older pages and repeated records", () => {
  const feed = new Feed();
  feed.apply(page);
  feed.apply({ ...delta, upserts: [record("2"), record("2", 3), record("1")] });
  const older = feed.apply({
    ...page,
    entries: [record("1"), record("2"), record("3")],
    older_cursor: null,
    changes_cursor: null,
  });
  expect(older).toEqual([record("2", 3), record("3")]);
  expect(feed.changes).toBe("next");
  expect(feed.older).toBeUndefined();
  expect(feed.apply({ ...delta, deleted: ["2"], upserts: [record("1"), record("2")] })).toEqual([
    record("3"),
  ]);
  expect(() => feed.apply({ ...delta, generation: "other" })).toThrow("cursor_reset");
});

test("bounds one historical page, tombstones, bytes and catch-up work", () => {
  const feed = new Feed();
  feed.apply(page);
  expect(feed.apply({ ...page, entries: [record("1")], changes_cursor: null })).toEqual([
    record("1"),
  ]);
  expect(() =>
    feed.apply({ ...delta, deleted: Array.from({ length: 513 }, (_, i) => String(i)) })
  ).toThrow("capacity");
  expect(() => new Feed().apply({ ...page, entries: [record("a".repeat(256_001))] })).toThrow(
    "capacity"
  );
  const backlog = new Feed();
  backlog.apply(page);
  expect(() => {
    for (let i = 0; i < 9; i++)
      backlog.apply({ ...delta, changes_cursor: String(i), has_more: true });
  }).toThrow("capacity");
});

beforeEach(() => {
  rs.useFakeTimers();
});
afterEach(() => {
  rs.useRealTimers();
});

function harness() {
  const calls: Request[] = [];
  const views: Display[] = [];
  let resolve: (reply: Reply | null) => void = () => {};
  let reject: (error: unknown) => void = () => {};
  const reader = new ActivityReader(async (request) => {
    calls.push(request);
    if (request.op === "activity_close") return null;
    return new Promise<Reply | null>((ok, fail) => {
      resolve = ok;
      reject = fail;
    });
  });
  const start = (search?: string) =>
    reader.start({ kind: "blocked", search }, (view) => views.push(view));
  const reply = async (result: Reply) => {
    resolve(result);
    await rs.advanceTimersByTimeAsync(0);
  };
  const fail = async (code: string) => {
    reject({ code, message: "secret" });
    await rs.advanceTimersByTimeAsync(0);
  };
  return { reader, calls, views, start, reply, fail };
}

test("refresh and changed filters discard stale replies and open only the latest traversal", async () => {
  const { reader, calls, views, start, reply } = harness();
  start("old");
  start("abandoned");
  start("new");
  await reply(page);
  expect(views.every((v) => v.phase === "loading")).toBe(true);
  // A stale successful page is closed again in case it reached the shell
  // after cancellation. No intermediate filter starts a traversal.
  expect(calls.map((c) => c.op)).toEqual([
    "activity",
    "activity_close",
    "activity_close",
    "activity",
  ]);
  expect(calls.at(-1)).toMatchObject({ filter: { kind: "blocked", search: "new" } });
  await reply({ ...page, entries: [] });
  expect(views.at(-1)).toMatchObject({ phase: "ready", rows: [] });
  reader.older();
  reader.older();
  expect(calls.at(-1)).toMatchObject({
    op: "activity",
    before: "older",
    filter: { kind: "blocked", search: "new" },
  });
  start("new");
  await reply(page);
  expect(calls.at(-1)).toMatchObject({ op: "activity", before: undefined });
  reader.stop();
  const shown = views.length;
  await reply(page);
  expect(views).toHaveLength(shown);
  expect(calls.at(-1)?.op).toBe("activity_close");
});

test("drains empty changes, continues the initial feed after an older page and purges on denial", async () => {
  const { reader, calls, views, start, reply, fail } = harness();
  start();
  await reply(page);
  await rs.advanceTimersByTimeAsync(3000);
  expect(calls.at(-1)).toMatchObject({ op: "activity_changes", cursor: "live" });
  await reply({ ...delta, upserts: [], deleted: [], has_more: true });
  expect(calls.at(-1)).toMatchObject({ op: "activity_changes", cursor: "next" });
  reader.older();
  reader.older();
  await reply({ ...delta, changes_cursor: "final" });
  expect(calls.at(-1)).toMatchObject({ op: "activity", before: "older" });
  await reply({ ...page, entries: [record("1")], older_cursor: null, changes_cursor: null });
  expect(views.at(-1)).toMatchObject({ phase: "ready", rows: [record("2", 2)] });
  await rs.advanceTimersByTimeAsync(3000);
  expect(calls.at(-1)).toMatchObject({ op: "activity_changes", cursor: "final" });
  await fail("permission_denied");
  expect(views.at(-1)).toEqual({
    phase: "error",
    message: expect.stringContaining("Access denied"),
  });
  expect(calls.at(-1)?.op).toBe("activity_close");
});

test("allows one reset and fails closed on stalled or unsupported history", async () => {
  const { calls, views, start, reply, fail } = harness();
  start();
  await reply(page);
  await rs.advanceTimersByTimeAsync(3000);
  await fail("cursor_reset");
  expect(views.at(-1)).toEqual({ phase: "loading" });
  expect(calls.at(-1)?.op).toBe("activity");
  await reply(page);
  expect(views.at(-1)).toMatchObject({ phase: "ready", reset: true });
  await rs.advanceTimersByTimeAsync(3000);
  await fail("cursor_reset");
  expect(views.at(-1)).toMatchObject({ phase: "error" });
  start();
  await reply({ ...page, changes_cursor: null });
  expect(views.at(-1)).toMatchObject({
    phase: "error",
    message: expect.stringContaining("update"),
  });
  start();
  await reply(page);
  await rs.advanceTimersByTimeAsync(8000);
  await reply(delta);
  expect(views.at(-1)).toMatchObject({
    phase: "error",
    message: expect.stringContaining("too long"),
  });
});

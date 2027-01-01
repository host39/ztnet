import { ActivityReader, type Display, type Filter, type Reply } from "@app/activity";
import { useApp } from "@app/context";
import { ActivityPage } from "@app/firewall-page";
import { Button, Card, Field, Notice, Pill, Row, Segments } from "@app/parts";
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";

// One shell traversal. Serialize its cleanup even when Settings remounts.
const reader = new ActivityReader((request) =>
  invoke<Reply | null>("firewall", { request: { version: 2, ...request } })
);

const kinds = [
  ["all", "All"],
  ["blocked", "Blocked"],
  ["allowed", "Allowed"],
  ["change", "Changes"],
] as const;

const kindsOfRecord = { blocked: "Blocked", allowed: "Allowed", change: "Change" };
const reasons = new Map([
  ["app", "App blocked"],
  ["network", "Network blocked"],
  ["sites", "Outside allowed sites"],
  ["except", "Excluded destination"],
]);
const changes = new Map([
  ["network", "Network changed"],
  ["vpn_up", "VPN connected"],
  ["vpn_down", "VPN disconnected"],
  ["rules", "Rules changed"],
  ["firewall_on", "Firewall on"],
  ["firewall_off", "Firewall off"],
]);

const date = (seconds: number) => new Date(seconds * 1000).toLocaleString();

function Records({ state }: { state: Display }) {
  if (state.phase === "loading")
    return (
      <div className="empty" role="status">
        Reading device history…
      </div>
    );
  if (state.phase === "error")
    return (
      <div className="empty" role="alert">
        {state.message}
      </div>
    );
  return (
    <>
      {state.reset && (
        <Notice tone="warning">History changed or expired. Reloaded the latest page.</Notice>
      )}
      {state.historical && (
        <Row
          title="Older Page"
          note="Includes live changes. Refresh to return to the latest page."
        />
      )}
      {!state.rows.length && <div className="empty">No matching records on this page.</div>}
      {state.rows.map((event) => {
        const connection = event.kind !== "change";
        const label = kindsOfRecord[event.kind];
        return (
          <Row
            key={event.id}
            title={
              connection ? (
                <>
                  <bdi>{event.target.id}</bdi> · {event.target.kind}
                </>
              ) : (
                <bdi>{changes.get(event.change) ?? "Firewall change"}</bdi>
              )
            }
            note={
              <>
                {connection && (
                  <div>
                    <bdi>{event.domain ?? event.destination ?? "Destination hidden"}</bdi>
                    {event.domain && event.destination && (
                      <>
                        {" "}
                        · <bdi>{event.destination}</bdi>
                      </>
                    )}
                    {event.reason && (
                      <>
                        {" "}
                        · <bdi>{reasons.get(event.reason) ?? "Policy restriction"}</bdi>
                      </>
                    )}
                  </div>
                )}
                {date(event.first)}
                {event.first !== event.last && ` – ${date(event.last)}`}
              </>
            }
          >
            <span>{event.count}×</span>
            <Pill tone={event.kind === "blocked" ? "warning" : "quiet"}>{label}</Pill>
          </Row>
        );
      })}
      {state.older && (
        <Row title="More Device History">
          <Button onClick={() => reader.older()}>Older Page</Button>
        </Row>
      )}
    </>
  );
}

function DeviceHistory() {
  const [state, setState] = useState<Display>({ phase: "loading" });
  const [kind, setKind] = useState<Filter["kind"]>();
  const [search, setSearch] = useState("");
  const load = useCallback((filter: Filter) => {
    setKind(filter.kind);
    reader.start(filter, (next) => {
      if (next.phase === "error") setSearch("");
      setState(next);
    });
  }, []);
  useEffect(() => {
    function hide() {
      reader.stop();
      setState({ phase: "loading" });
      setSearch("");
      setKind(undefined);
    }
    function resume() {
      if (document.hidden || !document.hasFocus()) hide();
      else load({});
    }
    resume();
    window.addEventListener("blur", hide);
    window.addEventListener("pagehide", hide);
    window.addEventListener("focus", resume);
    document.addEventListener("visibilitychange", resume);
    return () => {
      reader.stop();
      window.removeEventListener("blur", hide);
      window.removeEventListener("pagehide", hide);
      window.removeEventListener("focus", resume);
      document.removeEventListener("visibilitychange", resume);
    };
  }, [load]);
  function apply(selected: Filter["kind"]) {
    load({ kind: selected, search: search.trim() || undefined });
  }
  return (
    <Card
      title="Device History"
      note="Read Only"
      side={<Button onClick={() => apply(kind)}>Refresh</Button>}
    >
      <form
        className="program"
        onSubmit={(event) => {
          event.preventDefault();
          apply(kind);
        }}
      >
        <div className="buttons history-filters">
          <Segments
            label="Record Type"
            options={kinds}
            value={kind ?? "all"}
            onChange={(choice) => apply(choice === "all" ? undefined : choice)}
          />
          <Field label="Search Activity" value={search} onChange={setSearch} />
          <Button submit>Search</Button>
        </div>
      </form>
      <Records state={state} />
    </Card>
  );
}

export function ActivityPanel() {
  const { state } = useApp();
  const [history, setHistory] = useState(!state.firewall);
  return (
    <>
      {state.firewall && (
        <div className="filters">
          <Segments
            label="Firewall Activity"
            options={[
              ["legacy", "Blocked Attempts"],
              ["history", "Device History"],
            ]}
            value={history ? "history" : "legacy"}
            onChange={(tab) => setHistory(tab === "history")}
          />
        </div>
      )}
      {history ? (
        <DeviceHistory />
      ) : (
        <>
          {state.firewall?.activity_error && (
            <Notice tone="warning">{state.firewall.activity_error}</Notice>
          )}
          <ActivityPage embedded />
        </>
      )}
    </>
  );
}

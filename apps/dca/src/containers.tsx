import { Button, Card, Pill, Row } from "@app/parts";
import type { AppRule } from "@app/state";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";

type Container = {
  id: string;
  workload: {
    name: string;
    runtime: string;
    instance: string;
    owner_uid: number;
    reason: string;
  } | null;
  coverage: "offline" | "unsupported";
  saved_mode: AppRule["mode"] | null;
  pending: boolean;
};

type View = {
  inventory_available: boolean;
  status: { on: boolean; enforcing: boolean } | null;
  containers: Container[];
};

type Read = { view: View } | { error: string } | null;

function explain(error: unknown) {
  const code = error && typeof error === "object" && "code" in error ? error.code : null;
  switch (code) {
    case "permission_denied":
      return "Access denied. Ask an administrator for permission to read Palladium policy.";
    case "unsupported":
    case "invalid_request":
    case "invalid_response":
      return "No compatible response. Check for a Palladium update with version 2 policy and inventory reads.";
    case "stale_revision":
    case "stale_read":
      return "Access or firewall state changed. Refresh to check again.";
    default:
      return "Cannot reach Palladium. Check that the local service is running.";
  }
}

// Keep protected rows only in this open, focused panel. A late reply cannot
// restore a hidden view, and a stalled refresh expires the previous result.
function useContainers() {
  const [read, setRead] = useState<Read>(null);
  const retry = useRef<() => void>(null);
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    let generation = 0;
    function stop() {
      generation++;
      clearTimeout(timer);
    }
    function load() {
      const current = ++generation;
      timer = setTimeout(() => {
        stop();
        setRead({ error: "Palladium took too long to respond. Refresh to try again." });
      }, 4000);
      invoke<View>("firewall", { request: { version: 2, op: "containers" } }).then(
        (view) => {
          if (current !== generation) return;
          clearTimeout(timer);
          setRead({ view });
          timer = setTimeout(load, 3000);
        },
        (error) => {
          if (current !== generation) return;
          stop();
          setRead({ error: explain(error) });
        }
      );
    }
    function hide() {
      stop();
      setRead(null);
    }
    function resume() {
      hide();
      if (!document.hidden && document.hasFocus()) load();
    }
    retry.current = resume;
    resume();
    document.addEventListener("visibilitychange", resume);
    window.addEventListener("focus", resume);
    window.addEventListener("blur", hide);
    window.addEventListener("pagehide", hide);
    return () => {
      retry.current = null;
      stop();
      document.removeEventListener("visibilitychange", resume);
      window.removeEventListener("focus", resume);
      window.removeEventListener("blur", hide);
      window.removeEventListener("pagehide", hide);
    };
  }, []);
  return { read, refresh: () => retry.current?.() };
}

const modes = { allow: "Allow", limit: "Limit", except: "Except", block: "Block" };

function reason(value: string) {
  switch (value) {
    case "first_packet_unverified":
      return "First packet unverified";
    case "container_stopped":
      return "Container stopped";
    case "runtime_offline":
      return "Runtime offline";
    case "missing_container":
      return "Container missing";
    case "repair_binding":
      return "Binding needs repair";
    case "unbound":
      return "No binding";
    default:
      return "Coverage unverified";
  }
}

function ContainerRow({ row }: { row: Container }) {
  const w = row.workload;
  const saved = row.saved_mode ? `Saved · ${modes[row.saved_mode]}` : "No saved rule";
  return (
    <Row
      title={<bdi>{w?.name || "Unnamed Container"}</bdi>}
      note={
        <>
          {w && (
            <div>
              <bdi>{w.runtime}</bdi> · <bdi>{w.instance}</bdi> · UID {w.owner_uid} ·{" "}
              {reason(w.reason)}
            </div>
          )}
          <div className="mono">{row.id}</div>
        </>
      }
    >
      <div>
        {saved}
        {row.pending && <div className="note">Change pending</div>}
      </div>
      {row.coverage === "offline" ? (
        <Pill tone="quiet">Offline</Pill>
      ) : (
        <Pill tone="warning">Unsupported</Pill>
      )}
    </Row>
  );
}

function Inventory({ view }: { view: View }) {
  const { status, inventory_available, containers } = view;
  const host = !status
    ? "Host Status Restricted"
    : !status.on
      ? "Host Firewall Off"
      : status.enforcing
        ? "Host Firewall On"
        : "Host Firewall Not Enforced";
  return (
    <>
      <Row
        title={host}
        note="Palladium does not enforce these container rules. Names are reported by the runtime."
      >
        <Pill tone="quiet">Read Only</Pill>
      </Row>
      {!inventory_available && (
        <Row
          title="Inventory Unavailable"
          note="Check the Palladium version and inventory service. Only saved or pending rules are shown."
        />
      )}
      {inventory_available && !containers.length && (
        <div className="empty">No containers reported.</div>
      )}
      {containers.map((row) => (
        <ContainerRow key={row.id} row={row} />
      ))}
    </>
  );
}

export function ContainerPanel() {
  const { read, refresh } = useContainers();
  return (
    <Card
      title="Container Policy"
      side={
        <Button onClick={refresh} disabled={!read}>
          Refresh
        </Button>
      }
    >
      {!read ? (
        <div className="empty" role="status">
          Reading Palladium…
        </div>
      ) : "error" in read ? (
        <div className="empty" role="alert">
          {read.error}
        </div>
      ) : (
        <Inventory view={read.view} />
      )}
    </Card>
  );
}

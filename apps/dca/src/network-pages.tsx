import { useApp, wallOf } from "@app/context";
import { Icon } from "@app/icons";
import { accessOf, clock, linkOf, pauseNote, plural } from "@app/model";
import {
  Button,
  Card,
  Chips,
  Dialog,
  Field,
  IconButton,
  Notice,
  PageHead,
  Pill,
  Row,
  Segments,
  Switch,
} from "@app/parts";
import type { ExitNode, Here } from "@app/state";
import { hintsHidden, onLinux, onMac, onWindows } from "@app/system";
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";

const protonPack = "https://github.com/atb00ker/proton-pack";

const command = onMac
  ? "/Applications/ZTNET.app/Contents/MacOS/ztnet"
  : onWindows
    ? "ztnet"
    : "sudo ztnet";

type Reach = { milliseconds: number; direct: boolean };

export function ExitNodes() {
  const { state, ask, go, say } = useApp();
  const [filter, setFilter] = useState<"All" | "Online">("All");
  const [reach, setReach] = useState<Record<string, Reach>>({});
  const asked = useRef(false);
  const network = state.network;
  const connected = linkOf(state) === "connected";
  const exits = network?.exits ?? [];
  const measure = useCallback(
    async (list: ExitNode[]) => {
      for (const exit of list.filter((one) => one.online)) {
        const answer = await ask<Reach>({ op: "ping", address: exit.address });
        if (!answer) return;
        setReach((before) => ({ ...before, [exit.id]: answer }));
      }
    },
    [ask]
  );
  useEffect(() => {
    if (asked.current || !connected || exits.length === 0) return;
    asked.current = true;
    measure(exits);
  }, [connected, exits, measure]);
  const skipping = wallOf(state).rules.apps.filter((rule) => accessOf(rule).skipExit).length;
  const use = (id: string) => ask({ op: "exit", id });
  const offHere = state.trusted?.exit_only && state.trusted.paused;
  const showProton = onLinux && !hintsHidden();
  const button = (id: string, online: boolean) =>
    network?.exit === id ? (
      <Pill tone="accent">{id && offHere ? "Off Here" : "In Use"}</Pill>
    ) : (
      <Button onClick={() => use(id)} disabled={!network || !online}>
        Use
      </Button>
    );
  return (
    <>
      <PageHead
        title="Exit Nodes"
        note="Choose where your internet traffic leaves from. Addresses of this network always stay on it."
      >
        <Button onClick={() => measure(exits)} disabled={!connected}>
          Refresh
        </Button>
      </PageHead>
      <Chips options={["All", "Online"] as const} value={filter} onChange={setFilter} />
      <Card>
        <table>
          <thead>
            <tr>
              <th>Exit</th>
              <th>Status</th>
              <th>Location</th>
              <th>Latency</th>
              <th />
            </tr>
          </thead>
          <tbody>
            <tr className={network?.exit ? "" : "chosen"}>
              <td>
                <strong>None (Direct)</strong>
                <div className="note">Internet goes out through the network you are on</div>
              </td>
              <td>
                <Pill tone="good" icon="check">
                  Online
                </Pill>
              </td>
              <td className="note">Your Network</td>
              <td className="note">None</td>
              <td className="end">{button("", true)}</td>
            </tr>
            {showProton && (
              <tr>
                <td>
                  <strong>Proton</strong>
                </td>
                <td>
                  <Pill tone="quiet">Unavailable</Pill>
                </td>
                <td />
                <td />
                <td className="end">
                  <Button disabled>Use</Button>
                </td>
              </tr>
            )}
            {exits
              .filter((exit) => filter === "All" || exit.online)
              .map((exit) => {
                const measured = reach[exit.id];
                return (
                  <tr key={exit.id} className={network?.exit === exit.id ? "chosen" : ""}>
                    <td>
                      <strong>{exit.name}</strong>
                    </td>
                    <td>
                      {exit.online ? (
                        <Pill tone="good" icon="check">
                          Online
                        </Pill>
                      ) : (
                        <Pill tone="quiet">Offline</Pill>
                      )}
                    </td>
                    <td className="note">
                      {[exit.city, exit.country].filter(Boolean).join(", ") || "Not Given"}
                    </td>
                    <td className="note">
                      {measured
                        ? `${Math.round(measured.milliseconds)} ms · ${measured.direct ? "Direct" : "Relayed"}`
                        : "None"}
                    </td>
                    <td className="end">{button(exit.id, exit.online)}</td>
                  </tr>
                );
              })}
          </tbody>
        </table>
        {showProton && (
          <div className="row">
            <p className="note">
              Proton selection will need the official Proton VPN CLI or{" "}
              <a
                className="link"
                href={protonPack}
                onClick={(event) => {
                  event.preventDefault();
                  invoke("open_sign_in", { address: protonPack }).catch((error) =>
                    say(String(error))
                  );
                }}
              >
                Proton Pack
              </a>
              .
            </p>
          </div>
        )}
        {exits.length === 0 && (
          <p className="empty">Your administrator offers this device no exit nodes</p>
        )}
      </Card>
      {network && (
        <Card title="While Using An Exit">
          <Row
            title="Keep Local Network Reachable"
            note="Printers and devices on your network skip the exit"
          >
            <Switch
              label="Keep Local Network Reachable"
              on={network.local_access}
              onChange={(on) => ask({ op: "local_access", on })}
            />
          </Row>
          {onLinux && state.firewall && (
            <Row title="Applications That Skip The Exit" note="Set per application in Firewall">
              <Button onClick={() => go("settings")}>
                {plural(skipping, "App")} <Icon name="forward" size={12} />
              </Button>
            </Row>
          )}
        </Card>
      )}
    </>
  );
}

export function TrustedNetworks() {
  const { state, now, ask, show } = useApp();
  const trusted = state.trusted;
  if (!trusted) return <PageHead title="Trusted Networks" />;
  const lastPause = (name: string) => {
    const change = state.changes.find(
      (one) => (one.event === "paused" || one.event === "exit-off") && one.network === name
    );
    return change ? clock(change.at, now) : "Never";
  };
  return (
    <>
      <PageHead
        title="Trusted Networks"
        note="Networks where your home router already reaches the lab, so ZTNET can pause there"
      >
        <Button kind="primary" icon="plus" onClick={() => show("add-network")}>
          Add Trusted Network
        </Button>
      </PageHead>
      <Card>
        <Row
          icon={trusted.paused ? "pause" : "wifi"}
          title="Pause At Home"
          note={`${pauseNote(trusted)}. If you turned ZTNET off yourself, it stays off everywhere.`}
        >
          <Switch
            label="Pause At Home"
            on={trusted.enabled}
            onChange={(enabled) => ask({ op: "pause_on_trusted", on: enabled })}
          />
        </Row>
        <Row
          title="At Home"
          note="Pause the private network tunnel, or keep it connected and stop using the exit node"
        >
          <Segments
            label="At Home"
            options={
              [
                ["pause", "Pause"],
                ["exit", "Exit Node Off"],
              ] as const
            }
            value={trusted.exit_only ? "exit" : "pause"}
            onChange={(value) => ask({ op: "at_home", exit_only: value === "exit" })}
          />
        </Row>
        {onLinux && (
          <Row
            title="Optional Services"
            note="If installed, the Palladium firewall and Headquarter agent run independently of Pause At Home"
          />
        )}
      </Card>
      <Card>
        <table>
          <thead>
            <tr>
              <th>Network</th>
              <th>Wi-Fi Name</th>
              <th>Router Check</th>
              <th>Last Paused</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {trusted.networks.map((network) => (
              <tr key={network.name}>
                <td>
                  <strong>{network.name}</strong>
                </td>
                <td className="note">{network.ssid || "Any, or wired"}</td>
                <td className="mono">{network.check}</td>
                <td className="note">{lastPause(network.name)}</td>
                <td className="end">
                  <IconButton
                    icon="trash"
                    label={`Remove ${network.name}`}
                    onClick={() => ask({ op: "distrust", name: network.name })}
                  />
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        {trusted.networks.length === 0 && <p className="empty">No trusted networks yet</p>}
      </Card>
    </>
  );
}

const noAnswer = (check: string) =>
  [
    `The router did not answer over HTTPS${check && ` at ${check}`}. Turn on HTTPS on its web page`,
    onMac && ", allow ZTNET under Local Network in System Settings, Privacy & Security",
    `, or trust another device with: ${command} trusted add <name> --check <host:port>`,
  ]
    .filter(Boolean)
    .join("");

/** macOS does not tell a Wi-Fi name, so there the network may be either. */
const unnamed = onMac ? "This Network" : "Wired Network";

export function AddNetwork({ onClose }: { onClose: () => void }) {
  const { ask, state } = useApp();
  const [here, setHere] = useState<Here | null>(null);
  const [name, setName] = useState("");
  const [any, setAny] = useState(false);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    ask<Here>({ op: "here" }).then((answer) => {
      setHere(answer);
      setName((typed) => typed || answer?.trusted || answer?.ssid || "Home");
    });
  }, [ask]);
  const add = async () => {
    setBusy(true);
    const done = await ask({ op: "trust", name: name.trim(), any });
    setBusy(false);
    if (done !== null) onClose();
  };
  const ready = here?.online && here.passed && name.trim() !== "" && !busy;
  return (
    <Dialog title="Add Trusted Network" onClose={onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (ready) add();
        }}
      >
        <div className="dialog-body">
          <div className="box">
            <Row
              icon={here?.ssid ? "wifi" : "wired"}
              title={!here ? "Reading The Network" : here.ssid || unnamed}
              note={here && !here.online ? "This device is on no network" : "Connected now"}
            />
          </div>
          <Field label="Name" value={name} onChange={setName} />
          {here?.online && (
            <div className="inset">
              <strong>Router Check</strong>{" "}
              {here.passed ? (
                <Pill tone="good" icon="check">
                  Passed
                </Pill>
              ) : (
                <Pill tone="danger">No Answer</Pill>
              )}
              <p className="note">
                {here.passed
                  ? `ZTNET remembers the key of ${here.check}. A network with the same name but another router is not trusted.`
                  : noAnswer(here.check)}
              </p>
            </div>
          )}
          {here?.ssid && (
            <div className="inset switch-row">
              <div className="grow">
                <strong>Any Wi-Fi Name</strong>
                <p className="note">Also trust other Wi-Fi names and the cable of this router</p>
              </div>
              <Switch label="Any Wi-Fi Name" on={any} onChange={setAny} />
            </div>
          )}
          {state.trusted?.enabled && !state.trusted.exit_only && (
            <p className="note">
              ZTNET pauses when you join this network and resumes when you leave.
            </p>
          )}
        </div>
        <footer>
          <Button onClick={onClose}>Cancel</Button>
          <Button kind="primary" submit disabled={!ready}>
            Add Network
          </Button>
        </footer>
      </form>
    </Dialog>
  );
}

/** Shown on every page while something ZTNET needs does not answer. */
export function Problems() {
  const { state } = useApp();
  if (!state.error) return null;
  return <Notice tone="danger">{state.error}</Notice>;
}

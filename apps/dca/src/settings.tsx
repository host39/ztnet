import { ActivityPanel } from "@app/activity-panel";
import { ContainerPanel } from "@app/containers";
import { useApp } from "@app/context";
import { FirewallPage } from "@app/firewall-page";
import { Mark } from "@app/icons";
import {
  type BackupFile,
  type BackupSelection,
  HOSTED,
  hostName,
  linkOf,
  networkName,
  type PreviewOnly,
  pauseNote,
  selectBackup,
  serverName,
  serverUrl,
} from "@app/model";
import { Button, Card, Dialog, Field, Notice, PageHead, Row, Segments, Switch } from "@app/parts";
import type { Preview } from "@app/state";
import {
  hasFirewall,
  hideHints,
  hintsHidden,
  onLinux,
  onMac,
  onWindows,
  systemName,
  trayName,
} from "@app/system";
import { ACCENTS, type Look, readLook, saveLook } from "@app/theme";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { type ReactNode, useEffect, useRef, useState } from "react";

type Options = { start_on_login: boolean; tray: boolean };
type Open = "rename" | "leave" | null;

export function Settings() {
  const { state, ask, go, say, show } = useApp();
  const [options, setOptions] = useState<Options | null>(null);
  const [look, setLook] = useState(readLook);
  const [version, setVersion] = useState("");
  const [open, setOpen] = useState<Open>(null);
  const [restore, setRestore] = useState<BackupSelection | null>(null);
  const [picking, setPicking] = useState(false);
  const selection = useRef(0);
  const focusEpoch = useRef(0);
  useEffect(() => {
    const clear = () => {
      focusEpoch.current++;
      setRestore((item) => (item?.kind === "preview_only" ? null : item));
    };
    window.addEventListener("blur", clear);
    document.addEventListener("visibilitychange", clear);
    return () => {
      selection.current++;
      window.removeEventListener("blur", clear);
      document.removeEventListener("visibilitychange", clear);
    };
  }, []);
  useEffect(() => {
    invoke<Options>("options").then(setOptions, say);
    getVersion().then(setVersion);
  }, [say]);
  const change = async (next: Options) => {
    try {
      setOptions(await invoke<Options>("set_options", { options: next }));
    } catch (error) {
      say(String(error));
    }
  };
  const restyle = (next: Look) => {
    saveLook(next);
    setLook(next);
  };
  const { network, trusted } = state;
  const joined = network !== null && !["none", "waiting"].includes(linkOf(state));
  const backUp = async () => {
    const backup = await ask<string>({ op: "backup" });
    if (backup === null) return;
    try {
      const saved = await invoke<boolean>("save_backup", { backup });
      if (saved) {
        const named = hasFirewall ? "apps, sites and networks" : "networks";
        say(`Saved. The file holds no keys, but it names your ${named}.`);
      }
    } catch (error) {
      say(String(error));
    }
  };
  const showBackup = async (current: number, picked: BackupFile) => {
    // The chooser may blur the window. Any later blur invalidates this preview, even after refocus.
    const epoch = focusEpoch.current;
    const focused = () => epoch === focusEpoch.current && !document.hidden && document.hasFocus();
    const next = await selectBackup(
      picked,
      (backup) => ask<Preview>({ op: "preview", backup }),
      (handle) => invoke<PreviewOnly | null>("preview_backup", { handle }),
      focused
    );
    if (current !== selection.current || !next) return;
    if (next.kind === "preview_only" && !focused()) return;
    setRestore(next);
  };
  const pick = async () => {
    const current = ++selection.current;
    setPicking(true);
    try {
      const picked = await invoke<BackupFile | null>("open_backup");
      if (current !== selection.current || picked === null) return;
      await showBackup(current, picked);
    } catch (error) {
      if (current === selection.current) say(String(error));
    } finally {
      if (current === selection.current) setPicking(false);
    }
  };
  return (
    <>
      <PageHead title="Settings" />
      <div className="columns even">
        <div>
          <Card title="Connection">
            <Row
              title="Start On Login"
              note={
                onMac
                  ? "Open ZTNET in the menu bar when you sign in. It pauses on trusted networks only while it is open."
                  : "Open ZTNET in the system tray when you sign in"
              }
            >
              <Switch
                label="Start On Login"
                on={options?.start_on_login ?? false}
                disabled={!options}
                onChange={(on) => options && change({ ...options, start_on_login: on })}
              />
            </Row>
            <Row title={`Show In ${trayName}`} note="Quick connect and status">
              <Switch
                label={`Show In ${trayName}`}
                on={options?.tray ?? true}
                disabled={!options}
                onChange={(on) => options && change({ ...options, tray: on })}
              />
            </Row>
            <Row title="Pause At Home" note={trusted ? pauseNote(trusted) : ""}>
              <Button onClick={() => go("trusted")}>Manage</Button>
            </Row>
          </Card>
          {joined && (
            <Card title="Network">
              <Row title="Use Network DNS" note="Resolve the names of this network">
                <Switch
                  label="Use Network DNS"
                  on={network.dns}
                  onChange={(on) => ask({ op: "dns", on })}
                />
              </Row>
              <Row
                title="Local Network Access"
                note="Reach devices on your network while an exit node is in use"
              >
                <Switch
                  label="Local Network Access"
                  on={network.local_access}
                  onChange={(on) => ask({ op: "local_access", on })}
                />
              </Row>
            </Card>
          )}
          <Card title="Backup">
            <Row
              title="Back Up"
              note={`Save ${hasFirewall ? "app rules, " : ""}trusted networks and network settings to a file`}
            >
              <Button onClick={backUp}>Back Up</Button>
            </Row>
            <Row title="Restore" note="Replace them with a saved file, after a look at the changes">
              <Button onClick={pick} disabled={picking}>
                {picking ? "Opening…" : "Restore"}
              </Button>
            </Row>
          </Card>
        </div>
        <div>
          <Card title="Appearance">
            <Row title="Accent Colour">
              <div className="accents">
                {ACCENTS.map((accent) => (
                  <button
                    key={accent}
                    type="button"
                    data-accent={accent}
                    aria-label={accent}
                    aria-pressed={look.accent === accent}
                    onClick={() => restyle({ ...look, accent })}
                  />
                ))}
              </div>
            </Row>
            <Row title="Theme" note="Follows the system by default">
              <Segments
                label="Theme"
                options={
                  [
                    ["light", "Light"],
                    ["dark", "Dark"],
                    ["system", "System"],
                  ] as const
                }
                value={look.theme}
                onChange={(theme) => restyle({ ...look, theme })}
              />
            </Row>
          </Card>
          <Card title="Account">
            {joined ? (
              <>
                <Row title="Server" note={serverName(network)} />
                <Row title="Signed In As" note={network.member || "This device"} />
                <Row title="Device Name" note={network.device}>
                  <Button onClick={() => setOpen("rename")}>Rename</Button>
                </Row>
                <Row
                  title={`Leave ${networkName(network)}`}
                  note="Signs this device out. You need a new token to join again."
                >
                  <Button kind="danger" onClick={() => setOpen("leave")}>
                    Leave Network
                  </Button>
                </Row>
              </>
            ) : (
              <Row title="Not On A Network">
                <Button onClick={() => show("join")}>Join A Network</Button>
              </Row>
            )}
          </Card>
          <Card title="About">
            <Row title="ZTNET Version" note={`${version} · ${systemName}`} />
          </Card>
        </div>
      </div>
      {onLinux && <OptionalServices />}
      {open === "rename" && network && (
        <Rename device={network.device} onClose={() => setOpen(null)} />
      )}
      {open === "leave" && network && (
        <Leave name={networkName(network)} onClose={() => setOpen(null)} />
      )}
      {restore && <Restore selection={restore} onClose={() => setRestore(null)} />}
    </>
  );
}

function OptionalServices() {
  const { state, app, openRule, say } = useApp();
  const [hidden, setHidden] = useState(hintsHidden);
  const [panel, setPanel] = useState<OptionalPanel>(null);
  const setOpen = (next: OptionalPanel) => {
    if (app) openRule("");
    setPanel(next);
  };
  const available = state.firewall !== null;
  // Search can open an application rule while another integration panel is visible.
  const open = available && app ? "rules" : panel;
  const installed = available || state.palladium_installed;
  const guide = (address: string) => {
    invoke("open_sign_in", { address }).catch((error) => say(String(error)));
  };
  return (
    <>
      <Card title="Optional Integrations">
        {(!hidden || state.headquarter_installed) && (
          <Row
            title="Headquarter Connection"
            note={state.headquarter_installed ? "Agent Installed" : "Not Installed"}
          >
            <Button
              onClick={() => guide("https://github.com/host39/ztnet/blob/main/docs/linux.md#setup")}
            >
              Setup Guide
            </Button>
          </Row>
        )}
        {(!hidden || installed) && <OptionalFirewall panel={open} setPanel={setOpen} />}
        <Row title="Hide Optional Integration Hints">
          <Switch
            label="Hide Optional Integration Hints"
            on={hidden}
            onChange={(on) => {
              hideHints(on);
              setHidden(on);
            }}
          />
        </Row>
      </Card>
      {installed && open === "containers" && <ContainerPanel key={String(available)} />}
      {available && open === "rules" && <FirewallPage embedded />}
      {installed && open === "activity" && <ActivityPanel key={String(available)} />}
    </>
  );
}

type OptionalPanel = "rules" | "activity" | "containers" | null;

function OptionalFirewall({
  panel: open,
  setPanel: setOpen,
}: {
  panel: OptionalPanel;
  setPanel: (panel: OptionalPanel) => void;
}) {
  const { state, say } = useApp();
  const available = state.firewall !== null;
  const installed = available || state.palladium_installed;
  const status = state.firewall?.status;
  const firewallStatus = status
    ? !status.on
      ? "Off"
      : status.enforcing
        ? "On"
        : "Not Enforced"
    : installed
      ? "App Controls Unavailable"
      : "Not Installed";
  const guide = (address: string) => {
    invoke("open_sign_in", { address }).catch((error) => say(String(error)));
  };
  return (
    <Row title="Firewall" note={`Palladium · ${firewallStatus}`}>
      {installed && (
        <Button onClick={() => setOpen(open === "containers" ? null : "containers")}>
          Containers
        </Button>
      )}
      {available && (
        <Button onClick={() => setOpen(open === "rules" ? null : "rules")}>Rules</Button>
      )}
      {installed && (
        <Button onClick={() => setOpen(open === "activity" ? null : "activity")}>Activity</Button>
      )}
      {!available && (
        <>
          {installed && open === null && state.firewall_error && (
            <details>
              <summary>Details</summary>
              <span className="note">{state.firewall_error}</span>
            </details>
          )}
          <Button
            onClick={() =>
              guide("https://github.com/atb00ker/palladium/blob/main/docs/firewall.md")
            }
          >
            {installed ? "Service Guide" : "Get Palladium"}
          </Button>
        </>
      )}
    </Row>
  );
}

function Rename({ device, onClose }: { device: string; onClose: () => void }) {
  const { ask } = useApp();
  const [name, setName] = useState(device);
  const label = hostName(name);
  return (
    <Dialog title="Device Name" onClose={onClose}>
      <form
        onSubmit={async (event) => {
          event.preventDefault();
          if (label && (await ask({ op: "rename", device: label })) !== null) onClose();
        }}
      >
        <div className="dialog-body">
          <Field label="Device Name" value={name} onChange={setName} focus />
          {label !== name && label && <p className="note">Saved as {label}</p>}
        </div>
        <footer>
          <Button onClick={onClose}>Cancel</Button>
          <Button kind="primary" submit disabled={!label}>
            Rename
          </Button>
        </footer>
      </form>
    </Dialog>
  );
}

export function Leave({ name, onClose }: { name: string; onClose: () => void }) {
  const { ask, go } = useApp();
  return (
    <Dialog title={`Leave ${name}`} onClose={onClose}>
      <div className="dialog-body">
        <p>
          This device signs out and reaches the network no more.{" "}
          {hasFirewall ? "App rules and trusted networks stay." : "Trusted networks stay."} You need
          a new token to join again.
        </p>
      </div>
      <footer>
        <Button onClick={onClose}>Cancel</Button>
        <Button
          kind="danger"
          onClick={async () => {
            if ((await ask({ op: "sign_out" })) === null) return;
            onClose();
            go("home");
          }}
        >
          Leave Network
        </Button>
      </footer>
    </Dialog>
  );
}

function Restore({ selection, onClose }: { selection: BackupSelection; onClose: () => void }) {
  const { preview } = selection;
  const { ask, tell, say, go } = useApp();
  const [busy, setBusy] = useState(false);
  const same = preview.changes.length === 0;
  const list = (lines: string[]): ReactNode => (
    <ul className="lines">
      {lines.map((line) => (
        <li key={line}>{line}</li>
      ))}
    </ul>
  );
  return (
    <Dialog
      title={selection.kind === "preview_only" ? "Backup Preview" : "Restore"}
      onClose={onClose}
    >
      <div className="dialog-body">
        <p className="note">Backup of {preview.created}</p>
        {same ? <p>This device already matches the backup.</p> : list(preview.changes)}
        {selection.kind === "preview_only" && (
          <Notice tone="warning">
            {selection.mixed && "Restore network and trusted settings separately first. "}
            To restore versioned firewall rules, run <code>sudo ztnet restore &lt;file&gt;</code> in
            a terminal.
          </Notice>
        )}
        {preview.skipped.length > 0 && (
          <Notice tone="warning">
            Left out
            {list(preview.skipped)}
          </Notice>
        )}
      </div>
      <footer>
        <Button onClick={onClose}>
          {same || selection.kind === "preview_only" ? "Close" : "Cancel"}
        </Button>
        {selection.kind === "restore" && !same && (
          <Button
            kind="primary"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              const done = await ask<{ pending: number | null }>({
                op: "restore",
                backup: selection.backup,
              });
              // On Linux the restore ran in a service, which the firewall takes for a remote
              // session. Windows knows where the member sits, so there they confirm it.
              const waits = Boolean(done?.pending) && onWindows;
              if (done?.pending && !onWindows) await tell({ op: "confirm" });
              setBusy(false);
              if (done === null) return;
              if (waits) go("firewall");
              say(waits ? "Restored. Keep the change, or it is undone" : "Restored");
              onClose();
            }}
          >
            Restore
          </Button>
        )}
      </footer>
    </Dialog>
  );
}

export function Join({ onClose }: { onClose: () => void }) {
  const { state, ask } = useApp();
  const [kind, setKind] = useState<"own" | "hosted">("own");
  const [server, setServer] = useState("");
  const [token, setToken] = useState("");
  const [device, setDevice] = useState(state.network?.device ?? "");
  const [wrong, setWrong] = useState("");
  const [busy, setBusy] = useState(false);
  const url = kind === "hosted" ? HOSTED : serverUrl(server);
  const label = hostName(device);
  const join = async (withToken: boolean) => {
    if (!url) return setWrong("This is not a server address");
    setBusy(true);
    const request = { server: url, token: withToken ? token.trim() : "", device: label };
    const done = await ask({ op: "join", ...request });
    setBusy(false);
    if (done !== null) onClose();
  };
  return (
    <Dialog title="Join A Network" onClose={onClose} bare>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          join(true);
        }}
      >
        <header>
          <Mark size={36} />
          <div className="grow">
            <h2>Join A Network</h2>
            <p className="note">Use the server address and token from your administrator</p>
          </div>
        </header>
        <div className="dialog-body">
          <div className="field">
            <span>Server Type</span>
            <Segments
              label="Server Type"
              options={
                [
                  ["own", "Self-Hosted (Headscale)"],
                  ["hosted", "Hosted Tailscale"],
                ] as const
              }
              value={kind}
              onChange={setKind}
            />
          </div>
          {kind === "own" && (
            <Field
              label="Server Address"
              value={server}
              onChange={(value) => {
                setServer(value);
                setWrong("");
              }}
              error={wrong}
              focus
            />
          )}
          {kind === "own" && url?.startsWith("http://") && (
            <Notice tone="warning">
              This address is not encrypted. Someone on the way can pose as the server and take the
              token.
            </Notice>
          )}
          <Field label="Invite Token" value={token} onChange={setToken} mono secret />
          <Field label="Device Name" value={device} onChange={setDevice} />
          {label !== device && label && <p className="note">Joins as {label}</p>}
          <p className="note">
            No token?{" "}
            <button
              type="button"
              className="link"
              disabled={busy || !label}
              onClick={() => join(false)}
            >
              Sign In With Your Browser
            </button>
          </p>
        </div>
        <footer>
          <Button onClick={onClose}>Cancel</Button>
          <Button kind="primary" submit disabled={busy || !label || token.trim() === ""}>
            Join Network
          </Button>
        </footer>
      </form>
    </Dialog>
  );
}

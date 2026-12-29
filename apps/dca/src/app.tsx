import { type AppContext, Context, type Mode, type Page, type Popup, useApp } from "@app/context";
import { ActivityPage, AddRule, FirewallPage } from "@app/firewall-page";
import { Home, useNow } from "@app/home";
import { Icon, type IconName, Mark } from "@app/icons";
import { type Access, clock, isOn, linkOf, networkName, ruleOf, serverName } from "@app/model";
import { AddNetwork, ExitNodes, Problems, TrustedNetworks } from "@app/network-pages";
import { Button, IconButton, Pill, Row } from "@app/parts";
import { Help, Search } from "@app/search";
import { Join, Leave, Settings } from "@app/settings";
import { type App, firewall, type NetworkRequest, network, type State } from "@app/state";
import { hasFirewall, held, onLinux, onMac, onWindows, systemName } from "@app/system";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

const everyPage: [Exclude<Page, "settings">, string, IconName, string][] = [
  ["home", "Home", "home", "h"],
  ["exits", "Exit Nodes", "globe", "e"],
  ["trusted", "Trusted Networks", "wifi", "t"],
  ["firewall", "Firewall", "shield", "f"],
  ["activity", "Activity", "pulse", "a"],
];
const pages = everyPage.filter(([page]) => onWindows || page !== "firewall");

export function AppView() {
  const [state, setState] = useState<State | null>(null);
  const [apps, setApps] = useState<App[]>([]);
  const [page, setPage] = useState<Page>("home");
  const [popup, show] = useState<Popup>(null);
  const [rule, setRule] = useState("");
  const [message, say] = useState("");
  const now = useNow();

  useEffect(() => {
    const stops = [
      listen<State>("state", (event) => setState(event.payload)),
      // The tray opens a page.
      listen<Page>("go", (event) => setPage(event.payload)),
    ];
    invoke<State | null>("state").then((first) => first && setState(first));
    if (hasFirewall) invoke<App[]>("apps").then(setApps, (error) => say(String(error)));
    return () => {
      for (const stop of stops) stop.then((off) => off());
    };
  }, []);

  useEffect(() => {
    if (!message) return;
    const timer = setTimeout(() => say(""), 6000);
    return () => clearTimeout(timer);
  }, [message]);

  const ask = useCallback(async <T,>(request: NetworkRequest): Promise<T | null> => {
    try {
      return ((await network<T>(request)) ?? true) as T;
    } catch (error) {
      say(String(error));
      return null;
    }
  }, []);

  const context = useMemo<AppContext | null>(() => {
    if (!state) return null;
    const tell: AppContext["tell"] = async (request) => {
      try {
        await firewall(request);
      } catch (error) {
        say(String(error));
      }
    };
    const setAccess = (app: string, access: Access) => {
      const wanted = ruleOf(app, access);
      if (wanted) return tell({ op: "put", rule: wanted });
      const ruled = state.firewall?.rules.apps.some((one) => one.app === app);
      return ruled ? tell({ op: "remove", app }) : Promise.resolve();
    };
    const setMode = async (mode: Mode) => {
      const link = linkOf(state);
      const on = mode !== "network";
      if (state.firewall?.status.on !== on) await tell({ op: "switch", on });
      const joined = link !== "none";
      if (mode !== "firewall" && !joined) show("join");
      else if (mode === "firewall" && joined && link !== "off") {
        await ask({ op: "connect", on: false });
      } else if (mode !== "firewall" && link === "off") await ask({ op: "connect", on: true });
    };
    return {
      state,
      apps,
      now,
      page,
      go: setPage,
      show,
      app: rule,
      openRule: (app) => {
        setRule(app);
        setPage(onLinux ? "settings" : "firewall");
      },
      ask,
      tell,
      setAccess,
      setMode,
      say,
      copy: (text, label) =>
        invoke("copy", { text }).then(
          () => say(`Copied ${label}`),
          (error) => say(String(error))
        ),
    };
  }, [state, apps, now, page, rule, ask]);

  if (!context) {
    return (
      <div className="loading" role="status">
        <Mark size={88} />
        Reading The Network
      </div>
    );
  }
  if (context.state.network && linkOf(context.state) === "waiting") {
    return (
      <Context value={context}>
        <Waiting />
        <Message text={message} />
      </Context>
    );
  }
  const close = () => show(null);
  return (
    <Context value={context}>
      <Shortcuts popup={popup} />
      <Sidebar />
      <main>
        <Problems />
        <SignIn />
        {page === "home" && <Home />}
        {page === "exits" && <ExitNodes />}
        {page === "trusted" && <TrustedNetworks />}
        {page === "firewall" && onWindows && <FirewallPage />}
        {page === "activity" && <ActivityPage />}
        {page === "settings" && <Settings />}
      </main>
      {popup === "search" && <Search onClose={close} />}
      {popup === "help" && <Help onClose={close} />}
      {popup === "join" && <Join onClose={close} />}
      {popup === "add-network" && <AddNetwork onClose={close} />}
      {popup === "add-rule" && <AddRule onClose={close} />}
      <Message text={message} />
    </Context>
  );
}

const Message = ({ text }: { text: string }) => (
  <output className={text ? "message shown" : "message"}>{text}</output>
);

function Shortcuts({ popup }: { popup: Popup }) {
  const { state, ask, go, show } = useApp();
  const afterG = useRef(0);
  useEffect(() => {
    const toggle = () => {
      const link = linkOf(state);
      if (link === "none") show("join");
      else ask({ op: "connect", on: !isOn(link) });
    };
    const settings = () => {
      show(null);
      go("settings");
    };
    const withHeld = (key: string, shift: boolean) => {
      if (key === "k") return () => show("search");
      if (key === ",") return settings;
      return key === "c" && shift ? toggle : null;
    };
    const plain = (key: string, at: number) => {
      const second = at - afterG.current < 1500;
      afterG.current = key === "g" ? at : 0;
      if (key === "?") return () => show("help");
      const target = second && pages.find(([, , , letter]) => letter === key);
      return target ? () => go(target[0]) : null;
    };
    const onKey = (event: KeyboardEvent) => {
      const key = event.key.toLowerCase();
      const typing = event.target instanceof Element && event.target.closest("input, select");
      let action: (() => void) | null = null;
      if (onMac ? event.metaKey : event.ctrlKey) action = withHeld(key, event.shiftKey);
      else if (!(typing || popup || event.altKey || event.metaKey || event.ctrlKey)) {
        action = plain(key, event.timeStamp);
      }
      if (!action) return;
      event.preventDefault();
      action();
    };
    addEventListener("keydown", onKey);
    return () => removeEventListener("keydown", onKey);
  }, [state, popup, ask, go, show]);
  return null;
}

function Sidebar() {
  const { state, page, go, show } = useApp();
  const [menu, setMenu] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const network = state.network;
  const joined = network !== null && linkOf(state) !== "none";
  const name = (joined && network.member) || network?.device || "This Device";
  const initials = name
    .split(/[\s-]+/)
    .slice(0, 2)
    .map((word) => word.slice(0, 1).toUpperCase())
    .join("");
  const pick = (action: () => void) => () => {
    setMenu(false);
    action();
  };
  return (
    <nav>
      <div className="brand">
        <Mark />
        ZTNET
      </div>
      <button type="button" className="search-button" onClick={() => show("search")}>
        <Icon name="search" size={15} />
        <span className="grow">Search</span>
        <kbd>{held} K</kbd>
      </button>
      {pages.map(([key, title, icon]) => (
        <button
          key={key}
          type="button"
          className="page"
          aria-current={page === key ? "page" : undefined}
          onClick={() => go(key)}
        >
          <Icon name={icon} size={17} />
          {title}
        </button>
      ))}
      <span className="grow" />
      {menu && (
        <>
          <button
            type="button"
            className="backdrop"
            aria-label="Close Menu"
            onClick={() => setMenu(false)}
          />
          <div className="menu">
            <button type="button" onClick={pick(() => go("settings"))}>
              <Icon name="settings" /> Settings
            </button>
            <button type="button" onClick={pick(() => show("help"))}>
              <Icon name="help" /> Help
            </button>
            {joined && (
              <button type="button" className="danger" onClick={pick(() => setLeaving(true))}>
                Sign Out
              </button>
            )}
          </div>
        </>
      )}
      <div className="account">
        <span className="avatar">{initials}</span>
        <div className="grow">
          <strong>{name}</strong>
          <span className="note">{joined ? `Member · ${network.device}` : "Not On A Network"}</span>
        </div>
        <IconButton icon="dots" label="Account Menu" onClick={() => setMenu(!menu)} />
      </div>
      {leaving && network && (
        <Leave name={networkName(network)} onClose={() => setLeaving(false)} />
      )}
    </nav>
  );
}

/** While the server waits for a sign-in in the browser. */
function SignIn() {
  const { state, say } = useApp();
  const address = state.network?.sign_in ?? "";
  const opened = useRef("");
  const open = useCallback(
    () => invoke("open_sign_in", { address }).catch((error) => say(String(error))),
    [address, say]
  );
  useEffect(() => {
    // Only for a sign-in that starts while the window is open.
    if (address && address !== opened.current) {
      opened.current = address;
      open();
    }
  }, [address, open]);
  if (!address || linkOf(state) !== "none") return null;
  return (
    <div className="notice warning">
      <span className="grow">Finish signing in to {serverNameOf(state)} in your browser</span>
      <Button onClick={open}>Open Again</Button>
    </div>
  );
}

const serverNameOf = (state: State) => (state.network ? serverName(state.network) : "");

function Waiting() {
  const { state, ask, now, say } = useApp();
  const [since] = useState(() => {
    const at = Number(localStorage.getItem("requested")) || Math.floor(Date.now() / 1000);
    localStorage.setItem("requested", String(at));
    return at;
  });
  const network = state.network;
  if (!network) return null;
  return (
    <div className="alone">
      <section className="card">
        <div className="status">
          <span className="badge accent">
            <Icon name="clock" size={20} />
          </span>
          <div>
            <h2>Waiting For Approval</h2>
            <p className="note">Your administrator needs to approve this device</p>
          </div>
        </div>
        <div className="box">
          <Row title="Server">{serverName(network)}</Row>
          <Row title="Device">
            {network.device} · {systemName}
          </Row>
          <Row title="Requested">{clock(since, now)}</Row>
          <Row title="Status">
            <Pill tone="accent" icon="clock">
              Pending Approval
            </Pill>
          </Row>
        </div>
        <p className="note">
          ZTNET connects by itself once you are approved. You can close this window.
        </p>
        <div className="buttons spread">
          <Button
            onClick={async () => {
              if ((await ask({ op: "sign_out" })) !== null) localStorage.removeItem("requested");
            }}
          >
            Cancel Request
          </Button>
          <Button
            kind="primary"
            onClick={async () => {
              await invoke("refresh");
              say("Your administrator has not approved this device yet");
            }}
          >
            Check Again
          </Button>
        </div>
      </section>
    </div>
  );
}

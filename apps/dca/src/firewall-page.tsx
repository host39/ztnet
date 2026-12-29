import { type Mode, useApp, wallOf } from "@app/context";
import {
  accessOf,
  allowing,
  appName,
  attemptSite,
  clock,
  describe,
  firewallWarning,
  isOn,
  isProgram,
  linkOf,
  listApps,
  open,
  opensNow,
  plural,
  quote,
  siteOf,
  targetOf,
  triesOf,
  whyBlocked,
} from "@app/model";
import {
  AppIcon,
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
import type { App, Attempt } from "@app/state";
import { onWindows } from "@app/system";
import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";

const groups = [
  ["user", "User Apps"],
  ["system", "System Apps"],
  ["all", "All Apps"],
] as const;

const filters = ["Any Access", "Blocked", "Limited", "Skips Exit", "Has Attempts"] as const;

/** Windows cannot send one app around the exit node. */
const offered = filters.filter((filter) => !onWindows || filter !== "Skips Exit");

const modes = [
  ["network", "Network Only"],
  ["firewall", "Firewall Only"],
  ["both", "Network And Firewall"],
] as const;

function modeOf(network: boolean, firewall: boolean): Mode | null {
  if (network) return firewall ? "both" : "network";
  return firewall ? "firewall" : null;
}

export function FirewallPage({ embedded = false }: { embedded?: boolean }) {
  const { state, apps, app: chosen, openRule, show, setMode, tell } = useApp();
  const [group, setGroup] = useState<(typeof groups)[number][0]>("user");
  const [filter, setFilter] = useState<(typeof filters)[number]>("Any Access");
  const wall = wallOf(state);
  const link = linkOf(state);
  const running = isOn(link);
  const all = listApps(apps, wall);
  const rows = all
    .filter((app) => group === "all" || app.system === (group === "system"))
    .map((app) => ({
      app,
      access: accessOf(wall.rules.apps.find((rule) => rule.app === app.id)),
      tries: triesOf(wall.activity.filter((attempt) => attempt.app === app.id)),
    }))
    .filter(({ access, tries }) => {
      if (filter === "Blocked") return !access.allowed;
      if (filter === "Limited") return access.limited;
      if (filter === "Skips Exit") return access.skipExit;
      return filter !== "Has Attempts" || tries > 0;
    });
  // Also an app the filter hides, or a program that has no rule yet.
  const opened = chosen
    ? (all.find((app) => app.id === chosen) ?? {
        id: chosen,
        name: appName(apps, chosen),
        icon: "",
        system: false,
      })
    : null;
  return (
    <>
      {embedded ? (
        <div className="filters">
          <Switch
            label="Enforce Firewall Rules"
            on={wall.status.on}
            onChange={(on) => tell({ op: "switch", on })}
          />
          <Button kind="primary" icon="plus" onClick={() => show("add-rule")}>
            Add Application
          </Button>
        </div>
      ) : (
        <PageHead title="Firewall" note="Works with or without the private network">
          <Segments
            label="Mode"
            options={modes}
            value={modeOf(running, wall.status.on)}
            onChange={setMode}
            disabled={!state.firewall}
          />
          <Button
            kind="primary"
            icon="plus"
            onClick={() => show("add-rule")}
            disabled={!state.firewall}
          >
            Add App
          </Button>
        </PageHead>
      )}
      {state.firewall_error && <Notice tone="danger">{state.firewall_error}</Notice>}
      {firewallWarning(wall) && <Notice tone="danger">{firewallWarning(wall)}</Notice>}
      {state.firewall && !wall.status.on && (
        <Notice tone="warning">The firewall is off. Your rules are kept but not enforced.</Notice>
      )}
      {wall.status.pending !== undefined && (
        <Notice
          tone="warning"
          action={<Button onClick={() => tell({ op: "confirm" })}>Keep The Change</Button>}
        >
          This change came from a remote session. Without a confirmation the previous rules come
          back in {plural(wall.status.pending, "second")}.
        </Notice>
      )}
      <div className="filters">
        <Segments label="Apps" options={groups} value={group} onChange={setGroup} />
        <Chips options={offered} value={filter} onChange={setFilter} />
      </div>
      <div className={opened ? "columns rule-open" : ""}>
        <Card>
          <table>
            <thead>
              <tr>
                <th>App</th>
                <th>Access</th>
                <th>Destinations</th>
                {!onWindows && <th>Route</th>}
                <th>Attempts This Week</th>
              </tr>
            </thead>
            <tbody>
              {rows.map(({ app, access, tries }) => (
                <tr key={app.id} className={app.id === chosen ? "chosen" : ""}>
                  <td>
                    <button type="button" className="app-name" onClick={() => openRule(app.id)}>
                      <AppIcon app={app} />
                      {app.name}
                    </button>
                    {app.uncovered && <Pill tone="warning">Not Covered</Pill>}
                  </td>
                  <td>
                    {access.allowed ? (
                      <Pill tone="good" icon="check">
                        Allowed
                      </Pill>
                    ) : (
                      <Pill tone="danger" icon="close">
                        Blocked
                      </Pill>
                    )}
                  </td>
                  <td>
                    {access.limited || access.excludes ? (
                      <Pill tone="accent">
                        {access.excludes ? "Exclusions" : "Limited"} ({access.sites.length})
                      </Pill>
                    ) : (
                      <span className="note">{access.allowed ? "Any" : "None"}</span>
                    )}
                  </td>
                  {!onWindows && (
                    <td>
                      {access.skipExit ? (
                        <Pill tone="warning">Skips Exit</Pill>
                      ) : (
                        <span className="note">Through Exit</span>
                      )}
                    </td>
                  )}
                  <td className={tries > 0 ? "warning" : "note"}>{tries}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {rows.length === 0 && <p className="empty">No app like this</p>}
        </Card>
        {opened && <RulePanel key={opened.id} app={opened} onClose={() => openRule("")} />}
      </div>
    </>
  );
}

function RulePanel({ app, onClose }: { app: App; onClose: () => void }) {
  const { state, now, setAccess, tell, copy } = useApp();
  const wall = wallOf(state);
  const access = accessOf(wall.rules.apps.find((rule) => rule.app === app.id));
  const attempts = wall.activity.filter((attempt) => attempt.app === app.id);
  // Limit is switched on but has no destination yet, so there is nothing to save.
  const [draft, setDraft] = useState(false);
  // Destinations switched off stay at hand while the panel is open.
  const [kept, setKept] = useState<string[]>([]);
  const [adding, setAdding] = useState(false);
  const limited = access.limited || draft;
  const limit = (on: boolean) => {
    if (!on) {
      setDraft(false);
      setAdding(false);
      if (access.limited) {
        setKept(access.sites);
        setAccess(app.id, { ...access, limited: false, sites: [] });
      }
      return;
    }
    if (kept.length > 0)
      setAccess(app.id, { ...access, allowed: true, limited: true, sites: kept });
    else {
      setDraft(true);
      setAdding(true);
    }
  };
  const add = (site: string) => {
    const sites = access.sites.includes(site) ? access.sites : [...access.sites, site];
    setAccess(app.id, { ...access, allowed: true, limited: true, sites });
    setDraft(false);
    setAdding(false);
  };
  if (access.excludes) {
    return (
      <section className="card panel" aria-label={`${app.name} Rule`}>
        <header>
          <AppIcon app={app} />
          <h2 className="grow">{app.name}</h2>
          <IconButton icon="close" label="Close" onClick={onClose} />
        </header>
        <Row title="Everything Except These Sites" note="Edit this rule in Palladium." />
        <ul className="sites">
          {access.sites.map((site) => (
            <li className="mono" key={site}>
              {site}
            </li>
          ))}
        </ul>
      </section>
    );
  }
  return (
    <section className="card panel" aria-label={`${app.name} Rule`}>
      <header>
        <AppIcon app={app} />
        <h2 className="grow">{app.name}</h2>
        <IconButton icon="close" label="Close" onClick={onClose} />
      </header>
      {app.uncovered && (
        <Notice tone="warning">
          Rules for this app do not reach it, because D-Bus starts it in a unit it shares. To block
          it, add its program by path.
        </Notice>
      )}
      {onWindows && <WebViewNotes app={app} restricted={!access.allowed || access.limited} />}
      {isProgram(app.id) && (
        <div className="program">
          <p className="mono">{app.id}</p>
          {!onWindows && (
            <p className="note">
              Started from a terminal, a program shares the terminal's rule. This command gives it
              its own.
            </p>
          )}
          <div className="buttons">
            {!onWindows && (
              <Button
                icon="copy"
                onClick={() =>
                  copy(`palladium-firewalld run ${quote(app.id)} -- ${quote(app.id)}`, "Command")
                }
              >
                Copy Command
              </Button>
            )}
            {wall.rules.apps.some((rule) => rule.app === app.id) && (
              <Button
                onClick={() => {
                  tell({ op: "remove", app: app.id });
                  onClose();
                }}
              >
                Remove Program
              </Button>
            )}
          </div>
        </div>
      )}
      <Row title="Network Access" note="Wi-Fi, wired and mobile">
        <Switch
          label="Network Access"
          on={access.allowed}
          onChange={(allowed) => setAccess(app.id, { ...open, skipExit: access.skipExit, allowed })}
        />
      </Row>
      <Row title="Limit To Destinations" note="Everything else is blocked">
        <Switch label="Limit To Destinations" on={limited} onChange={limit} />
      </Row>
      {limited && (
        <div className="sites">
          {access.sites.map((site) => (
            <div key={site} className="site">
              <span className="mono grow">{site}</span>
              <IconButton
                icon="close"
                label={`Remove ${site}`}
                onClick={() =>
                  setAccess(app.id, {
                    ...access,
                    sites: access.sites.filter((one) => one !== site),
                  })
                }
              />
            </div>
          ))}
          {access.sites.length === 1 && (
            <p className="note">Without a destination the app is blocked</p>
          )}
          {adding ? (
            <AddSite onAdd={add} onCancel={() => setAdding(false)} />
          ) : (
            <Button icon="plus" onClick={() => setAdding(true)}>
              Add Domain Or IP
            </Button>
          )}
        </div>
      )}
      {!onWindows && (
        <Row
          title="Route"
          note={
            access.skipExit ? "Bypasses an active Tailscale exit node" : "Follows the exit node"
          }
        >
          <Segments
            label="Route"
            options={
              [
                ["exit", "Exit"],
                ["skip", "Skip Exit"],
              ] as const
            }
            value={access.skipExit ? "skip" : "exit"}
            onChange={(value) => setAccess(app.id, { ...access, skipExit: value === "skip" })}
          />
        </Row>
      )}
      <div className="panel-title">
        <h3 className="grow">Blocked Attempts</h3>
        <span className="note">This Week</span>
      </div>
      {attempts.length === 0 && <p className="empty">None</p>}
      {attempts.slice(0, 20).map((attempt) => (
        <div
          key={`${attempt.destination} ${attempt.domain ?? ""} ${attempt.reason}`}
          className="row"
        >
          <div className="grow">
            <div className="mono">{targetOf(attempt)}</div>
            <div className="note">
              {plural(attempt.count, "try", "tries")} · {clock(attempt.last, now)}
            </div>
          </div>
          <AllowButton attempt={attempt} />
        </div>
      ))}
    </section>
  );
}

function AddSite({ onAdd, onCancel }: { onAdd: (site: string) => void; onCancel: () => void }) {
  const [text, setText] = useState("");
  const [wrong, setWrong] = useState(false);
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        const site = siteOf(text);
        if (site) onAdd(site);
        else setWrong(true);
      }}
    >
      <Field
        label="Domain, Address Or CIDR"
        value={text}
        onChange={(value) => {
          setText(value);
          setWrong(false);
        }}
        error={wrong ? "This is neither a domain nor an address" : ""}
        mono
        focus
      />
      <div className="buttons">
        <Button kind="primary" submit>
          Add
        </Button>
        <Button onClick={onCancel}>Cancel</Button>
      </div>
    </form>
  );
}

/** Opens a blocked destination for its app, or says that the rule already does. */
export function AllowButton({ attempt }: { attempt: Attempt }) {
  const { state, setAccess } = useApp();
  const rule = wallOf(state).rules.apps.find((one) => one.app === attempt.app);
  if (rule?.mode === "except") return <span className="note">Managed In Palladium</span>;
  if (opensNow(attempt, rule)) return <Pill tone="good">Allowed Now</Pill>;
  return (
    <Button onClick={() => setAccess(attempt.app, allowing(accessOf(rule), attemptSite(attempt)))}>
      Allow
    </Button>
  );
}

/** What rules mean around the shared WebView2 of Windows. */
function WebViewNotes({ app, restricted }: { app: App; restricted: boolean }) {
  if (app.id.toLowerCase().endsWith("\\msedgewebview2.exe")) {
    return (
      <Notice tone="warning">A rule for this program holds for every app that uses it.</Notice>
    );
  }
  // A Store app cannot be looked into, so it is told as well.
  if (!restricted || (!app.webview && isProgram(app.id))) return null;
  return (
    <Notice tone="warning">
      {app.webview ? "This app shows" : "If this app shows"} web pages with Microsoft Edge WebView2,
      this rule does not reach them. The program Microsoft Edge WebView2 has a rule of its own.
    </Notice>
  );
}

export function AddRule({ onClose }: { onClose: () => void }) {
  const { state, apps, openRule, setAccess } = useApp();
  const [query, setQuery] = useState("");
  const words = query.trim().toLowerCase();
  const wall = wallOf(state);
  const ruled = new Set(wall.rules.apps.map((rule) => rule.app));
  const found = listApps(apps, wall).filter(
    (app) => !ruled.has(app.id) && app.name.toLowerCase().includes(words)
  );
  const [error, setError] = useState("");
  // The shell finds the program's real file, which is what the firewall compares.
  const add = async (find: () => Promise<string | null>) => {
    try {
      const path = await find();
      if (path === null) return;
      if (!ruled.has(path)) await setAccess(path, open);
      pick(path);
    } catch (reason) {
      setError(String(reason));
    }
  };
  const pick = (id: string) => {
    openRule(id);
    onClose();
  };
  return (
    <Dialog title="Add App Or Program" onClose={onClose}>
      <div className="dialog-body">
        <Field
          label="App Name, Or The Path Or Command Of A Program"
          value={query}
          onChange={(value) => {
            setQuery(value);
            setError("");
          }}
          error={error}
          focus
        />
        <div className="box scroll">
          {found.map((app) => (
            <button key={app.id} type="button" className="pick" onClick={() => pick(app.id)}>
              <AppIcon app={app} />
              <span className="grow">{app.name}</span>
              {app.system && <span className="note">System</span>}
            </button>
          ))}
          {words && (
            <button
              type="button"
              className="pick"
              onClick={() => add(() => invoke<string>("program", { text: query }))}
            >
              <span className="mono grow">{query.trim()}</span>
              <span className="note">Add Program</span>
            </button>
          )}
          {found.length === 0 && !words && <p className="empty">No installed app without a rule</p>}
        </div>
        <div className="buttons">
          <Button onClick={() => add(() => invoke<string | null>("pick_program"))}>
            Choose A File
          </Button>
          <span className="note">
            Any program on this computer{!onWindows && ", AppImages included"}
          </span>
        </div>
      </div>
    </Dialog>
  );
}

export function ActivityPage({ embedded = false }: { embedded?: boolean }) {
  const { state, apps, now } = useApp();
  const [app, setApp] = useState("");
  const wall = wallOf(state);
  const attempts = wall.activity
    .filter((attempt) => app === "" || attempt.app === app)
    .toSorted((one, other) => other.last - one.last);
  const named = [...new Set(wall.activity.map((attempt) => attempt.app))];
  if (!embedded && !onWindows) {
    return (
      <>
        <PageHead title="Activity" note="Changes to your connection. Traffic is not recorded." />
        <Changes />
      </>
    );
  }
  return (
    <>
      {!embedded && (
        <PageHead
          title="Activity"
          note="Blocked attempts from apps with rules, and changes to your connection."
        />
      )}
      <div className={embedded ? "" : "columns"}>
        <Card
          title="Blocked Attempts"
          side={
            <select aria-label="App" value={app} onChange={(event) => setApp(event.target.value)}>
              <option value="">All Apps</option>
              {named.map((id) => (
                <option key={id} value={id}>
                  {appName(apps, id)}
                </option>
              ))}
            </select>
          }
        >
          <table>
            <thead>
              <tr>
                <th>Time</th>
                <th>App</th>
                <th>Destination</th>
                <th>Why</th>
                <th>Tries</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {attempts.map((attempt) => (
                <tr
                  key={`${attempt.app} ${attempt.destination} ${attempt.domain ?? ""} ${attempt.reason}`}
                >
                  <td className="note">{clock(attempt.last, now)}</td>
                  <td>
                    <strong>{appName(apps, attempt.app)}</strong>
                  </td>
                  <td className="mono">{targetOf(attempt)}</td>
                  <td className="note">{whyBlocked(attempt)}</td>
                  <td className="note">{attempt.count}</td>
                  <td className="end">
                    <AllowButton attempt={attempt} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          {attempts.length === 0 && <p className="empty">Nothing was blocked this week</p>}
        </Card>
        {!embedded && <Changes />}
      </div>
    </>
  );
}

function Changes() {
  const { state, now } = useApp();
  return (
    <Card title="Connection Changes">
      {state.changes.length === 0 && <p className="empty">Nothing yet</p>}
      {state.changes.map((change) => {
        const { title, reason } = describe(change);
        return (
          <Row key={`${change.at} ${change.event}`} title={title} note={reason}>
            <span className="note">{clock(change.at, now)}</span>
          </Row>
        );
      })}
    </Card>
  );
}

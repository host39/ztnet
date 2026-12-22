import { type Mode, useApp, wallOf } from "@app/context";
import {
  accessOf,
  allowing,
  appName,
  attemptSite,
  clock,
  describe,
  linkOf,
  listApps,
  open,
  opensNow,
  plural,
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
import { useState } from "react";

const filters = ["All Apps", "Blocked", "Limited", "Skips Exit", "Has Attempts"] as const;

const modes = [
  ["network", "Network Only"],
  ["firewall", "Firewall Only"],
  ["both", "Network And Firewall"],
] as const;

function modeOf(network: boolean, firewall: boolean): Mode | null {
  if (network) return firewall ? "both" : "network";
  return firewall ? "firewall" : null;
}

export function FirewallPage() {
  const { state, apps, app: chosen, openRule, show, setMode, tell } = useApp();
  const [filter, setFilter] = useState<(typeof filters)[number]>("All Apps");
  const wall = wallOf(state);
  const link = linkOf(state);
  const running = link === "connected" || link === "connecting" || link === "paused";
  const all = listApps(apps, wall);
  const rows = all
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
    ? (all.find((app) => app.id === chosen) ?? { id: chosen, name: chosen, icon: "" })
    : null;
  return (
    <>
      <PageHead title="Firewall" note="Works with or without the private network">
        <Pill tone="accent">Linux Only For Now</Pill>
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
          Add App Rule
        </Button>
      </PageHead>
      {state.firewall_error && <Notice tone="danger">{state.firewall_error}</Notice>}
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
      <Chips options={filters} value={filter} onChange={setFilter} />
      <div className={opened ? "columns rule-open" : ""}>
        <Card>
          <table>
            <thead>
              <tr>
                <th>App</th>
                <th>Access</th>
                <th>Destinations</th>
                <th>Route</th>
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
                    {access.limited ? (
                      <Pill tone="accent">Limited ({access.sites.length})</Pill>
                    ) : (
                      <span className="note">{access.allowed ? "Any" : "None"}</span>
                    )}
                  </td>
                  <td>
                    {access.skipExit ? (
                      <Pill tone="warning">Skips Exit</Pill>
                    ) : (
                      <span className="note">Through Exit</span>
                    )}
                  </td>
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
  const { state, now, setAccess } = useApp();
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
  return (
    <section className="card panel" aria-label={`${app.name} Rule`}>
      <header>
        <AppIcon app={app} />
        <h2 className="grow">{app.name}</h2>
        <IconButton icon="close" label="Close" onClick={onClose} />
      </header>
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
      <Row
        title="Route"
        note={
          access.skipExit ? "Uses the normal connection, not the exit" : "Follows the exit node"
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
      <div className="panel-title">
        <h3 className="grow">Blocked Attempts</h3>
        <span className="note">This Week</span>
      </div>
      {attempts.length === 0 && <p className="empty">None</p>}
      {attempts.slice(0, 20).map((attempt) => (
        <div key={`${attempt.destination} ${attempt.reason}`} className="row">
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
  if (opensNow(attempt, rule)) return <Pill tone="good">Allowed Now</Pill>;
  return (
    <Button onClick={() => setAccess(attempt.app, allowing(accessOf(rule), attemptSite(attempt)))}>
      Allow
    </Button>
  );
}

export function AddRule({ onClose }: { onClose: () => void }) {
  const { state, apps, openRule } = useApp();
  const [query, setQuery] = useState("");
  const words = query.trim().toLowerCase();
  const wall = wallOf(state);
  const ruled = new Set(wall.rules.apps.map((rule) => rule.app));
  const found = listApps(apps, wall).filter(
    (app) => !ruled.has(app.id) && app.name.toLowerCase().includes(words)
  );
  const path = query.trim().startsWith("/") ? query.trim() : "";
  const pick = (id: string) => {
    openRule(id);
    onClose();
  };
  return (
    <Dialog title="Add App Rule" onClose={onClose}>
      <div className="dialog-body">
        <Field label="App Name, Or The Path Of A Program" value={query} onChange={setQuery} focus />
        <div className="box scroll">
          {path && (
            <button type="button" className="pick" onClick={() => pick(path)}>
              <span className="mono grow">{path}</span>
              Program
            </button>
          )}
          {found.map((app) => (
            <button key={app.id} type="button" className="pick" onClick={() => pick(app.id)}>
              <AppIcon app={app} />
              <span className="grow">{app.name}</span>
            </button>
          ))}
          {found.length === 0 && !path && <p className="empty">No installed app like this</p>}
        </div>
      </div>
    </Dialog>
  );
}

export function ActivityPage() {
  const { state, apps, now } = useApp();
  const [app, setApp] = useState("");
  const wall = wallOf(state);
  const attempts = wall.activity
    .filter((attempt) => app === "" || attempt.app === app)
    .toSorted((one, other) => other.last - one.last);
  const named = [...new Set(wall.activity.map((attempt) => attempt.app))];
  return (
    <>
      <PageHead
        title="Activity"
        note="Blocked attempts from apps with rules, and changes to your connection. Allowed traffic is not recorded."
      />
      <div className="columns">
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
                <tr key={`${attempt.app} ${attempt.destination} ${attempt.reason}`}>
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
        <Changes />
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

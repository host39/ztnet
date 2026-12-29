import { type Page, type Popup, useApp, wallOf } from "@app/context";
import { AllowButton } from "@app/firewall-page";
import { Icon, type IconName } from "@app/icons";
import { appName, explain, listApps, plural, targetOf } from "@app/model";
import { Button, Dialog } from "@app/parts";
import { hasFirewall, held, onWindows, trayName } from "@app/system";
import { Fragment, useEffect, useRef, useState } from "react";

type Hit = { key: string; icon: IconName; title: string; where: string; open: () => void };

const everyPage: [Page, string, IconName, string][] = [
  ["home", "Home", "home", "connect status address"],
  ["exits", "Exit Nodes", "globe", "vpn country"],
  ["trusted", "Trusted Networks", "wifi", "pause home router"],
  ["firewall", "Firewall", "shield", "apps rules block"],
  ["activity", "Activity", "pulse", "attempts changes"],
  [
    "settings",
    "Settings",
    "settings",
    `theme accent colour backup restore dns device name login ${trayName} optional palladium`,
  ],
];
const pages = everyPage.filter(([page]) => onWindows || page !== "firewall");

export function Search({ onClose }: { onClose: () => void }) {
  const { state, apps, go, openRule, show } = useApp();
  const [query, setQuery] = useState("");
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);
  const words = query.trim().toLowerCase();
  const wall = wallOf(state);
  const listed = listApps(apps, wall);
  const answer = words.length < 3 ? null : explain(words, listed, wall);
  const leave = (open: () => void) => () => {
    onClose();
    open();
  };
  const popup = (name: Popup) => () => show(name);
  const has = (text: string) => text.toLowerCase().includes(words);
  const hits: Hit[] =
    words.length < 2
      ? []
      : [
          ...pages
            .filter(([, title, , more]) => has(title) || has(more))
            .map(([page, title, icon]) => ({
              key: page,
              icon,
              title,
              where: "Page",
              open: () => go(page),
            })),
          ...(has("help keyboard shortcuts")
            ? [
                {
                  key: "help",
                  icon: "help" as const,
                  title: "Help",
                  where: "Page",
                  open: popup("help"),
                },
              ]
            : []),
          ...listed
            .filter((app) => has(app.name))
            .slice(0, 6)
            .map((app) => ({
              key: `app ${app.id}`,
              icon: "shield" as const,
              title: app.name,
              where: "Firewall",
              open: () => openRule(app.id),
            })),
          ...wall.activity
            .filter((attempt) => has(targetOf(attempt)))
            .slice(0, 6)
            .map((attempt) => ({
              key: `${attempt.app} ${attempt.destination} ${attempt.reason}`,
              icon: "pulse" as const,
              title: `${targetOf(attempt)} Blocked ${plural(attempt.count, "Time")}`,
              where: appName(apps, attempt.app),
              open: () => openRule(attempt.app),
            })),
        ];
  return (
    <Dialog title="Search" onClose={onClose} bare wide>
      <form
        className="search"
        onSubmit={(event) => {
          event.preventDefault();
          if (hits[0]) leave(hits[0].open)();
        }}
      >
        <Icon name="search" size={18} />
        <input
          ref={input}
          aria-label="Search"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
        <kbd>Esc</kbd>
      </form>
      {answer && (
        <div className="answer">
          <p>{answer.text}</p>
          <div className="buttons">
            {answer.attempt && (
              <Fragment>
                <span className="mono">{targetOf(answer.attempt)}</span>
                <AllowButton attempt={answer.attempt} />
              </Fragment>
            )}
            <Button onClick={leave(() => openRule(answer.app.id))}>
              Open {answer.app.name} Rule
            </Button>
          </div>
          <p className="note">Based on this device's rules and blocked attempts</p>
        </div>
      )}
      <div className="hits">
        {hits.map((hit) => (
          <button key={hit.key} type="button" className="pick" onClick={leave(hit.open)}>
            <Icon name={hit.icon} />
            <span className="grow">{hit.title}</span>
            <span className="note">{hit.where}</span>
          </button>
        ))}
        {words.length < 2 && (
          <p className="empty">
            {hasFirewall
              ? "Find an app, a destination or a page, or ask why an app is blocked"
              : "Find a page or a setting"}
          </p>
        )}
        {words.length >= 2 && hits.length === 0 && !answer && (
          <p className="empty">Nothing found</p>
        )}
      </div>
    </Dialog>
  );
}

const shortcuts = [
  ["Open Help", ["Shift ?"]],
  ["Search", [`${held} K`]],
  ["Connect Or Disconnect", [`${held} Shift C`]],
  ["Go To Home", ["G", "H"]],
  ["Go To Exit Nodes", ["G", "E"]],
  ["Go To Trusted Networks", ["G", "T"]],
  ...(onWindows ? ([["Go To Firewall", ["G", "F"]]] as const) : []),
  ["Go To Activity", ["G", "A"]],
  ["Open Settings", [`${held} ,`]],
  ["Close A Pop-Up", ["Esc"]],
] as const;

const parts = [
  ["Connect", "Joins this device to the network. Your administrator decides what it can reach."],
  [
    "Exit Node",
    "Sends internet traffic out through another place. Addresses of the network never use it.",
  ],
  [
    "Trusted Networks",
    "ZTNET pauses where the home router already reaches the lab, and resumes when you leave.",
  ],
  ...(hasFirewall
    ? ([["Firewall", "Blocks or limits apps, with or without the private network."]] as const)
    : []),
] as const;

export function Help({ onClose }: { onClose: () => void }) {
  return (
    <Dialog title="Help" onClose={onClose} wide>
      <div className="help">
        <section>
          <h3>Keyboard Shortcuts</h3>
          {shortcuts.map(([title, keys]) => (
            <div key={title} className="row">
              <span className="grow">{title}</span>
              {keys.map((key) => (
                <kbd key={key}>{key}</kbd>
              ))}
            </div>
          ))}
        </section>
        <section>
          <h3>How ZTNET Works</h3>
          {parts.map(([title, text]) => (
            <div key={title} className="row">
              <div>
                <strong>{title}</strong>
                <p className="note">{text}</p>
              </div>
            </div>
          ))}
        </section>
      </div>
    </Dialog>
  );
}

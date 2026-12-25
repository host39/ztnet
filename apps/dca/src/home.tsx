import { useApp, wallOf } from "@app/context";
import { Icon } from "@app/icons";
import {
  accessOf,
  appName,
  clock,
  describe,
  firewallState,
  firewallWarning,
  isOn,
  isToday,
  linkOf,
  linkReason,
  networkName,
  pauseNote,
  plural,
  serverName,
  targetOf,
  triesOf,
} from "@app/model";
import { Button, Card, Fact, Notice, PageHead, Pill, Row, Switch } from "@app/parts";
import type { Network } from "@app/state";
import { hasFirewall } from "@app/system";
import { useEffect, useState } from "react";

const greeting = (hour: number) =>
  hour < 12 ? "Good Morning" : hour < 18 ? "Good Afternoon" : "Good Evening";

export function Home() {
  const { state, now, go } = useApp();
  const first = state.network?.member.split(" ")[0] ?? "";
  const date = now.toLocaleDateString("en-US", { weekday: "long", month: "long", day: "numeric" });
  return (
    <>
      <PageHead title={`${greeting(now.getHours())}${first && `, ${first}`}`} note={date} />
      <div className="columns">
        <div>
          <Status />
          {state.network && linkOf(state) !== "none" && <Traffic network={state.network} />}
          {hasFirewall && <FirewallSummary />}
        </div>
        <div>
          {state.network && linkOf(state) !== "none" && (
            <Card title="What Your Administrator Allows">
              <Row title="Use Exit Nodes">
                <Allowed yes={state.network.exits.length > 0} />
              </Row>
              <Row title="Offer This Device As Exit">
                <Allowed yes={state.network.offers_exit} />
              </Row>
              <Row title="Lab Services">
                <span className="note">Set by your administrator</span>
              </Row>
              <p className="empty note">
                ZTNET shows only this device. Other devices stay private.
              </p>
            </Card>
          )}
          <Recent onAll={() => go("activity")} />
        </div>
      </div>
    </>
  );
}

const Allowed = ({ yes }: { yes: boolean }) =>
  yes ? (
    <Pill tone="good" icon="check">
      Allowed
    </Pill>
  ) : (
    <Pill tone="quiet" icon="lock">
      Not Allowed
    </Pill>
  );

function Status() {
  const { state, now, ask, show } = useApp();
  const [busy, setBusy] = useState(false);
  const link = linkOf(state);
  const { network, trusted } = state;
  if (!network || link === "none") {
    return (
      <Card>
        <div className="status">
          <span className="badge quiet">
            <Icon name="shield" size={22} />
          </span>
          <div className="grow">
            <h2>Not On A Network</h2>
            <p className="note">
              Join with the server address and token from your administrator.
              {hasFirewall && " The firewall also works without a network."}
            </p>
          </div>
          <Button kind="primary" onClick={() => show("join")} disabled={!network}>
            Join A Network
          </Button>
        </div>
      </Card>
    );
  }
  const connect = async (on: boolean) => {
    setBusy(true);
    await ask({ op: "connect", on });
    setBusy(false);
  };
  const name = networkName(network);
  const title = {
    connected: `Connected To ${name}`,
    connecting: "Connecting",
    paused: trusted?.paused ? `Paused At ${trusted.paused}` : "Paused",
    off: "Turned Off",
    waiting: "Waiting For Approval",
  }[link];
  return (
    <Card>
      <div className="status">
        <span
          className={`badge ${link === "connected" ? "good" : link === "paused" ? "warning" : "quiet"}`}
        >
          <Icon name={link === "paused" ? "pause" : "shield"} size={22} />
        </span>
        <div className="grow">
          <h2>
            {title}{" "}
            {link === "connected" && (
              <Pill tone="good" icon="check">
                Online
              </Pill>
            )}
          </h2>
          <p className="note">
            {linkReason(state, now)}. Server: {serverName(network)}.
          </p>
        </div>
        <Switch large label="ZTNET" disabled={busy} on={isOn(link)} onChange={connect} />
      </div>
      {trusted && trusted.networks.length > 0 && (
        <Row icon="pause" title="Pause At Home" note={pauseNote(trusted)}>
          <Switch
            label="Pause At Home"
            on={trusted.enabled}
            onChange={(on) => ask({ op: "pause_on_trusted", on })}
          />
        </Row>
      )}
      {network.health.length > 0 && link === "connected" && (
        <Notice tone="warning">{network.health[0]}</Notice>
      )}
      <div className="facts">
        <Fact label="My IPv4" value={network.ipv4} />
        <Fact label="My IPv6" value={network.ipv6} />
        <Fact label="My Name" value={network.dns_name || network.device} />
      </div>
    </Card>
  );
}

function Traffic({ network }: { network: Network }) {
  const { state, go, ask } = useApp();
  const exit = network.exits.find((one) => one.id === network.exit);
  const trusted = state.trusted;
  const offHere = trusted?.exit_only && trusted.paused;
  const names = trusted?.networks.map((one) => one.name) ?? [];
  return (
    <Card title="How Traffic Leaves This Device">
      <Row
        icon="globe"
        title="Exit Node"
        note={
          exit
            ? offHere
              ? `Off on ${trusted?.paused}, on again when you leave`
              : `Internet traffic goes out through ${exit.name}`
            : "Internet traffic goes out through your normal connection"
        }
      >
        <Button onClick={() => go("exits")}>
          {exit?.name ?? "None (Direct)"} <Icon name="forward" size={12} />
        </Button>
      </Row>
      <Row
        icon="lan"
        title="Local Network Access"
        note="Printers and devices on your network stay reachable while an exit node is in use"
      >
        <Switch
          label="Local Network Access"
          on={network.local_access}
          onChange={(on) => ask({ op: "local_access", on })}
        />
      </Row>
      <Row
        icon="lines"
        title="DNS"
        note={
          network.dns
            ? "Names of this network resolve through its DNS"
            : "Names of this network do not resolve"
        }
      >
        <Button onClick={() => go("settings")}>
          {network.dns ? "Network DNS" : "This Device"} <Icon name="forward" size={12} />
        </Button>
      </Row>
      <Row
        icon="wifi"
        title="Trusted Networks"
        note={
          names.length === 0
            ? "Trust your home network, and ZTNET can pause there"
            : names.join(" and ")
        }
      >
        <Button onClick={() => go("trusted")}>
          {plural(names.length, "Network")} <Icon name="forward" size={12} />
        </Button>
      </Row>
    </Card>
  );
}

function FirewallSummary() {
  const { state, now, go } = useApp();
  const wall = wallOf(state);
  const accesses = wall.rules.apps.map(accessOf);
  const today = wall.activity.filter((attempt) => isToday(attempt.last, now));
  const figures = [
    ["Apps With Rules", accesses.length, ""],
    ["Blocked", accesses.filter((access) => !access.allowed).length, "danger"],
    ["Limited To Destinations", accesses.filter((access) => access.limited).length, ""],
    ["Destinations Blocked Today", today.length, "warning"],
  ] as const;
  return (
    <Card
      title="Firewall"
      note={state.firewall ? firewallState(wall) : "Not running"}
      side={<Button onClick={() => go("firewall")}>Open Firewall</Button>}
    >
      {firewallWarning(wall) && <Notice tone="danger">{firewallWarning(wall)}</Notice>}
      <div className="figures">
        {figures.map(([label, value, tone]) => (
          <div key={label}>
            <span className="note">{label}</span>
            <strong className={value > 0 ? tone : ""}>{value}</strong>
          </div>
        ))}
      </div>
    </Card>
  );
}

function Recent({ onAll }: { onAll: () => void }) {
  const { state, apps, now } = useApp();
  const items = [
    ...state.changes.map((change) => ({
      key: `${change.at} ${change.event}`,
      at: change.at,
      ...describe(change),
      blocked: false,
    })),
    ...wallOf(state).activity.map((attempt) => ({
      key: `${attempt.app} ${attempt.destination} ${attempt.reason}`,
      at: attempt.last,
      title: appName(apps, attempt.app),
      reason: `${targetOf(attempt)} · ${plural(triesOf([attempt]), "try", "tries")}`,
      blocked: true,
    })),
  ]
    .sort((one, other) => other.at - one.at)
    .slice(0, 5);
  return (
    <Card
      title="Recent Activity"
      side={
        <button type="button" className="link" onClick={onAll}>
          View All
        </button>
      }
    >
      {items.length === 0 && <p className="empty">Nothing yet</p>}
      {items.map((item) => (
        <Row key={item.key} title={item.title} note={item.reason}>
          {item.blocked && <Pill tone="danger">Blocked</Pill>}
          <span className="note">{clock(item.at, now)}</span>
        </Row>
      ))}
    </Card>
  );
}

/** Keeps the clock on the page right, once a minute. */
export function useNow(): Date {
  const [now, setNow] = useState(() => new Date());
  useEffect(() => {
    const timer = setInterval(() => setNow(new Date()), 60_000);
    return () => clearInterval(timer);
  }, []);
  return now;
}

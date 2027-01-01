import type {
  App,
  AppRule,
  Attempt,
  Change,
  Firewall,
  Network,
  Preview,
  State,
  Trusted,
} from "@app/state";

export type Link = "none" | "waiting" | "connecting" | "connected" | "paused" | "off";

export function linkOf(state: State): Link {
  const backend = state.network?.state ?? "NoState";
  if (backend === "NeedsMachineAuth") return "waiting";
  if (backend === "NoState" || backend === "NeedsLogin") return "none";
  if (backend === "Running") return "connected";
  if (backend === "Starting") return "connecting";
  return state.trusted?.paused && !state.trusted.exit_only ? "paused" : "off";
}

/** Whether the member's switch is on. A pause at home leaves it on. */
export const isOn = (link: Link) =>
  link === "connected" || link === "connecting" || link === "paused";

/** What Pause At Home does now, under its switch. */
export function pauseNote(trusted: Trusted): string {
  const names = trusted.networks.map((one) => one.name).join(" and ");
  if (!names) return "Trust your home network first";
  const what = trusted.exit_only ? "the exit node" : "ZTNET";
  if (!trusted.enabled) return `Off, so ${what} also stays on at ${names}`;
  if (trusted.paused) {
    return trusted.exit_only
      ? `The exit node is off until you leave ${trusted.paused}. Turn this off to use it here`
      : `Paused until you leave ${trusted.paused}. Turn this off to connect here`;
  }
  return trusted.exit_only
    ? `Turns the exit node off on ${names}`
    : `Pauses the private network tunnel on ${names}`;
}

/** The server without its scheme; hosted Tailscale by its name. */
export function serverName(network: Network): string {
  if (network.server === "" || network.server === HOSTED) return "Tailscale";
  return network.server.replace(/^https?:\/\//, "").replace(/\/$/, "");
}

export const HOSTED = "https://controlplane.tailscale.com";

/** The network's own name when it is short, or its server. */
export const networkName = (network: Network) => network.name || serverName(network);

/** Without a network it was the setting. */
const left = (name: string) => (name ? `Because you left ${name}` : "You changed Pause At Home");

const about = {
  on: ["Connected", () => "You turned it on"],
  off: ["Turned Off", () => "You turned it off, so it stays off everywhere"],
  paused: ["Paused", (name: string) => `Because you are on ${name}, a trusted network`],
  resumed: ["Resumed", left],
  "exit-off": ["Exit Node Off", (name: string) => `Because you are on ${name}, a trusted network`],
  "exit-on": ["Exit Node On", left],
  exit: [
    "Exit Changed",
    (name: string) => (name ? `You switched to ${name}` : "You switched to None (Direct)"),
  ],
} as const;

export function describe(change: Change): { title: string; reason: string } {
  const [title, reason] = about[change.event as keyof typeof about] ?? [
    change.event,
    () => change.network,
  ];
  return { title, reason: reason(change.network) };
}

const time = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit" });
const day = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric" });

const midnight = (now: Date) => new Date(now.getFullYear(), now.getMonth(), now.getDate());

export const isToday = (at: number, now: Date) => at * 1000 >= midnight(now).getTime();

/** 09:12 today, Yesterday 18:40, or Dec 17. */
export function clock(at: number, now: Date): string {
  const then = new Date(at * 1000);
  if (isToday(at, now)) return time.format(then);
  const yesterday = midnight(now);
  yesterday.setDate(yesterday.getDate() - 1);
  return then >= yesterday ? `Yesterday ${time.format(then)}` : day.format(then);
}

/** Why the connection is the way it is, under its status. */
export function linkReason(state: State, now: Date): string {
  const last = state.changes.find((change) => !change.event.startsWith("exit"));
  const paused = state.trusted?.paused ?? "";
  const label = state.network ? networkName(state.network) : "";
  switch (linkOf(state)) {
    case "connecting":
      return `Reaching ${label}`;
    case "paused":
      return last?.event === "paused"
        ? `On ${paused} since ${clock(last.at, now)}, a trusted network`
        : `On ${paused}, a trusted network`;
    case "off":
      return "It stays off until you turn it on, also after you leave a trusted network";
    case "connected":
      if (last?.event === "resumed") {
        return last.network
          ? `Resumed ${clock(last.at, now)} because you left ${last.network}, a trusted network`
          : `Resumed ${clock(last.at, now)} because you changed Pause At Home`;
      }
      if (last?.event === "on") return `You turned it on ${clock(last.at, now)}`;
      return `Connected to ${label}`;
    default:
      return "This device is on no private network";
  }
}

/** What an app may do, as the switches of its rule show it. */
export type Access = {
  allowed: boolean;
  skipExit: boolean;
  limited: boolean;
  sites: string[];
  excludes?: boolean;
};

export const open: Access = { allowed: true, skipExit: false, limited: false, sites: [] };

export function accessOf(rule: AppRule | undefined): Access {
  if (!rule) return open;
  return {
    allowed: rule.mode !== "block",
    skipExit: rule.skip_exit ?? false,
    limited: rule.mode === "limit",
    ...(rule.mode === "except" ? { excludes: true } : {}),
    sites: rule.sites ?? [],
  };
}

/** Whether the firewall knows the app by the path of its program. */
export const isProgram = (app: string) => /^(\/|[A-Za-z]:\\)/.test(app);

/** The rule that says this, or null when it is what an app without a rule may do. */
export function ruleOf(app: string, access: Access): AppRule | null {
  const skip = access.skipExit ? { skip_exit: true } : {};
  // Without a destination left the app is blocked, never opened.
  if (!access.allowed || (access.limited && access.sites.length === 0)) {
    return { app, mode: "block", ...skip };
  }
  if (access.limited) return { app, mode: "limit", sites: access.sites, ...skip };
  // A program added by its path is only in the list because of its rule.
  return access.skipExit || isProgram(app) ? { app, mode: "allow", ...skip } : null;
}

/** Opens one destination: to a blocked app, only that one. */
export function allowing(access: Access, site: string): Access {
  if (!access.allowed) return { ...access, allowed: true, limited: true, sites: [site] };
  if (access.limited && !access.sites.includes(site)) {
    return { ...access, sites: [...access.sites, site] };
  }
  return access;
}

export const targetOf = (attempt: Attempt) => attempt.domain ?? attempt.destination;

/** The destination as a rule's site: the domain, or the one address as a CIDR. */
export function attemptSite(attempt: Attempt): string {
  if (attempt.domain) return attempt.domain;
  return `${attempt.destination}/${attempt.destination.includes(":") ? 128 : 32}`;
}

export const whyBlocked = (attempt: Attempt) =>
  attempt.reason === "app"
    ? "App is blocked"
    : attempt.reason === "except"
      ? "Excluded destination"
      : "Not in its destinations";

/** Whether the app's rule now opens what this attempt was blocked for. */
export function opensNow(attempt: Attempt, rule: AppRule | undefined): boolean {
  const access = accessOf(rule);
  if (!access.allowed) return false;
  if (!access.limited) return true;
  const site = attemptSite(attempt);
  return access.sites.some((one) => one === site || attempt.domain?.endsWith(`.${one}`));
}

/** What the member typed as a rule's site: a domain, an address or a CIDR, or null. */
export function siteOf(text: string): string | null {
  const site = text
    .trim()
    .toLowerCase()
    .replace(/^https?:\/\//, "")
    .replace(/^\*\./, "")
    .replace(/\.+$/, "");
  if (/^(\d{1,3}\.){3}\d{1,3}(\/\d{1,2})?$/.test(site)) {
    return site.includes("/") ? site : `${site}/32`;
  }
  if (/^[0-9a-f:]*:[0-9a-f:.]*(\/\d{1,3})?$/.test(site)) {
    return site.includes("/") ? site : `${site}/128`;
  }
  const domain = site.split("/")[0] ?? "";
  const label = "[a-z0-9_]([a-z0-9_-]{0,61}[a-z0-9_])?";
  return new RegExp(`^(${label}\\.)+[a-z][a-z0-9-]*$`).test(domain) ? domain : null;
}

/** A server address as the member may type it, or null when it is none. */
export function serverUrl(text: string): string | null {
  const trimmed = text.trim().replace(/\/+$/, "");
  const url = trimmed.includes("://") ? trimmed : `https://${trimmed}`;
  return /^https?:\/\/[A-Za-z0-9.\-_[\]:]+(\/\S*)?$/.test(url) ? url : null;
}

/** A device name as a DNS label, which is what the server keeps. */
export const hostName = (text: string) =>
  text
    .trim()
    .toLowerCase()
    .replace(/['’]/g, "")
    .replace(/[^a-z0-9-]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 63);

export const plural = (count: number, one: string, many = `${one}s`) =>
  `${count} ${count === 1 ? one : many}`;

const times = (count: number) => (count === 1 ? "once" : `${count} times`);

export const appName = (apps: App[], id: string) =>
  apps.find((app) => app.id === id)?.name ??
  id
    .split(/[\\/]/)
    .at(-1)
    ?.replace(/\.exe$/i, "") ??
  id;

/** The installed apps and those with a rule or an attempt: rules first, then attempts, then the
 * member's own apps. */
export function listApps(apps: App[], firewall: Firewall): App[] {
  const known = new Map(apps.map((app) => [app.id, app]));
  for (const { app } of [...firewall.rules.apps, ...firewall.activity]) {
    if (!known.has(app))
      known.set(app, { id: app, name: appName(apps, app), icon: "", system: false });
  }
  const rank = (app: App) =>
    firewall.rules.apps.some((rule) => rule.app === app.id)
      ? 0
      : firewall.activity.some((attempt) => attempt.app === app.id)
        ? 1
        : 2;
  return [...known.values()].sort(
    (one, other) =>
      rank(one) - rank(other) ||
      Number(one.system) - Number(other.system) ||
      one.name.localeCompare(other.name)
  );
}

export const triesOf = (attempts: Attempt[]) =>
  attempts.reduce((sum, attempt) => sum + attempt.count, 0);

export type Explanation = { app: App; text: string; attempt: Attempt | null };

/** An answer about one app from this device's own rules and blocked attempts. */
export function explain(query: string, apps: App[], firewall: Firewall): Explanation | null {
  const words = query.toLowerCase();
  const [app] = apps
    .filter((one) => one.name.length > 2 && words.includes(one.name.toLowerCase()))
    .sort((one, other) => other.name.length - one.name.length);
  if (!app) return null;
  const rule = firewall.rules.apps.find((one) => one.app === app.id);
  const access = accessOf(rule);
  const attempts = firewall.activity.filter((attempt) => attempt.app === app.id);
  const last = attempts.toSorted((one, other) => other.last - one.last)[0];
  let text = `${app.name} is allowed.`;
  if (!firewall.status.on) {
    text = `The firewall is off, so ${app.name} may connect to anything.`;
  } else if (!access.allowed) text = `You blocked ${app.name}.`;
  else if (access.limited) text = `${app.name} is limited to ${access.sites.join(", ")}.`;
  if (access.skipExit) text += " It skips the exit node.";
  text += last
    ? ` It was stopped ${times(triesOf(attempts))} this week, last at ${targetOf(last)}.`
    : " No attempt was blocked this week.";
  return { app, text, attempt: last && !opensNow(last, rule) ? last : null };
}

/** A path as one word of a shell command. */
export const quote = (path: string) =>
  /^[\w./+-]+$/.test(path) ? path : `'${path.replaceAll("'", "'\\''")}'`;

/** What the firewall does now: a switch that is on does not prove that the rules are in force. */
export function firewallState({ status }: Firewall): "On" | "Off" | "Not Enforced" {
  if (!status.on) return "Off";
  return status.enforcing && status.damaged !== "lost" ? "On" : "Not Enforced";
}

/** What is wrong with the rules in force, for a warning; "" when nothing is. */
export function firewallWarning({ status }: Firewall): string {
  if (status.damaged === "lost") {
    return "The rules file is damaged and no rule is enforced. Add a rule or restore a backup.";
  }
  if (status.on && !status.enforcing) {
    return "The firewall is on, but its rules are not in force right now.";
  }
  if (status.damaged === "copy") {
    return "The rules file is damaged. The last good rules hold until you save a change.";
  }
  return "";
}

export type BackupFile = string | { handle: string };
export type PreviewOnly = { kind: "preview_only"; preview: Preview; mixed: boolean };
export type BackupSelection = PreviewOnly | { kind: "restore"; backup: string; preview: Preview };

/** Only a legacy file can enter the privileged preview and restore flow. */
export async function selectBackup(
  picked: BackupFile,
  compare: (backup: string) => Promise<Preview | null>,
  read: (handle: string) => Promise<PreviewOnly | null>,
  focused: () => boolean
): Promise<BackupSelection | null> {
  if (typeof picked !== "string") {
    if (!focused() || !picked.handle) return null;
    const result = await read(picked.handle);
    return focused() && result?.kind === "preview_only" ? result : null;
  }
  const preview = await compare(picked);
  return preview ? { kind: "restore", backup: picked, preview } : null;
}

import { invoke } from "@tauri-apps/api/core";

export type ExitNode = {
  id: string;
  name: string;
  online: boolean;
  address: string;
  country: string;
  city: string;
};

/** This device on the private network (`apps/device/src/desktop.rs`). */
export type Network = {
  state: string;
  sign_in: string;
  health: string[];
  server: string;
  name: string;
  member: string;
  device: string;
  dns_name: string;
  ipv4: string;
  ipv6: string;
  offers_exit: boolean;
  local_access: boolean;
  dns: boolean;
  exit: string;
  exits: ExitNode[];
};

export type TrustedNetwork = { name: string; ssid?: string; check: string; pin: string };

export type Trusted = {
  /** Pause At Home. */
  enabled: boolean;
  /** The network stays on at home and only the exit node goes off. */
  exit_only: boolean;
  /** The trusted network it is paused on, or empty. */
  paused: string;
  networks: TrustedNetwork[];
};

/** A connection change, the latest first. */
export type Change = { at: number; event: string; network: string };

/** One rule of the firewall's document (`docs/adr/003-firewall-enforcement.md`). */
export type AppRule = {
  app: string;
  mode: "allow" | "block" | "limit" | "except";
  sites?: string[];
  networks?: { wifi: boolean; mobile: boolean };
  skip_exit?: boolean;
};

/** A blocked attempt; repeats fold into one. Times are Unix seconds. */
export type Attempt = {
  app: string;
  destination: string;
  domain?: string;
  reason: "app" | "sites" | "except";
  count: number;
  first: number;
  last: number;
};

export type Firewall = {
  status: { on: boolean; enforcing: boolean; damaged?: "copy" | "lost"; pending?: number };
  rules: { apps: AppRule[] };
  activity: Attempt[];
  activity_error?: string;
};

/** What the shell sends every few seconds; a part it cannot read is null, with the reason. */
export type State = {
  network: Network | null;
  trusted: Trusted | null;
  changes: Change[];
  error: string;
  firewall: Firewall | null;
  firewall_error: string;
  palladium_installed?: boolean;
  headquarter_installed?: boolean;
};

/** Without `system` the member installed the app, or added the program by its path. With
 * `uncovered`, D-Bus starts the app where a rule for it does not reach. */
export type App = {
  id: string;
  name: string;
  icon: string;
  system: boolean;
  uncovered?: boolean;
  /** Shows web pages with the shared WebView2, which a rule for the app does not reach. */
  webview?: boolean;
};

export type Here = {
  online: boolean;
  ssid: string;
  check: string;
  passed: boolean;
  trusted: string;
};

export type Preview = { created: string; changes: string[]; skipped: string[] };

/** The requests `ztnet-firewalld desktop` answers. */
export type NetworkRequest =
  | { op: "connect" | "local_access" | "dns" | "pause_on_trusted"; on: boolean }
  | { op: "join"; server: string; token: string; device: string }
  | { op: "sign_out" | "here" | "backup" }
  | { op: "exit"; id: string }
  | { op: "rename"; device: string }
  | { op: "ping"; address: string }
  | { op: "trust"; name: string; any: boolean }
  | { op: "distrust"; name: string }
  | { op: "at_home"; exit_only: boolean }
  | { op: "preview" | "restore"; backup: string };

/** The requests the firewall helper answers. */
export type FirewallRequest =
  | { op: "switch"; on: boolean }
  | { op: "put"; rule: AppRule }
  | { op: "remove"; app: string }
  | { op: "confirm" };

export const network = <T = null>(request: NetworkRequest) => invoke<T>("network", { request });
export const firewall = (request: FirewallRequest) => invoke<null>("firewall", { request });

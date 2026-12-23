import type { Access } from "@app/model";
import type { App, Firewall, FirewallRequest, NetworkRequest, State } from "@app/state";
import { createContext, useContext } from "react";

export type Page = "home" | "exits" | "trusted" | "firewall" | "activity" | "settings";
export type Popup = "search" | "help" | "join" | "add-network" | "add-rule" | null;

export type AppContext = {
  state: State;
  apps: App[];
  now: Date;
  page: Page;
  go: (page: Page) => void;
  show: (popup: Popup) => void;
  /** The app whose rule is open on the Firewall page. */
  app: string;
  openRule: (app: string) => void;
  /** Sends a request; a refusal shows as a message and answers null. */
  ask: <T = true>(request: NetworkRequest) => Promise<T | null>;
  tell: (request: FirewallRequest) => Promise<void>;
  setAccess: (app: string, access: Access) => Promise<void>;
  setMode: (mode: Mode) => Promise<void>;
  say: (message: string) => void;
  copy: (text: string, label: string) => void;
};

export type Mode = "network" | "firewall" | "both";

export const Context = createContext<AppContext | null>(null);

export function useApp(): AppContext {
  const context = useContext(Context);
  if (!context) throw new Error("useApp needs the app around it");
  return context;
}

/** What the firewall helper reports, or an empty firewall while it does not answer. */
export const wallOf = (state: State): Firewall =>
  state.firewall ?? { status: { on: false, enforcing: false }, rules: { apps: [] }, activity: [] };

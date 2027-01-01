import {
  accessOf,
  allowing,
  appName,
  attemptSite,
  clock,
  describe as describeChange,
  explain,
  firewallState,
  firewallWarning,
  hostName,
  isOn,
  linkOf,
  linkReason,
  listApps,
  open,
  opensNow,
  pauseNote,
  quote,
  ruleOf,
  selectBackup,
  serverUrl,
  siteOf,
} from "@app/model";
import type { Attempt, Firewall, Network, State } from "@app/state";
import { describe, expect, test } from "@rstest/core";

const attempt: Attempt = {
  app: "weather",
  destination: "203.0.113.7",
  domain: "radar.weather.example",
  reason: "sites",
  count: 4,
  first: 0,
  last: 10,
};

const wall: Firewall = {
  status: { on: true, enforcing: true },
  rules: { apps: [{ app: "weather", mode: "limit", sites: ["api.weather.example"] }] },
  activity: [attempt],
};

const state = (backend: string, extra: Partial<State> = {}): State => ({
  network: { state: backend, name: "lab.example", server: "" } as Network,
  trusted: { enabled: true, exit_only: false, paused: "", networks: [] },
  changes: [],
  error: "",
  firewall: null,
  firewall_error: "",
  ...extra,
});

describe("rules", () => {
  test("an open app needs no rule", () => {
    expect(ruleOf("a", open)).toBeNull();
    expect(accessOf(undefined)).toEqual(open);
  });

  test("a limit without a destination blocks", () => {
    expect(ruleOf("a", { ...open, limited: true })).toEqual({ app: "a", mode: "block" });
  });

  test("allowing one destination opens a blocked app only for it", () => {
    const blocked = accessOf({ app: "a", mode: "block" });
    expect(ruleOf("a", allowing(blocked, "x.example"))).toEqual({
      app: "a",
      mode: "limit",
      sites: ["x.example"],
    });
  });

  test("a rule opens an attempt by its domain or a parent of it", () => {
    expect(opensNow(attempt, wall.rules.apps[0])).toBe(false);
    expect(opensNow(attempt, { app: "weather", mode: "limit", sites: ["weather.example"] })).toBe(
      true
    );
    expect(attemptSite({ ...attempt, domain: undefined })).toBe("203.0.113.7/32");
  });
});

describe("what a member types", () => {
  test("sites", () => {
    expect(siteOf("https://API.example.com/path")).toBe("api.example.com");
    expect(siteOf("192.0.2.1")).toBe("192.0.2.1/32");
    expect(siteOf("2001:db8::1")).toBe("2001:db8::1/128");
    expect(siteOf("two words")).toBeNull();
  });

  test("servers and device names", () => {
    expect(serverUrl("vpn.example/")).toBe("https://vpn.example");
    expect(serverUrl("")).toBeNull();
    expect(hostName("Sam’s Laptop!")).toBe("sams-laptop");
  });
});

describe("the connection", () => {
  const now = new Date(2026, 5, 10, 12, 0);
  const at = new Date(2026, 5, 10, 9, 12).getTime() / 1000;

  test("its state", () => {
    expect(linkOf(state("NeedsLogin"))).toBe("none");
    expect(linkOf(state("NeedsMachineAuth"))).toBe("waiting");
    expect(linkOf(state("Stopped"))).toBe("off");
    const trusted = { enabled: true, exit_only: false, paused: "Home", networks: [] };
    expect(linkOf(state("Stopped", { trusted }))).toBe("paused");
  });

  test("the switch stays on through a pause, and only the member turns it off", () => {
    expect(isOn("paused")).toBe(true);
    expect(isOn("connected")).toBe(true);
    expect(isOn("off")).toBe(false);
  });

  test("what Pause At Home does", () => {
    const home = { name: "Home", check: "192.0.2.1:443", pin: "" };
    const trusted = { enabled: true, exit_only: false, paused: "", networks: [home] };
    expect(pauseNote(trusted)).toBe("Pauses the private network tunnel on Home");
    expect(pauseNote({ ...trusted, exit_only: true })).toBe("Turns the exit node off on Home");
    expect(pauseNote({ ...trusted, paused: "Home" })).toBe(
      "Paused until you leave Home. Turn this off to connect here"
    );
    expect(pauseNote({ ...trusted, enabled: false })).toBe("Off, so ZTNET also stays on at Home");
    expect(pauseNote({ ...trusted, networks: [] })).toBe("Trust your home network first");
  });

  test("its reason", () => {
    const changes = [
      { at: at + 60, event: "exit", network: "gateway" },
      { at, event: "resumed", network: "Home" },
    ];
    expect(linkReason(state("Running", { changes }), now)).toBe(
      "Resumed 09:12 because you left Home, a trusted network"
    );
    expect(describeChange({ at, event: "resumed", network: "" }).reason).toBe(
      "You changed Pause At Home"
    );
  });

  test("times", () => {
    expect(clock(at, now)).toBe("09:12");
    expect(clock(at - 86_400, now)).toBe("Yesterday 09:12");
    expect(clock(at - 5 * 86_400, now)).toBe("Jun 5");
  });
});

test("search explains an app", () => {
  const apps = [{ id: "weather", name: "Weather Now", icon: "", system: false }];
  const answer = explain("why can't weather now load", apps, wall);
  expect(answer?.text).toBe(
    "Weather Now is limited to api.weather.example. It was stopped 4 times this week, last at radar.weather.example."
  );
  expect(answer?.attempt).toBe(attempt);
  expect(explain("nothing", apps, wall)).toBeNull();
});

test("apps with a rule come first, also when they are not installed, then the member's own", () => {
  const apps = [
    { id: "a", name: "Aardvark", icon: "", system: true },
    { id: "z", name: "Zebra", icon: "", system: false },
  ];
  const listed = listApps(apps, wall);
  expect(listed.map((app) => app.id)).toEqual(["weather", "z", "a"]);
  expect(listed[0]?.system).toBe(false);
});

test("a program added by its path stays in the list while it is allowed", () => {
  const path = "/home/sam/Apps/Paint.AppImage";
  expect(ruleOf(path, open)).toEqual({ app: path, mode: "allow" });
  expect(ruleOf("weather", open)).toBeNull();
  const rules = { apps: [{ app: path, mode: "allow" as const }] };
  expect(listApps([], { ...wall, rules, activity: [] })).toEqual([
    { id: path, name: "Paint.AppImage", icon: "", system: false },
  ]);
  const windows = "D:\\Games\\Chess\\Chess.exe";
  expect(ruleOf(windows, open)).toEqual({ app: windows, mode: "allow" });
  expect(appName([], windows)).toBe("Chess");
  expect(quote(path)).toBe(path);
  expect(quote("/opt/it's here")).toBe("'/opt/it'\\''s here'");
});

describe("a firewall whose rules are gone", () => {
  test("is not shown as on, and warns", () => {
    const gone = { ...wall, status: { on: true, enforcing: false } };
    expect(firewallState(gone)).toBe("Not Enforced");
    expect(firewallWarning(gone)).not.toBe("");
    expect(firewallWarning(wall)).toBe("");
    const lost = { ...wall, status: { on: true, enforcing: true, damaged: "lost" as const } };
    expect(firewallState(lost)).toBe("Not Enforced");
  });
});

test("only legacy files can reach the system preview and Restore button", async () => {
  const preview = { created: "today", changes: ["rule"], skipped: [] };
  const tagged = { kind: "preview_only", preview, mixed: false } as const;
  const sent: string[] = [];
  const compare = async (backup: string) => {
    sent.push(backup);
    return preview;
  };
  const picked = { handle: "opaque" };
  const read = async (handle: string) => {
    expect(handle).toBe(picked.handle);
    return tagged;
  };
  expect(await selectBackup(picked, compare, read, () => true)).toEqual(tagged);
  expect(sent).toEqual([]);
  const backup = '{"version":1}';
  expect(await selectBackup(backup, compare, read, () => true)).toEqual({
    kind: "restore",
    backup,
    preview,
  });
  expect(sent).toEqual([backup]);
});

test("blur and refocus invalidate a late read-only preview", async () => {
  let epoch = 0;
  let focused = true;
  const start = epoch;
  const pending = selectBackup(
    { handle: "opaque" },
    async () => {
      throw new Error("unexpected legacy preview");
    },
    async () => ({
      kind: "preview_only",
      preview: { created: "today", changes: ["rule"], skipped: [] },
      mixed: false,
    }),
    () => focused && epoch === start
  );
  focused = false;
  epoch++;
  focused = true;
  expect(await pending).toBeNull();
});

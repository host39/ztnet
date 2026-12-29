/** The page runs in the system's own web view, so its browser name tells the system. */
export const onWindows = navigator.userAgent.includes("Windows");
export const onMac = navigator.userAgent.includes("Macintosh");
export const onLinux = !onWindows && !onMac;

export const systemName = onWindows ? "Windows" : onMac ? "macOS" : "Linux";

/** macOS allows a firewall only to apps of a paid developer account (ADR-010). */
export const hasFirewall = !onMac;

export const trayName = onMac ? "Menu Bar" : "System Tray";

/** The key that shortcuts hold. */
export const held = onMac ? "⌘" : "Ctrl";

export function hintsHidden() {
  return localStorage.getItem("ztnet.hide-optional-hints") === "true";
}

export function hideHints(hidden: boolean) {
  localStorage.setItem("ztnet.hide-optional-hints", String(hidden));
}

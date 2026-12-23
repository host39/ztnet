/** The page runs in the system's own web view, so its browser name tells the system. */
export const onWindows = navigator.userAgent.includes("Windows");

export const systemName = onWindows ? "Windows" : "Linux";

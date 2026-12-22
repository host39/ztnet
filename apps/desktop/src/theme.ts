export const ACCENTS = ["Blue", "Green", "Terracotta", "Purple", "Slate"] as const;

export type Look = { theme: "light" | "dark" | "system"; accent: (typeof ACCENTS)[number] };

const THEMES = ["light", "dark", "system"] as const;

export function readLook(): Look {
  return {
    theme: THEMES.find((theme) => theme === localStorage.getItem("theme")) ?? "system",
    accent: ACCENTS.find((accent) => accent === localStorage.getItem("accent")) ?? "Blue",
  };
}

export function applyLook({ theme, accent }: Look) {
  const root = document.documentElement;
  root.style.colorScheme = theme === "system" ? "light dark" : theme;
  root.dataset.accent = accent;
}

export function saveLook(look: Look) {
  localStorage.setItem("theme", look.theme);
  localStorage.setItem("accent", look.accent);
  applyLook(look);
}

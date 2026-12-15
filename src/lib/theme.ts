import { getCurrentWindow } from "@tauri-apps/api/window";

export type Theme = "system" | "light" | "dark";

/** The last choice, so the window opens in the right theme before settings load. */
export function rememberedTheme(): Theme {
  try {
    const t = localStorage.getItem("theme");
    return t === "light" || t === "dark" ? t : "system";
  } catch {
    return "system";
  }
}

export function applyTheme(theme: Theme) {
  try {
    localStorage.setItem("theme", theme);
  } catch {
    /* the saved setting still applies after load */
  }
  if (theme === "system") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
  // The window frame follows too.
  if ("__TAURI_INTERNALS__" in window) void getCurrentWindow().setTheme(theme === "system" ? null : theme);
}

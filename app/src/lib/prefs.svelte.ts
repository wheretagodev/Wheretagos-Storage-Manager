import { getCurrentWindow } from "@tauri-apps/api/window";
import type { Cloud } from "./api";
import { ES } from "./es";

export type Theme = "system" | "light" | "dark";
export type Lang = "en" | "es";
export type Frame = "normal" | "borderless" | "full";

interface Prefs {
  theme: Theme;
  lang: Lang;
  /** Unused for this long counts as stale in Clean up. */
  staleMonths: number;
  /** Off: Clean up lists every app and big file, used or not. */
  unusedOnly: boolean;
  /** On: full Windows paths. Off: "Downloads › Homework". */
  paths: boolean;
  /** The cloud offered first. */
  cloud: Cloud["provider"];
  /** Bytes the last smart clean found that could go: the estimate on the first page. */
  smart: number;
  /** "borderless": no Windows title bar. "full": that, over the whole screen. */
  frame: Frame;
  /** The user set up which apps gaming mode closes; until then the app picks them. */
  gamingPicked: boolean;
  /** Saved since night became the default theme. Older saves held "system" without anyone choosing it. */
  darkFirst: boolean;
  /** Saved since the language follows Windows. Older saves held "en" without anyone choosing it. */
  langFirst: boolean;
  /** Saved since the app opens without a title bar. Older saves held "normal" without anyone choosing it. */
  frameFirst: boolean;
  /** AI sort: a folder per year inside each topic. */
  aiYears: boolean;
  /** The last "What's new" seen; null: a new user. */
  news: number | null;
  /** Size of the user's cloud plans in GB, for when it can't be found out. */
  cloudPlan: Partial<Record<Cloud["provider"], number>>;
}

function saved(): Partial<Prefs> {
  try {
    const p = JSON.parse(localStorage.getItem("prefs") ?? "{}");
    if (!p.darkFirst) delete p.theme;
    if (!p.langFirst && p.lang === "en") delete p.lang;
    if (!p.frameFirst && p.frame === "normal") delete p.frame;
    if (p.theme || p.darkFirst) p.news ??= 0;
    return p;
  } catch {
    return {};
  }
}

/** UI preferences, kept in localStorage. Read them anywhere; templates update on change. */
export const prefs = $state<Prefs>({ theme: "dark", lang: navigator.language.toLowerCase().startsWith("es") ? "es" : "en", staleMonths: 6, unusedOnly: true, paths: false, cloud: "google", cloudPlan: {}, gamingPicked: false, smart: 0, frame: "borderless", aiYears: false, news: null, ...saved(), darkFirst: true, langFirst: true, frameFirst: true });

export function savePrefs() {
  localStorage.setItem("prefs", JSON.stringify(prefs));
  applyTheme();
}

/** F11 and the header's button: the whole screen and back. */
export function toggleFull() {
  prefs.frame = prefs.frame === "full" ? "borderless" : "full";
  savePrefs();
}

export async function applyFrame() {
  const w = getCurrentWindow();
  await w.setFullscreen(prefs.frame === "full");
  await w.setDecorations(prefs.frame === "normal");
}

export function applyTheme() {
  const light = prefs.theme === "light" || (prefs.theme === "system" && matchMedia("(prefers-color-scheme: light)").matches);
  document.documentElement.dataset.theme = light ? "light" : "dark";
  document.documentElement.lang = prefs.lang;
}

/** UI text in the chosen language. `{name}` parts are filled from `vars`. */
export function t(text: string, vars?: Record<string, string | number>): string {
  let s = prefs.lang === "es" ? (ES[text] ?? text) : text;
  if (vars) for (const [k, v] of Object.entries(vars)) s = s.replaceAll(`{${k}}`, String(v));
  return s;
}

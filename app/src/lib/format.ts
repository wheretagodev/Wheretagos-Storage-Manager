import type { NodeView, Source } from "./api";
import { prefs, t } from "./prefs.svelte";

export function bytes(n: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  while (n >= 1024 && i < units.length - 1) {
    n /= 1024;
    i++;
  }
  return `${n < 10 && i > 0 ? n.toFixed(1) : Math.round(n)} ${units[i]}`;
}

export function count(n: number): string {
  return n.toLocaleString("en-US");
}

/** "3 days ago", "8 months ago" from Unix seconds. */
export function ago(secs: number | null | undefined): string {
  if (!secs) return t("unknown");
  const days = (Date.now() / 1000 - secs) / 86400;
  if (days < 1) return t("today");
  if (days < 2) return t("yesterday");
  if (days < 30) return t("{n} days ago", { n: Math.floor(days) });
  if (days < 60) return t("1 month ago");
  if (days < 365) return t("{n} months ago", { n: Math.floor(days / 30) });
  const y = Math.floor(days / 365);
  return y === 1 ? t("1 year ago") : t("{n} years ago", { n: y });
}

/** Backend reasons ("Not changed in 14 months") in the chosen language, their number kept. */
export function reason(r: string): string {
  const n = r.match(/\d+/)?.[0];
  const text = n ? t(r.replace(n, "{n}"), { n }) : t(r);
  return n === "1" ? text.replace(/1 (day|día)s/, "1 $1") : text;
}

const EXT: Record<string, string> = {};
const groups = {
  video: "mp4 mkv avi mov wmv webm flv m4v mpg mpeg ts",
  image: "jpg jpeg png gif bmp webp heic tif tiff raw psd svg ico",
  audio: "mp3 wav flac aac ogg m4a wma opus",
  archive: "zip rar 7z tar gz bz2 xz iso img vhd vhdx cab",
  document: "pdf doc docx xls xlsx ppt pptx txt md odt rtf csv epub",
  program: "exe msi dll sys bat cmd ps1 appx msix",
};
for (const [g, list] of Object.entries(groups)) for (const e of list.split(" ")) EXT[e] = g;

export type Category = "game" | "app" | "data" | "folder" | "other" | keyof typeof groups;

export function ext(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
}

export function category(n: NodeView): Category {
  if (n.kind.type === "data") return "data";
  if (n.kind.type === "owner") return n.owner && n.owner.source !== "registry" && n.owner.source !== "store" ? "game" : "app";
  if (n.kind.type === "dir") return "folder";
  return (EXT[ext(n.name)] as Category) || "other";
}

export const COLORS: Record<Category, string> = {
  game: "#60a5fa",
  app: "#2dd4bf",
  data: "#0f766e",
  folder: "var(--tile-folder)",
  video: "#f87171",
  image: "#fbbf24",
  audio: "#f472b6",
  archive: "#fb923c",
  document: "#86efac",
  program: "#a3a3a3",
  other: "var(--tile-other)",
};

export const LABEL: Record<Category, string> = {
  game: "Game",
  app: "App",
  data: "App data",
  folder: "Folder",
  video: "Video",
  image: "Image",
  audio: "Audio",
  archive: "Archive",
  document: "Document",
  program: "Program",
  other: "File",
};

export const SOURCE_LABEL: Record<Source, string> = {
  steam: "Steam",
  epic: "Epic Games",
  gog: "GOG",
  registry: "Installed app",
  store: "Store app",
};

const ICON_BASE = "http://icon.localhost";
const own = new Set(["exe", "ico", "lnk", "url"]);

/** URL of the real Windows icon for a node at `path`, or null when it has none worth showing. */
export function iconUrl(n: NodeView, path: string): string | null {
  if (n.owner) return ownerIcon(n.owner);
  if (n.kind.type === "dir") return `${ICON_BASE}/ext/folder`;
  const e = ext(n.name);
  if (own.has(e)) return `${ICON_BASE}/file/${encodeURIComponent(path)}`;
  return e ? `${ICON_BASE}/ext/${encodeURIComponent(e)}` : null;
}

export const driveIcon = (mount: string) => `${ICON_BASE}/file/${encodeURIComponent(mount)}`;
export const ownerIcon = (o: { root: string; name: string }) => `${ICON_BASE}/owner/${encodeURIComponent(o.root || o.name)}`;

const FOLDERS = ["Downloads", "Desktop", "Documents", "Pictures", "Videos", "Music"];

/** Where something is, in words: "Downloads › Homework". The full path when the user prefers those. */
export function place(path: string): string {
  if (prefs.paths) return path;
  const parts = path.replaceAll("/", "\\").split("\\").filter(Boolean);
  const drive = parts.shift() ?? "";
  if (!parts.length) return t("Drive {d}", { d: drive });
  if (parts[0].toLowerCase() === "users" && parts.length > 2) {
    const rest = parts.slice(2);
    if (rest[0].toLowerCase() === "appdata") return [t("App data"), ...rest.slice(2)].join(" › ");
    return rest.map((p, i) => (i === 0 && FOLDERS.includes(p) ? t(p) : p)).join(" › ");
  }
  if (/^program files/i.test(parts[0])) return [t("Installed programs"), ...parts.slice(1)].join(" › ");
  return [t("Drive {d}", { d: drive }), ...parts].join(" › ");
}
export const folderOf = (path: string) => path.slice(0, path.lastIndexOf("\\"));
export const nameIn = (path: string) => path.slice(path.lastIndexOf("\\") + 1);

export const join = (dir: string, name: string) => dir.replace(/[\\/]+$/, "") + "\\" + name;

/** Icon for a path that is not in the current view (suggestions, sort plans). */
export function pathIcon(path: string, isDir = false): string | null {
  if (isDir) return `${ICON_BASE}/ext/folder`;
  const e = ext(path);
  if (own.has(e)) return `${ICON_BASE}/file/${encodeURIComponent(path)}`;
  return e ? `${ICON_BASE}/ext/${encodeURIComponent(e)}` : null;
}

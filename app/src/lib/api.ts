import { invoke } from "@tauri-apps/api/core";

export type Source = "steam" | "epic" | "gog" | "registry" | "store";
export type Kind = { type: "file" } | { type: "dir" } | { type: "owner"; owner: number } | { type: "data"; owner: number };

export interface Owner {
  name: string;
  root: string;
  source: Source;
  uninstall: string | null;
  lastUsed: number | null;
  icon: string | null;
  publisher: string | null;
}

export interface Drive {
  mount: string;
  label: string;
  fs: string;
  total: number;
  free: number;
  removable: boolean;
  /** Google Drive's own letter, not a disk. */
  cloud: boolean;
}

export interface Status {
  running: boolean;
  path: string;
  files: number;
  bytes: number;
  skipped: number;
  elapsedMs: number;
  hasResult: boolean;
  /** Minutes since the result shown was read. */
  age: number;
  method: "mft" | "walk" | null;
  admin: boolean;
  fallback: string | null;
}

export interface NodeView {
  name: string;
  size: number;
  files: number;
  modified: number;
  kind: Kind;
  owner: Owner | null;
  hasChildren: boolean;
  children: NodeView[];
  hidden: number;
  /** Set when the node is shown away from its folder (grid by kind). */
  path?: string;
}

export interface KindRow {
  kind: string;
  size: number;
  count: number;
  items: { name: string; path: string; at: number[]; size: number; files: number; modified: number; kind: Kind; owner: Owner | null }[];
}

/** What a search found: how many, and the best of them. */
export interface Found {
  count: number;
  items: KindRow["items"];
}

/** Where files like a corrected one go. */
export interface Lesson {
  what: { by: "name"; start: string } | { by: "site"; site: string; ext: string };
  to: string;
}

export interface Keep {
  starred: string[];
  locked: string[];
}

export interface View {
  fullPath: string;
  crumbs: string[];
  node: NodeView;
}

export interface OwnerRow {
  owner: Owner;
  size: number;
  dataSize: number;
  files: number;
  modified: number;
  path: number[];
}

export interface Suggestion {
  path: string;
  name: string;
  category: "game" | "app" | "video" | "archive" | "image" | "installer" | "program" | "file";
  size: number;
  lastUsed: number;
  reason: string;
  owner: number | null;
  canUninstall: boolean;
  isDir: boolean;
}

export interface Preset {
  id: string;
  label: string;
  folder: string;
  /** The user picked this folder. */
  chosen: boolean;
}

export interface Move {
  from: string;
  to: string;
  size: number;
  suggested: boolean;
  /** Preset id, "names" or "ai". */
  kind: string;
}

export interface Growth {
  /** Earlier looks to compare with (Unix seconds), newest first. */
  looks: number[];
  since: number | null;
  items: { path: string; app: string | null; size: number; by: number; isDir: boolean }[];
}

export interface AiReady {
  files: number;
  tools: [id: string, name: string][];
  question: string;
}

export interface Run {
  id: string;
  label: string;
  at: number;
  moves: Move[];
  failed: [string, string][];
  undone: boolean;
}

export interface Junk {
  id: string;
  label: string;
  note: string;
  paths: string[];
  size: number;
  files: number;
  admin: boolean;
}
export interface JunkView {
  spots: Junk[];
  bin: [number, number];
  admin: boolean;
}
export interface Cleaned {
  freed: number;
  removed: number;
  skipped: number;
}
export interface DupeGroup {
  size: number;
  files: { path: string; modified: number }[];
}
export interface DupeStatus {
  running: boolean;
  read: number;
  total: number;
  groups: DupeGroup[] | null;
}
export interface Leftover {
  path: string;
  name: string;
  size: number;
  modified: number;
  confidence: "high" | "medium" | "low";
  reason: string;
}
export interface Movable {
  owner: number;
  name: string;
  root: string;
  source: Source;
  size: number;
  lastUsed: number;
  launcher: boolean;
  /** Why moving it could break it. */
  blocked: string | null;
  suggested: boolean;
}
export interface Migration {
  id: string;
  name: string;
  from: string;
  to: string;
  old: string;
  size: number;
  at: number;
  state: "linked" | "done" | "rolledBack";
}
export interface MoveStatus {
  running: boolean;
  name: string;
  copied: number;
  total: number;
  done: { Ok: Migration } | { Err: string } | null;
}
export interface RamApp {
  key: string;
  name: string;
  exe: string;
  root: string;
  bytes: number;
  count: number;
  locked: boolean;
  suggested: boolean;
}
export interface Ram {
  total: number;
  available: number;
  apps: RamApp[];
  /** `closed` is set while gaming mode is on. */
  gaming: { list: string[]; closed: { key: string; name: string }[] | null };
}
export interface Toggled {
  on: boolean;
  done: string[];
  stayed: string[];
  freed: number;
}
export interface Startup {
  id: string;
  name: string;
  exe: string;
  on: boolean;
  admin: boolean;
}
export interface Cloud {
  provider: "onedrive" | "google";
  root: string;
  /** The plan in bytes, when the cloud's app noted it on this PC. */
  quota: { total: number; used: number | null } | null;
}
export interface Upload {
  id: string;
  name: string;
  provider: Cloud["provider"];
  from: string;
  to: string;
  size: number;
  at: number;
  state: "copying" | "uploading" | "done" | "failed";
  copied: boolean;
  error: string | null;
}
export interface CloudItem {
  name: string;
  path: string;
  size: number;
  modified: number;
  isDir: boolean;
  cloudOnly: boolean;
}
export interface Settings {
  alertShare: number;
  alertGb: number;
  alerts: boolean;
  tray: boolean;
  autostart: boolean;
  autosort: boolean;
  updates: boolean;
  flat: boolean;
}

export const api = {
  drives: () => invoke<Drive[]>("list_drives"),
  /** `fresh`: read the disk again even when this drive was read before. */
  startScan: (path: string, fresh = false) => invoke<void>("start_scan", { path, fresh }),
  gameKeys: () => invoke<string[]>("game_keys"),
  cancelScan: () => invoke<void>("cancel_scan"),
  status: () => invoke<Status>("scan_status"),
  view: (path: number[]) => invoke<View>("view", { path }),
  owners: () => invoke<OwnerRow[]>("owner_list"),
  relaunchAsAdmin: () => invoke<void>("relaunch_as_admin"),
  suggestions: (staleDays: number) => invoke<Suggestion[]>("suggestions", { staleDays }),
  recycle: (paths: string[]) => invoke<void>("recycle", { paths }),
  uninstall: (owner: number) => invoke<void>("uninstall", { owner }),
  presets: () => invoke<Preset[]>("sort_presets"),
  plan: (preset: string, flat = false, cloud: string | null = null) => invoke<Move[]>("sort_plan", { preset, flat, cloud }),
  /** The one folder everything is sorted into, and whether the user chose it. */
  sortRoot: () => invoke<{ folder: string; chosen: boolean }>("sort_root"),
  sortRootSet: (folder: string) => invoke<void>("sort_root_set", { folder }),
  /** The version that is downloaded and waits to be installed. */
  updateReady: () => invoke<string | null>("update_ready"),
  updateNow: () => invoke<void>("update_now"),
  sortDest: (kind: string, folder: string | null) => invoke<void>("sort_dest", { kind, folder }),
  grown: (since: number | null) => invoke<Growth>("grown", { since }),
  aiReady: (language: string, deep: boolean) => invoke<AiReady>("ai_ready", { language, deep }),
  aiFile: (question: string) => invoke<string>("ai_file", { question }),
  /** Fails with "signin" when the AI's login is missing or ran out. */
  aiRun: (tool: string, question: string, years: boolean) => invoke<Move[]>("ai_run", { tool, question, years }),
  /** Opens the AI's login in the browser and waits for it. */
  aiLogin: (tool: string) => invoke<void>("ai_login", { tool }),
  /** `answer` null: the last one again. */
  aiAnswer: (answer: string | null, years: boolean) => invoke<Move[]>("ai_answer", { answer, years }),
  find: (query: string) => invoke<Found>("find_files", { query }),
  lessons: () => invoke<Lesson[]>("lessons"),
  lessonForget: (lesson: Lesson) => invoke<void>("lesson_forget", { lesson }),
  lessonTeach: (path: string, folder: string) => invoke<void>("lesson_teach", { path, folder }),
  byKind: () => invoke<KindRow[]>("by_kind"),
  keep: () => invoke<Keep>("keep_get"),
  setKeep: (keep: Keep) => invoke<void>("keep_set", { keep }),
  pickFolder: () => invoke<string | null>("pick_folder"),
  cloudDelete: (paths: string[]) => invoke<void>("cloud_delete", { paths }),
  cloudUsed: (root: string) => invoke<[number, number]>("cloud_used", { root }),
  migrateTry: (id: string) => invoke<void>("migrate_try", { id }),
  sortRun: (picked: number[], label: string) => invoke<Run>("sort_run", { picked, label }),
  history: () => invoke<Run[]>("sort_history"),
  undo: (id: string) => invoke<Run>("sort_undo", { id }),
  junk: () => invoke<JunkView>("junk_find"),
  junkClean: (ids: string[]) => invoke<Cleaned>("junk_clean", { ids }),
  openBin: () => invoke<void>("open_recycle_bin"),
  gameApps: () => invoke<Owner[]>("game_apps"),
  ram: () => invoke<Ram>("ram_list"),
  ramClose: (key: string) => invoke<boolean>("ram_close", { key }),
  gamingSet: (list: string[]) => invoke<void>("gaming_set", { list }),
  gamingToggle: () => invoke<Toggled>("gaming_toggle"),
  startups: () => invoke<Startup[]>("startup_list"),
  startupSet: (id: string, on: boolean) => invoke<void>("startup_set", { id, on }),
  cloud: () => invoke<{ clouds: Cloud[]; uploads: Upload[] }>("cloud_status"),
  cloudUpload: (path: string, root: string) => invoke<void>("cloud_upload", { path, root }),
  cloudList: (path: string) => invoke<CloudItem[]>("cloud_list", { path }),
  cloudKeep: (path: string, local: boolean) => invoke<void>("cloud_keep", { path, local }),
  cloudClear: () => invoke<void>("cloud_clear"),
  emptyBin: () => invoke<void>("empty_recycle_bin"),
  dupesStart: (minMb: number) => invoke<void>("dupes_start", { minMb }),
  dupesStatus: () => invoke<DupeStatus>("dupes_status"),
  dupesCancel: () => invoke<void>("dupes_cancel"),
  leftovers: () => invoke<Leftover[]>("leftovers"),
  movable: (target: number) => invoke<Movable[]>("movable", { target }),
  migrateStart: (owner: number, dest: string) => invoke<void>("migrate_start", { owner, dest }),
  migrateStatus: () => invoke<MoveStatus>("migrate_status"),
  migrateCancel: () => invoke<void>("migrate_cancel"),
  migrations: () => invoke<Migration[]>("migrate_history"),
  migrateFinish: (id: string) => invoke<Migration>("migrate_finish", { id }),
  migrateRollback: (id: string) => invoke<Migration>("migrate_rollback", { id }),
  settings: () => invoke<Settings>("get_settings"),
  setSettings: (settings: Settings) => invoke<void>("set_settings", { settings }),
};

<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
  import { api, type Cloud, type Drive, type KindRow, type NodeView, type OwnerRow, type Status, type View } from "$lib/api";
  import { ago, bytes, category, COLORS, count, driveIcon, iconUrl, join, LABEL, ownerIcon, place, SOURCE_LABEL } from "$lib/format";
  import ContextMenu, { type MenuItem } from "$lib/ContextMenu.svelte";
  import Icon from "$lib/Icon.svelte";
  import Treemap from "$lib/Treemap.svelte";
  import CleanView, { type CleanTab } from "$lib/CleanView.svelte";
  import RamView from "$lib/RamView.svelte";
  import CloudView from "$lib/CloudView.svelte";
  import ScanGame from "$lib/ScanGame.svelte";
  import Freed from "$lib/Freed.svelte";
  import DeepClean from "$lib/DeepClean.svelte";
  import GrewView from "$lib/GrewView.svelte";
  import Home from "$lib/Home.svelte";
  import News from "$lib/News.svelte";
  import Preview, { preview } from "$lib/Preview.svelte";
  import SearchView from "$lib/SearchView.svelte";
  import Pig from "$lib/Pig.svelte";
  import { byDefault, CLOUD_LABEL, sendToCloud } from "$lib/cloud";
  import { isLocked, isStarred, loadKeep, toggle } from "$lib/keep.svelte";
  import Sort from "$lib/Sort.svelte";
  import MoveView from "$lib/MoveView.svelte";
  import SettingsDialog from "$lib/SettingsDialog.svelte";
  import { prefs, t, toggleFull } from "$lib/prefs.svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { listen } from "@tauri-apps/api/event";

  const win = getCurrentWindow();
  /** Without Windows' title bar the header moves the window. */
  const frameless = $derived(prefs.frame === "borderless" ? "" : undefined);
  let drives = $state<Drive[]>([]);
  let status = $state<Status | null>(null);
  let view = $state<View | null>(null);
  let path = $state<number[]>([]);
  let owners = $state<OwnerRow[]>([]);
  let tab = $state<"items" | "apps">("items");
  let mode = $state<"home" | "explore" | "clean" | "deep" | "grew" | "sort" | "move" | "ram" | "cloud" | "search">("home");
  /** Explore by folder, or by kind (games, apps, photos...). */
  let by = $state<"folder" | "kind">("folder");
  let kinds = $state<KindRow[] | null>(null);
  let kind = $state<string | null>(null);
  /** What Sort opens with when a shortcut on the first page asked for it. */
  let sortStart = $state("");
  let cleanTab = $state<CleanTab>("best");
  let cloudDir = $state("");
  let clouds = $state<Cloud[]>([]);
  /** Playing the scan game; a round may outlast the scan. */
  let playing = $state(false);
  let query = $state("");
  let searchBox: HTMLInputElement;
  /** Clean up's Unused list opens with apps and games only. */
  let onlyApps = $state(false);
  let notice = $state("");
  let settingsOpen = $state(false);
  /** A newer version, downloaded. */
  let update = $state("");
  /** Bumped per finished scan, so the Clean up and Sort views reload. */
  let scans = $state(0);
  let folder = $state("");
  let error = $state("");
  let menu = $state<{ x: number; y: number; items: MenuItem[] } | null>(null);
  let timer: ReturnType<typeof setInterval> | undefined;

  onMount(() => {
    api.drives().then((d) => (drives = d));
    api.status().then((s) => (status = s));
    api.cloud().then((c) => (clouds = c.clouds));
    loadKeep().catch((e) => (error = String(e)));
    const news = () => api.updateReady().then((v) => (update = v ?? ""), () => {});
    news();
    const off = listen("update", news).catch(() => () => {});
    return () => {
      clearInterval(timer);
      off.then((f) => f());
    };
  });

  // ---- Back and forward: mouse side buttons, Alt + arrows ----
  interface Place {
    mode: typeof mode;
    cleanTab: CleanTab;
    cloudDir: string;
    tab: typeof tab;
    path: number[];
    by: typeof by;
    kind: string | null;
  }
  let past: Place[] = [];
  let future: Place[] = [];
  let current: Place | null = null;
  const same = (a: Place, b: Place) => JSON.stringify(a) === JSON.stringify(b);

  // Every change of place is remembered here, wherever it was made.
  $effect(() => {
    const p: Place = { mode, cleanTab, cloudDir, tab, path: [...path], by, kind };
    untrack(() => {
      if (current && same(current, p)) return;
      // The Cloud section opening its first folder is not a step.
      if (current && !(current.mode === "cloud" && !current.cloudDir)) {
        past.push(current);
        future = [];
      }
      current = p;
    });
  });

  function travel(from: Place[], to: Place[]) {
    const p = from.pop();
    if (!p || !current) return;
    to.push(current);
    const moved = JSON.stringify(p.path) !== JSON.stringify(current.path);
    current = p;
    ({ mode, cleanTab, cloudDir, tab, path, by, kind } = p);
    if (moved) load();
  }

  function onmouse(e: MouseEvent) {
    if (e.button !== 3 && e.button !== 4) return;
    e.preventDefault();
    if (e.type !== "mouseup") return;
    e.button === 3 ? travel(past, future) : travel(future, past);
  }
  function onkey(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
      e.preventDefault();
      searchBox.focus();
      searchBox.select();
      return;
    }
    if (playing || !e.altKey || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
    e.preventDefault();
    e.key === "ArrowLeft" ? travel(past, future) : travel(future, past);
  }

  /** A drive read before opens at once, unless `fresh`. */
  async function scan(target: string, fresh = false) {
    error = "";
    notice = "";
    try {
      await api.startScan(target, fresh);
    } catch (e) {
      error = String(e);
      return;
    }
    view = null;
    owners = [];
    kinds = null;
    clearInterval(timer);
    timer = setInterval(poll, 200);
    poll();
  }

  async function poll() {
    status = await api.status();
    if (status.running) return;
    clearInterval(timer);
    api.drives().then((d) => (drives = d));
    if (status.hasResult) {
      scans++;
      // Places inside the old scan no longer exist.
      past = past.filter((p) => !p.path.length);
      future = [];
      path = [];
      tab = "items";
      kind = null;
      if (by === "kind") loadKinds();
      owners = await api.owners();
      await load();
    }
  }

  async function load() {
    try {
      view = await api.view(path);
    } catch (e) {
      error = String(e);
    }
  }

  function open(indexes: number[]) {
    if (!indexes.length) return;
    path = [...path, ...indexes];
    load();
  }

  function goTo(depth: number) {
    path = path.slice(0, depth);
    load();
  }

  // ---- By kind ----
  const KIND_LABEL: Record<string, string> = {
    games: "Games",
    apps: "Apps",
    videos: "Videos",
    photos: "Photos and pictures",
    music: "Music and sound",
    documents: "Documents",
    archives: "Archives and installers",
    projects: "Projects and portable programs",
    other: "Other files",
    system: "Windows and app data",
  };
  const KIND_ICON: Record<string, string> = Object.fromEntries(
    Object.entries({ games: "folder", apps: "msi", videos: "mp4", photos: "jpg", music: "mp3", documents: "docx", archives: "zip", projects: "folder", other: "txt", system: "dll" }).map(([k, e]) => [k, `http://icon.localhost/ext/${e}`]),
  );
  const loadKinds = () => api.byKind().then((k) => (kinds = k), (e) => (error = String(e)));
  function setBy(next: typeof by) {
    by = next;
    tab = "items";
    if (by === "kind" && !kinds) loadKinds();
  }
  const kindNode = $derived.by((): NodeView | null => {
    if (!kinds) return null;
    const group = (k: KindRow, max: number): NodeView => ({
      name: t(KIND_LABEL[k.kind]),
      path: k.kind,
      size: k.size,
      files: k.count,
      modified: 0,
      kind: { type: "dir" },
      owner: null,
      hasChildren: true,
      hidden: Math.max(0, k.count - max),
      children: k.items.slice(0, max).map((i) => ({ ...i, hasChildren: true, children: [], hidden: 0 })),
    });
    const one = kinds.find((k) => k.kind === kind);
    if (one) return group(one, 200);
    const size = kinds.reduce((n, k) => n + k.size, 0);
    return { name: "", path: "", size, files: 0, modified: 0, kind: { type: "dir" }, owner: null, hasChildren: true, hidden: 0, children: kinds.map((k) => group(k, 40)) };
  });
  /** A kind opens in place; one thing inside it opens where it really is. */
  function openKind(ix: number[]) {
    if (kind === null) {
      kind = kinds?.[ix[0]]?.kind ?? null;
      return;
    }
    const item = kinds?.find((k) => k.kind === kind)?.items[ix[0]];
    if (!item) return;
    openAt(item.kind.type === "file" ? item.at.slice(0, -1) : item.at);
  }
  function openAt(at: number[]) {
    mode = "explore";
    by = "folder";
    path = at;
    load();
  }
  function kindMenu(e: MouseEvent, n: NodeView, p: string) {
    if (!KIND_LABEL[p]) nodeMenu(e, n, p);
  }

  /** The shortcuts on the first page. */
  function go(to: "deep" | "grew" | "suggest" | "dupes" | "names" | "ai" | "ram") {
    sortStart = to === "names" || to === "ai" ? to : "";
    // These need a whole drive: the fullest one, unless one was already read.
    if ((to === "deep" || to === "grew") && !scanning && !(view && (status?.path.length ?? 9) <= 3)) {
      const fullest = [...disks].filter((d) => !d.removable).sort((a, b) => a.free / a.total - b.free / b.total)[0];
      if (fullest) scan(fullest.mount);
    }
    onlyApps = to === "suggest";
    if (to === "suggest" || to === "dupes") {
      cleanTab = to;
      mode = "clean";
    } else mode = to === "names" || to === "ai" ? "sort" : to;
  }

  async function pickFolder() {
    const f = await api.pickFolder().catch((e) => ((error = String(e)), null));
    if (f) {
      mode = "explore";
      scan(f);
    }
  }

  function goOwner(row: OwnerRow) {
    path = row.path;
    tab = "items";
    load();
  }

  async function relaunch() {
    try {
      await api.relaunchAsAdmin();
    } catch (e) {
      error = String(e);
    }
  }

  function showMenu(e: MouseEvent, target: string, isFolder: boolean, extra: MenuItem[] = []) {
    const items: MenuItem[] = [{ label: t("Show in Explorer"), run: () => revealItemInDir(target) }];
    if (!isFolder) items.unshift({ label: t("Preview (Space)"), run: () => preview(target) });
    items.push(...extra);
    // Files are never opened from here: one stray click on an .exe would run it.
    if (isFolder) items.push({ label: t("Open folder"), run: () => openPath(target) });
    if (isFolder) items.push({ label: t("Look inside only this folder"), run: () => ((mode = "explore"), scan(target)) });
    if (target.length > 3) {
      items.push({ label: t(isStarred(target) ? "Stop keeping it" : "Keep: never suggest it"), run: () => void toggle("starred", target) });
      items.push({ label: t(isLocked(target) ? "Unlock" : "Lock: never move or delete it"), run: () => void toggle("locked", target) });
    }
    for (const c of byDefault(clouds))
      items.push({
        label: t("Move to {cloud}", { cloud: CLOUD_LABEL[c.provider] }),
        run: async () => (notice = (await sendToCloud([target], c)) ?? ""),
      });
    items.push({ label: t("Copy path"), run: () => navigator.clipboard.writeText(target) });
    menu = { x: e.clientX, y: e.clientY, items };
  }

  const nodeMenu = (e: MouseEvent, n: NodeView, p: string) => showMenu(e, p, n.kind.type !== "file");
  // Data folders keep their own name (with the app's icon); installs show the app's name.
  const nameOf = (n: NodeView) => (n.kind.type === "owner" && n.owner ? n.owner.name : n.name);
  const scanning = $derived(!!status?.running);

  const MODES = [
    ["home", "Home", "M4 11.500 12 4l8 7.500M6 10v10h12V10M10 20v-6h4v6"],
    ["explore", "What takes space", "M4 4h9v9H4ZM15 4h5v5h-5ZM15 11h5v9h-5ZM4 15h9v5H4Z"],
    ["clean", "Clean up", "M5 7h14M9 7V4.500h6V7M7 7l1 13h8l1-13M10.500 11v5M13.500 11v5"],
    ["sort", "Sort files", "M3 6h6l2 2.500h10V19H3ZM8 13.500h8"],
    ["move", "Move apps", "M3 8h12M11 4l4 4-4 4M21 16H9M13 12l-4 4 4 4"],
    ["ram", "Free up RAM", "M4 8h16v8H4ZM8 8v4M12 8v4M16 8v4M6 16v2.500M10 16v2.500M14 16v2.500M18 16v2.500"],
    ["cloud", "Cloud", "M7 18a4 4 0 0 1-.5-8A6 6 0 0 1 18 11a3.500 3.500 0 0 1 0 7Z"],
  ] as const;
  /** These work without a scan. */
  const free = $derived(mode === "ram" || mode === "cloud" || mode === "sort" || (mode === "clean" && cleanTab === "junk"));
  const disks = $derived(drives.filter((d) => !d.cloud));
</script>

<svelte:window onmousedown={onmouse} onmouseup={onmouse} onkeydown={onkey} />

<div class="app">
  <header data-tauri-drag-region={frameless}>
    <div class="brand" data-tauri-drag-region={frameless}>
      <img class="logo" src="/logo.svg" alt="" width="30" height="30" draggable="false" data-tauri-drag-region={frameless} />
      <span data-tauri-drag-region={frameless}>Wheretago's <strong>Storage Manager</strong></span>
    </div>
    <label class="search">
      <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><path d="M10.500 4a6.500 6.500 0 1 0 0 13 6.500 6.500 0 0 0 0-13ZM15.500 15.500 21 21" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" /></svg>
      <input bind:this={searchBox} bind:value={query} type="search" placeholder={t("Search your files")} aria-label={t("Search your files")} title="Ctrl+F" oninput={() => query.trim() && (mode = "search")} onfocus={() => query.trim() && (mode = "search")} />
    </label>
    <div class="mode">
      {#if update}<button class="primary" title={t("Version {v}. The app closes and opens again.", { v: update })} onclick={() => api.updateNow().catch((e) => (error = t(String(e))))}>{t("Update now")}</button>{/if}
      {#if status?.admin}
        <span class="chip on">{t("Fast scan on")}</span>
      {:else if status}
        <button onclick={relaunch} title={t("Restarts the app as administrator. It then reads a whole drive in seconds, including folders you can't open now.")}>
          {t("Turn on fast scan")}
        </button>
      {/if}
      <button class="icon-btn" onclick={() => (settingsOpen = true)} aria-label={t("Settings")} title={t("Settings")}>
        <svg viewBox="0 0 24 24" width="17" height="17" aria-hidden="true"><circle cx="12" cy="12" r="3" fill="none" stroke="currentColor" stroke-width="1.8"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1Z" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"/></svg>
      </button>
      {#if prefs.frame !== "normal"}
        <div class="win">
          <button aria-label={t("Minimise")} title={t("Minimise")} onclick={() => win.minimize()}><svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"><path d="M1 6h10" /></svg></button>
          <button aria-label={t("Full screen (F11)")} title={t("Full screen (F11)")} aria-pressed={prefs.frame === "full"} onclick={toggleFull}><svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"><path d={prefs.frame === "full" ? "M4.500 1v3.500H1M7.500 1v3.500H11M4.500 11V7.500H1M7.500 11V7.500H11" : "M1 4V1h3M8 1h3v3M1 8v3h3M8 11h3V8"} /></svg></button>
          <button class="shut" aria-label={t("Close")} title={t("Close")} onclick={() => win.close()}><svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"><path d="M1.500 1.500l9 9M10.500 1.500l-9 9" /></svg></button>
        </div>
      {/if}
    </div>
  </header>

  <aside>
    <nav class="modes" aria-label={t("Views")}>
      {#each MODES as [id, label, icon]}
        <button aria-current={mode === id || (mode === "deep" && id === "clean") || (mode === "grew" && id === "explore") ? "page" : undefined} onclick={() => ((sortStart = ""), (onlyApps = false), (playing &&= scanning), (mode = id))}>
          <svg viewBox="0 0 24 24" width="19" height="19" aria-hidden="true"><path d={icon} fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>
          {t(label)}
        </button>
      {/each}
    </nav>
    {#if mode === "explore" || mode === "grew" || mode === "clean" || mode === "move"}
    <h2>{t("Drives")}</h2>
    {#each disks as d (d.mount)}
      {@const used = d.total - d.free}
      {@const full = d.free / d.total < 0.1}
      <button
        class="drive"
        disabled={scanning}
        onclick={() => ((mode = free || mode === "home" || mode === "search" ? "explore" : mode), scan(d.mount))}
        oncontextmenu={(e) => {
          e.preventDefault();
          showMenu(e, d.mount, true);
        }}
      >
        <span class="row">
          <Icon src={driveIcon(d.mount)} size={20} />
          <span class="dname">{d.label || t("Local disk")} <span class="muted">{d.mount.replace(/\\$/, "")}</span></span>
          <svg class="go" viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><path d="M9 5l7 7-7 7" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" /></svg>
        </span>
        <span class="bar" class:full role="meter" aria-valuenow={used} aria-valuemin={0} aria-valuemax={d.total} aria-label="{d.mount} used">
          <span style="width:{(used / d.total) * 100}%"></span>
        </span>
        <span class="row small">
          <span class="num" class:warn={full}>{bytes(d.free)} {t("free")}</span>
          <span class="num muted">{bytes(d.total)}</span>
        </span>
      </button>
    {/each}

    <button class="one" disabled={scanning} onclick={pickFolder}>{t("Look inside one folder…")}</button>
    {#if prefs.paths}
    <form
      class="folder"
      onsubmit={(e) => {
        e.preventDefault();
        if (folder.trim()) scan(folder.trim());
      }}
    >
      <input bind:value={folder} placeholder="D:\Downloads" aria-label={t("Folder to scan")} />
      <button disabled={scanning}>{t("Scan")}</button>
    </form>
    {/if}
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}

    {#if mode === "explore" && view}
    <div class="legend" aria-label={t("Colours")}>
      {#each ["game", "app", "data", "video", "image", "audio", "archive", "document", "program"] as const as c}
        <span><i style="background:{COLORS[c]}"></i>{t(LABEL[c])}</span>
      {/each}
    </div>
    {/if}
  </aside>

  <main>
    {#if notice}<p class="msg" role="status">{notice}</p>{/if}
    {#if mode === "ram"}
      <RamView />
    {:else if mode === "home"}
      <Home {drives} {go} scan={(m) => ((mode = "explore"), scan(m))} />
    {:else if mode === "cloud"}
      <CloudView bind:dir={cloudDir} onmenu={showMenu} />
    {:else if (scanning || playing) && status}
      <div class="toolbar">
        <span class="stats num">
          {#if scanning}{t("Looking through {path}", { path: place(status.path) })} · {count(status.files)} {t("files")} · {bytes(status.bytes)}{:else}{t("The scan is done. Finish your round or see the results.")}{/if}
        </span>
        {#if scanning}
          <div class="meter grow"><span class="sweep"></span></div>
          <button onclick={() => api.cancelScan()}>{t("Stop looking")}</button>
        {:else}
          <button class="primary" onclick={() => (playing = false)}>{t("See results")}</button>
        {/if}
      </div>
      <ScanGame bind:playing />
    {:else if mode === "search" && view}
      <SearchView {query} scanned={status?.path ?? ""} onopen={openAt} onmenu={showMenu} />
    {:else if (view || free) && mode !== "explore"}
      {#key scans}
        {#if mode === "clean"}
          <CleanView onmenu={showMenu} apps={onlyApps} bind:tab={cleanTab} ondeep={() => go("deep")} />
        {:else if mode === "deep"}
          <DeepClean onclose={() => (mode = "home")} onmenu={showMenu} />
        {:else if mode === "grew"}
          <GrewView onmenu={showMenu} />
        {:else if mode === "sort"}
          <Sort onmenu={showMenu} start={sortStart} />
        {:else}
          <MoveView {drives} scanned={status?.path ?? ""} />
        {/if}
      {/key}
    {:else if view}
      <div class="toolbar">
        <div class="seg" role="radiogroup" aria-label={t("Show")}>
          <button role="radio" aria-checked={by === "folder"} onclick={() => setBy("folder")}>{t("By folder")}</button>
          <button role="radio" aria-checked={by === "kind"} onclick={() => setBy("kind")}>{t("By kind")}</button>
        </div>
        <nav class="crumbs" aria-label={t("Location")}>
          {#if by === "kind"}
            <button class="crumb" disabled={kind === null} onclick={() => (kind = null)}>{t("Everything")}</button>
            {#if kind}<span class="sep" aria-hidden="true">/</span><button class="crumb" disabled>{t(KIND_LABEL[kind])}</button>{/if}
          {:else}
          {#each view.crumbs as c, i}
            {#if i > 0}<span class="sep" aria-hidden="true">/</span>{/if}
            <button class="crumb" disabled={i === view.crumbs.length - 1} onclick={() => goTo(i)}>{c.replace(/\\$/, "")}</button>
          {/each}
          {/if}
        </nav>
        <span class="stats num">{bytes((by === "kind" && kindNode ? kindNode : view.node).size)}{#if by === "folder"} <span class="muted">· {t("{n} files", { n: count(view.node.files) })}</span>{/if}</span>
        {#if status?.method && prefs.paths}
          <span class="chip" title={t(status.method === "mft" ? "Read from the drive's file table" : "Read folder by folder")}>
            {t(status.method === "mft" ? "Fast scan" : "Standard scan")} · {((status.elapsedMs ?? 0) / 1000).toFixed(1)} s
          </span>
        {/if}
        <button disabled={scanning} title={status?.age ? t("Read {n} minutes ago", { n: count(status.age) }) : t("Read just now")} onclick={() => scan(status!.path, true)}>{t("Look again")}</button>
        <button onclick={() => (mode = "grew")}>{t("What grew")}</button>
        {#if by === "folder"}<button onclick={() => revealItemInDir(view!.fullPath)}>{t("Show in Explorer")}</button>{/if}
      </div>
      {#if status?.admin && status.fallback}
        <p class="note">{t("The fast scan could not read this drive ({why}), so the standard scan ran.", { why: status.fallback })}</p>
      {/if}
      {#if status && status.skipped > 0 && status.method === "walk"}
        <p class="note">
          {t("{n} folders could not be read, so their size is missing. The fast scan (admin) reads them too.", { n: count(status.skipped) })}
        </p>
      {/if}
      <div class="body">
        <div class="mapwrap">
          {#if by === "folder"}
            <Treemap node={view.node} base={view.fullPath} onopen={open} onmenu={nodeMenu} />
          {:else if kindNode}
            <Treemap node={kindNode} base={kind ?? ""} onopen={openKind} onmenu={kindMenu} />
          {:else}
            <p class="empty">{t("Looking…")}</p>
          {/if}
        </div>
        <section class="panel">
          <div class="tabs" role="tablist">
            <button role="tab" aria-selected={tab === "items"} onclick={() => (tab = "items")}>{t(by === "kind" ? (kind ? KIND_LABEL[kind] : "Kinds") : "In this folder")}</button>
            <button role="tab" aria-selected={tab === "apps"} onclick={() => (tab = "apps")}>
              {t("Apps & games")} <span class="num muted">{owners.length}</span>
            </button>
          </div>
          <ul class="list">
            {#if tab === "items" && by === "kind"}
              {#each kindNode?.children ?? [] as c, i (c.path)}
                {@const cat = category(c)}
                <li>
                  <button
                    class="item"
                    data-file={c.kind.type === "file" ? c.path : undefined}
                    onclick={() => openKind([i])}
                    oncontextmenu={(e) => {
                      e.preventDefault();
                      kindMenu(e, c, c.path!);
                    }}
                  >
                    <Icon src={kind ? iconUrl(c, c.path!) : KIND_ICON[c.path!]} size={20} color={COLORS[cat]} />
                    <span class="name">
                      {nameOf(c)}
                      <small title={c.path}>{kind ? place(c.path!) : t("{n} items", { n: count(c.files) })}</small>
                    </span>
                    <span class="sz num">{bytes(c.size)}</span>
                    <span class="share" style="width:{(c.size / Math.max(1, kindNode!.size)) * 100}%;background:{kind ? COLORS[cat] : "var(--accent)"}"></span>
                  </button>
                </li>
              {/each}
              {#if kind && kindNode?.hidden}<li class="more muted">{t("{n} smaller items not listed", { n: count(kindNode.hidden) })}</li>{/if}
            {:else if tab === "items"}
              {#each view.node.children as c, i}
                {@const cat = category(c)}
                {@const p = join(view.fullPath, c.name)}
                <li>
                  <button
                    class="item"
                    data-file={c.kind.type === "file" ? p : undefined}
                    onclick={() => (c.hasChildren ? open([i]) : revealItemInDir(p))}
                    oncontextmenu={(e) => {
                      e.preventDefault();
                      nodeMenu(e, c, p);
                    }}
                  >
                    <Icon src={iconUrl(c, p)} size={20} color={COLORS[cat]} />
                    <span class="name">
                      {nameOf(c)}
                      <small>{t(c.owner && c.kind.type === "owner" ? SOURCE_LABEL[c.owner.source] : LABEL[cat])} · {t("changed {when}", { when: ago(c.modified) })}</small>
                    </span>
                    <span class="sz num">{bytes(c.size)}</span>
                    <span class="share" style="width:{(c.size / Math.max(1, view.node.size)) * 100}%;background:{COLORS[cat]}"></span>
                  </button>
                </li>
              {/each}
              {#if view.node.hidden > 0}<li class="more muted">{t("{n} smaller items not listed", { n: count(view.node.hidden) })}</li>{/if}
            {:else}
              {#each owners as o}
                {#if o.owner}
                  <li>
                    <button
                      class="item"
                      onclick={() => goOwner(o)}
                      oncontextmenu={(e) => {
                        e.preventDefault();
                        if (o.owner!.root) showMenu(e, o.owner!.root, true);
                      }}
                    >
                      <Icon src={ownerIcon(o.owner)} size={20} />
                      <span class="name">
                        {o.owner.name}
                        <small>
                          {t(SOURCE_LABEL[o.owner.source])} ·
                          {o.owner.lastUsed ? t("played {when}", { when: ago(o.owner.lastUsed) }) : t("changed {when}", { when: ago(o.modified) })}
                          {#if o.dataSize > 0}· <span class="num">{bytes(o.dataSize)}</span> {t("data")}{/if}
                        </small>
                      </span>
                      <span class="sz num">{bytes(o.size + o.dataSize)}</span>
                    </button>
                  </li>
                {/if}
              {:else}
                <li class="more muted">{t("No installed apps or games found in this scan.")}</li>
              {/each}
            {/if}
          </ul>
        </section>
      </div>
    {:else}
      <div class="center">
        <div class="sniffer"><Pig size={132} play="idea" /></div>
        <p class="hero">{t(mode === "explore" ? "See what takes up space." : "First, a look at your drive.")}</p>
        <p class="muted">{t("It only looks. Nothing is changed.")}</p>
        <div class="starts">
          {#each disks as d (d.mount)}
            <button class="primary big" disabled={scanning} onclick={() => scan(d.mount)}>{t("Look at {drive}", { drive: d.label ? `${d.label} (${d.mount.slice(0, 2)})` : d.mount.slice(0, 2) })}</button>
          {/each}
        </div>
      </div>
    {/if}
  </main>
</div>

{#if menu}<ContextMenu {...menu} onclose={() => (menu = null)} />{/if}
<Preview />
<News />
<Freed />
{#if settingsOpen}<SettingsDialog onclose={() => (settingsOpen = false)} />{/if}

<style>
  .app {
    display: grid;
    grid-template: "h h" auto "a m" 1fr / 236px 1fr;
    height: 100vh;
  }
  header {
    grid-area: h;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 10px 16px;
    border-bottom: 1px solid var(--line);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 15px;
    letter-spacing: -0.01em;
    white-space: nowrap;
  }
  .brand strong {
    font-weight: 600;
  }
  .logo {
    width: 30px;
    height: 30px;
    flex: none;
  }
  .win {
    display: flex;
    margin: -10px -16px -10px 4px;
  }
  .win button {
    display: grid;
    place-items: center;
    width: 46px;
    border: 0;
    border-radius: 0;
    background: none;
    color: var(--muted);
  }
  .win button:hover {
    color: var(--ink);
    background: var(--surface-3);
  }
  .win .shut:hover {
    color: #fff;
    background: #c42b1c;
  }
  .win path {
    fill: none;
    stroke: currentColor;
    stroke-width: 1.2;
  }
  .starts {
    display: flex;
    justify-content: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 18px;
  }
  .starts button {
    margin-top: 0 !important;
  }
  .icon-btn {
    display: grid;
    place-items: center;
    padding: 7px;
    color: var(--muted);
  }
  .icon-btn:hover:not(:disabled) {
    color: var(--ink);
  }
  .modes {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 12px -6px 0;
  }
  .modes button {
    display: flex;
    align-items: center;
    gap: 12px;
    border: 0;
    background: none;
    color: var(--muted);
    padding: 10px 12px;
    font-size: 14px;
    text-align: left;
    border-radius: var(--r-lg);
  }
  .modes button:hover {
    color: var(--ink);
  }
  .modes button[aria-current="page"] svg {
    color: var(--accent);
  }
  .one {
    border-style: dashed;
    background: none;
    color: var(--muted);
  }
  .one + .folder {
    margin-top: 8px;
  }
  .modes button[aria-current="page"] {
    background: var(--surface-3);
    color: var(--ink);
  }
  .mode > button {
    white-space: nowrap;
  }
  .search {
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    flex: 0 1 400px;
    margin-right: auto;
    margin-left: 12px;
    padding: 0 12px;
    color: var(--muted);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-lg);
  }
  .search:focus-within {
    border-color: var(--accent);
  }
  .search input {
    flex: 1;
    min-width: 0;
    padding: 10px 0;
    border: 0;
    background: none;
    outline: none;
  }
  .mode {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .chip {
    font: 500 12px/1 var(--sans);
    padding: 6px 9px;
    border-radius: 999px;
    background: var(--surface-2);
    border: 1px solid var(--line);
    color: var(--muted);
    white-space: nowrap;
  }
  .chip.on {
    color: var(--accent);
    border-color: color-mix(in srgb, var(--accent) 40%, transparent);
  }
  h2 {
    font: 500 11px/1 var(--mono);
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--faint);
    margin: 20px 0 10px;
  }
  aside {
    grid-area: a;
    padding: 0 16px 16px;
    border-right: 1px solid var(--line);
    overflow: auto;
    display: flex;
    flex-direction: column;
  }
  .drive {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 100%;
    margin-bottom: 8px;
    padding: 12px;
    text-align: left;
    background: var(--surface);
    border-radius: var(--r-lg);
  }
  .drive:hover:not(:disabled) {
    transform: translateY(-1px);
  }
  .drive:hover:not(:disabled) .go {
    color: var(--accent);
  }
  .row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .dname {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
  }
  .go {
    font-size: 12px;
    color: var(--muted);
    transition: color 0.15s;
  }
  .bar {
    display: block;
    height: 6px;
    background: var(--surface-3);
    border-radius: 3px;
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--accent);
    border-radius: 3px;
  }
  .bar.full span {
    background: var(--danger);
  }
  .small {
    font-size: 12px;
  }
  .muted {
    color: var(--muted);
  }
  .warn {
    color: var(--danger);
  }
  .folder {
    display: flex;
    gap: 6px;
  }
  .folder input {
    flex: 1;
    min-width: 0;
  }
  .error {
    color: var(--danger);
    font-size: 13px;
  }
  .legend {
    margin-top: auto;
    padding-top: 20px;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px 10px;
    font-size: 12px;
    color: var(--muted);
  }
  .legend span {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .legend i {
    width: 9px;
    height: 9px;
    border-radius: 2px;
  }
  main {
    grid-area: m;
    display: flex;
    flex-direction: column;
    min-width: 0;
    overflow: auto;
    min-height: 0;
    padding: 12px 16px 16px;
    gap: 10px;
  }
  .center {
    margin: auto;
    text-align: center;
    max-width: 440px;
  }
  .center p {
    margin: 6px 0;
  }
  .hero {
    font-size: 28px;
    font-weight: 500;
    letter-spacing: -0.03em;
  }
  .center button {
    margin-top: 16px;
  }
  .sniffer {
    display: grid;
    place-items: center;
    margin-bottom: 10px;
  }
  .grow {
    flex: 1;
  }
  .sweep {
    width: 30%;
    animation: sweep 1.2s ease-in-out infinite alternate;
  }
  @keyframes sweep {
    to {
      transform: translateX(233%);
    }
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 34px;
  }
  .crumbs {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px;
  }
  .crumb {
    border: 0;
    background: none;
    padding: 6px 6px;
    color: var(--muted);
    font-size: 14px;
  }
  .crumb:hover:not(:disabled) {
    color: var(--ink);
    background: var(--surface-2);
  }
  .crumb:disabled {
    opacity: 1;
    color: var(--ink);
  }
  .sep {
    color: var(--faint);
  }
  .stats {
    font-size: 13px;
    white-space: nowrap;
  }
  .note {
    margin: 0;
    font-size: 12px;
    color: var(--warn);
  }
  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 1fr 360px;
    gap: 12px;
  }
  .mapwrap {
    min-width: 0;
    min-height: 0;
  }
  .panel {
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-lg);
  }
  .tabs {
    display: flex;
    gap: 4px;
    padding: 6px;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    flex: 1;
    border: 0;
    background: none;
    color: var(--muted);
    padding: 9px;
  }
  .tabs button[aria-selected="true"] {
    background: var(--surface-3);
    color: var(--ink);
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 6px;
    overflow: auto;
  }
  .item {
    position: relative;
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    text-align: left;
    border: 0;
    background: none;
    padding: 8px;
    overflow: hidden;
    font-weight: 400;
    font-size: 13px;
    line-height: 1.3;
  }
  .item:hover:not(:disabled) {
    background: var(--surface-2);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name small {
    display: block;
    color: var(--faint);
    font-size: 11px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sz {
    flex: none;
    font-size: 12px;
  }
  .share {
    position: absolute;
    left: 8px;
    bottom: 1px;
    height: 2px;
    border-radius: 1px;
    opacity: 0.8;
  }
  .more {
    padding: 10px 8px;
    font-size: 12px;
  }
</style>

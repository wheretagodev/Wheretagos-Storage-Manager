<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Move, type Preset, type Run } from "$lib/api";
  import { ago, bytes, count, pathIcon, place } from "$lib/format";
  import { slide } from "svelte/transition";
  import { dragPick, withKeys } from "$lib/dragpick";
  import { openPath } from "@tauri-apps/plugin-opener";
  import WhereTo from "$lib/WhereTo.svelte";
  import AiSort from "$lib/AiSort.svelte";
  import { wentTo } from "$lib/runs";
  import CloudButton from "$lib/CloudButton.svelte";
  import Icon from "$lib/Icon.svelte";
  import { prefs, savePrefs, t } from "$lib/prefs.svelte";
  import type { MenuItem } from "$lib/ContextMenu.svelte";

  import StarLock from "$lib/StarLock.svelte";
  import { isKept, isLocked, keep, keptLast, toggle } from "$lib/keep.svelte";
  import Pig from "$lib/Pig.svelte";

  /** `cloud`: sorts inside that cloud folder instead of the drives. `start`: a kind to open with. */
  let { onmenu, cloud = null, start = "" }: { onmenu: (e: MouseEvent, path: string, isFolder: boolean, extra?: MenuItem[]) => void; cloud?: string | null; start?: string } = $props();

  let presets = $state<Preset[]>([]);
  let preset = $state<Preset | null>(null);
  let root = $state({ folder: "", chosen: false });
  /** Asking for the main folder; a kind clicked before that waits here. */
  let asking = $state(false);
  let waiting: Preset | null = null;
  let plan = $state<Move[]>([]);
  let picked = $state(new Set<number>());
  let runs = $state<Run[]>([]);
  let busy = $state(false);
  let reading = $state(false);
  /** Folders whose files are listed. */
  let open = $state(new Set<string>());
  let message = $state("");

  onMount(async () => {
    // The AI looks at loose files on this PC, not in a cloud.
    await loadPlaces();
    runs = await api.history();
    const first = presets.find((p) => p.id === start);
    if (first) choose(first);
  });

  async function loadPlaces() {
    root = await api.sortRoot();
    presets = (await api.presets()).filter((p) => !cloud || p.id !== "ai");
  }
  async function placed() {
    asking = false;
    await loadPlaces();
    const id = (waiting ?? preset)?.id;
    waiting = null;
    const p = presets.find((x) => x.id === id);
    if (p) choose(p);
  }

  /** Everything straight into one folder instead of one per year. */
  let flat = $state(false);
  /** Tick every file, not only the loose ones. */
  let everything = $state(false);
  const ai = $derived(preset?.id === "ai");
  /** Grouped by the folder files go to, not the one they come from. */
  const byName = $derived(preset?.id === "names" || ai);
  /** The run just made, to undo it or look at it. */
  let last = $state<Run | null>(null);
  const ticked = (l: Move[]) => new Set(l.flatMap((m, i) => ((everything || m.suggested) && !isKept(m.from) ? [i] : [])));

  /** The AI's last answer again, with or without a folder per year. */
  async function relay(years: boolean) {
    prefs.aiYears = years;
    savePrefs();
    try {
      plan = await api.aiAnswer(null, years);
      picked = ticked(plan);
      open = new Set();
    } catch (e) {
      message = t(String(e));
    }
  }

  async function teach(path: string) {
    const f = await api.pickFolder().catch(() => null);
    if (!f) return;
    try {
      await api.lessonTeach(path, f);
      if (ai) await relay(prefs.aiYears);
      else await choose(preset!);
      message = t("Learned. Files like it go to {place}.", { place: place(f) });
    } catch (e) {
      message = t(String(e));
    }
  }

  async function addFolder() {
    const f = await api.pickFolder().catch(() => null);
    if (f && !keep.locked.includes(f)) await toggle("locked", f);
    if (f && preset) choose(preset);
  }

  async function choose(p: Preset) {
    if (!cloud && !root.chosen) {
      waiting = p;
      asking = true;
      return;
    }
    preset = p;
    message = "";
    last = null;
    plan = [];
    open = new Set();
    if (p.id === "ai") return void (reading = false);
    reading = true;
    try {
      const found = await api.plan(p.id, flat, cloud);
      if (preset !== p) return; // another kind was clicked meanwhile
      plan = found;
      picked = ticked(plan);
    } catch (e) {
      message = String(e);
    }
    reading = false;
  }

  /** Another folder for this kind; null goes back to the usual one. */
  async function sendTo(pickOne: boolean) {
    const p = preset!;
    const f = pickOne ? await api.pickFolder().catch(() => null) : null;
    if (pickOne && !f) return;
    try {
      await api.sortDest(p.id, f);
      await loadPlaces();
      choose(presets.find((x) => x.id === p.id)!);
    } catch (e) {
      message = t(String(e));
    }
  }

  const EXT: Record<string, string> = { pdfs: "pdf", documents: "docx", photos: "jpg", screenshots: "png", videos: "mp4", installers: "msi", archives: "zip", music: "mp3", names: "txt" };
  const dir = (p: string) => p.slice(0, p.lastIndexOf("\\"));
  const file = (p: string) => p.slice(p.lastIndexOf("\\") + 1);
  /** A year alone says little: "School work › 2025". */
  const title = (d: string) => (/^\d{4}$/.test(file(d)) ? `${file(dir(d))} › ${file(d)}` : file(d) || d);
  /** Other drives with files in this plan: those are not copied across. */
  const elsewhere = $derived(preset && !preset.chosen && !cloud ? [...new Set(plan.map((m) => m.from.slice(0, 2).toUpperCase()))].filter((d) => d !== root.folder.slice(0, 2).toUpperCase()) : []);
  const pickedSize = $derived(plan.reduce((n, m, i) => (picked.has(i) ? n + m.size : n), 0));

  interface Group {
    dir: string;
    loose: boolean;
    files: number[];
    size: number;
  }
  /** Loose folders first, then the fullest. */
  const groups = $derived.by(() => {
    const map = new Map<string, Group>();
    plan.forEach((m, i) => {
      // By name: one group per shared name, wherever its files are.
      const d = dir(byName ? m.to : m.from);
      const g = map.get(d) ?? { dir: d, loose: m.suggested, files: [], size: 0 };
      g.files.push(i);
      g.size += m.size;
      map.set(d, g);
    });
    const all = [...map.values()].sort((a, b) => Number(b.loose) - Number(a.loose) || b.files.length - a.files.length);
    return keptLast(all, (g) => g.dir);
  });
  const byDir = $derived(new Map(groups.map((g) => [g.dir, g])));

  // Rows are a whole folder ("d:" + path) or one file ("f:" + index).
  const filesOf = (key: string) => (key.startsWith("d:") ? (byDir.get(key.slice(2))?.files ?? []) : [Number(key.slice(2))]);
  // A whole folder never takes what the user keeps in it; one file can still be ticked by hand.
  const pick = (keys: string[], on: boolean) =>
    (picked = withKeys(picked, keys.flatMap((k) => filesOf(k).filter((i) => !on || (k.startsWith("d:") ? !isKept(plan[i].from) : !isLocked(plan[i].from)))), on));
  const has = (key: string) => filesOf(key).every((i) => picked.has(i));

  async function run() {
    busy = true;
    message = "";
    try {
      const r = await api.sortRun([...picked], preset!.label);
      last = r.moves.length ? r : null;
      message =
        (r.moves.length ? t("Moved {n} files to {place}.", { n: count(r.moves.length), place: wentTo(r.moves) }) : "") +
        (r.failed.length ? " " + t("{n} could not be moved ({why}).", { n: r.failed.length, why: r.failed[0][1] }) : "");
      const done = new Set(r.moves.map((m) => m.from));
      plan = plan.filter((m) => !done.has(m.from));
      picked = new Set();
      if (ai) plan = [];
      else if (plan.length) plan = await api.plan(preset!.id, flat, cloud); // the backend picks by index: stay in step
      runs = await api.history();
    } catch (e) {
      message = String(e);
    }
    busy = false;
  }

  async function undo(r: Run) {
    busy = true;
    last = null;
    message = t("Putting files back…");
    try {
      const back = await api.undo(r.id);
      message =
        t("Put {n} files back.", { n: count(r.moves.length - back.failed.length) }) +
        (back.failed.length ? " " + t("{n} stayed ({why}).", { n: back.failed.length, why: back.failed[0][1] }) : "");
      runs = await api.history();
      if (preset && !ai) {
        plan = await api.plan(preset.id, flat, cloud);
        picked = ticked(plan);
      }
    } catch (e) {
      message = String(e);
    }
    busy = false;
  }
</script>

<div class="wrap view">
  {#if !cloud}
    <div class="top">
      <h1>{t("Sort files")}</h1>
      <span class="root muted">{t("Goes to")} <strong>{root.folder}</strong> <button class="small" onclick={() => (asking = true)}>{t("Change")}</button></span>
    </div>
  {/if}

  <div class="presets">
    {#each presets as p}
      <button class="preset" title={p.id === "names" ? t("Math_1, Math_2… together") : cloud ? undefined : p.folder} aria-pressed={preset?.id === p.id} onclick={() => choose(p)}>
        {#if p.id === "ai"}
          <svg class="spark" viewBox="0 0 24 24" width="26" height="26" aria-hidden="true"><path d="M11 3.500l1.900 5.600 5.600 1.900-5.600 1.900L11 18.500l-1.900-5.600L3.500 11l5.600-1.900ZM18.500 15l.8 2.200 2.200.8-2.200.8-.8 2.200-.8-2.200-2.200-.8 2.200-.8Z" fill="currentColor" /></svg>
        {:else}
          <Icon src={pathIcon("x." + (EXT[p.id] ?? "txt"))} size={26} />
        {/if}
        {t(p.label)}
      </button>
    {/each}
  </div>

  {#if message}
    <p class="message" role="status">
      {message}
      {#if last}
        <button onclick={() => openPath(wentTo(last!.moves))}>{t("Open folder")}</button>
        <button disabled={busy} onclick={() => undo(last!)}>{t("Undo")}</button>
      {/if}
    </p>
  {/if}

  {#if reading}
    <div class="empty muted pick"><div><div class="look"><Pig size={88} play="magnify" every={2600} /></div>{cloud ? t("Reading your cloud folder…") : t("Looking through all your drives. Only the first time takes a moment.")}</div></div>
  {:else if ai && !plan.length}
    {#if !last}<AiSort onplan={(p) => ((plan = p), (picked = ticked(p)), (message = ""))} />{/if}
  {:else if preset}
    <div class="bar">
      <span class="num muted">
        {t("{n} picked", { n: count(picked.size) })} · {bytes(pickedSize)}
      </span>
      {#if byName}
        <button disabled={!plan.length} onclick={() => (picked = new Set())}>{t("Pick none")}</button>
        {#if ai}
          <div class="seg" role="radiogroup" aria-label={t("Where to")}>
            <button role="radio" aria-checked={!prefs.aiYears} onclick={() => relay(false)}>{t("By topic")}</button>
            <button role="radio" aria-checked={prefs.aiYears} onclick={() => relay(true)}>{t("Topic and year")}</button>
          </div>
        {/if}
      {:else}
        <div class="seg" role="radiogroup" aria-label={t("Which files")}>
          <button role="radio" aria-checked={!everything} title={t("The ones that piled up in Downloads, Desktop or Documents.")} onclick={() => ((everything = false), (picked = ticked(plan)))}>{t("Only loose")}</button>
          <button role="radio" aria-checked={everything} onclick={() => ((everything = true), (picked = ticked(plan)))}>{t("All")}</button>
        </div>
        <div class="seg" role="radiogroup" aria-label={t("Where to")}>
          <button role="radio" aria-checked={!flat} onclick={() => ((flat = false), choose(preset!))}>{t("Per year")}</button>
          <button role="radio" aria-checked={flat} onclick={() => ((flat = true), choose(preset!))}>{t("One folder")}</button>
        </div>
      {/if}
      {#if !cloud}<CloudButton paths={[...picked].map((i) => plan[i].from)} ondone={() => (picked = new Set())} />{/if}
      <button class="primary" disabled={!picked.size || busy} onclick={run}>{t("Move {n} files", { n: count(picked.size) })}</button>
    </div>
    {#if !cloud}
      <p class="note muted">
        {t("{kind} go to", { kind: t(preset.label) })} <strong>{preset.folder}</strong>
        <button class="small" onclick={() => sendTo(true)}>{t("Change folder")}</button>
        {#if preset.chosen}<button class="small" onclick={() => sendTo(false)}>{t("Usual folder")}</button>{/if}
        {#each elsewhere as d (d)}<span>{t("What is on {d} stays there, in {place}.", { d, place: d + "\\Files" })}</span>{/each}
        {#if preset.id === "names"}<span>{t("Tick the groups that belong together.")}</span>{/if}
      </p>
    {/if}
    <ul class="list" use:dragPick={{ has, set: pick }}>
      {#each groups as g (g.dir)}
        {@const n = g.files.filter((i) => picked.has(i)).length}
        <li>
          <div
            class="row"
            class:on={n === g.files.length}
            class:kept={isKept(g.dir)}
            data-pick={isKept(g.dir) ? undefined : "d:" + g.dir}
            role="presentation"
            oncontextmenu={(e) => {
              e.preventDefault();
              onmenu(e, g.dir, true);
            }}
          >
            <input
              type="checkbox"
              checked={n === g.files.length}
              indeterminate={n > 0 && n < g.files.length}
              disabled={isLocked(g.dir)}
              onchange={(e) => pick(["d:" + g.dir], e.currentTarget.checked)}
              aria-label={t("Pick {name}", { name: g.dir })}
            />
            <Icon src={pathIcon(g.dir, true)} size={22} />
            <span class="name">
              {title(g.dir)}
              <small title={g.dir}>{byName ? t("goes to {place}", { place: place(g.dir) }) : place(g.dir)}</small>
            </span>
            {#if g.loose}<span class="badge high">{t("loose")}</span>{/if}
            <span class="sz num">{t("{n} files", { n: count(g.files.length) })} · {bytes(g.size)}</span>
            <button class="more" aria-expanded={open.has(g.dir)} onclick={() => (open = withKeys(open, [g.dir], !open.has(g.dir)))}>
              {open.has(g.dir) ? t("Hide") : t("Show files")}
            </button>
            {#if !byName}<StarLock path={g.dir} onkeep={() => pick(["d:" + g.dir], false)} />{/if}
          </div>
          {#if open.has(g.dir)}
            <div transition:slide={{ duration: g.files.length < 80 ? 180 : 0 }}>
              {#each g.files as i (i)}
                {@const m = plan[i]}
                <div
                  class="row sub"
                  class:on={picked.has(i)}
                  class:kept={isKept(m.from)}
                  data-pick={isKept(m.from) ? undefined : "f:" + i}
                  data-file={m.from}
                  role="presentation"
                  oncontextmenu={(e) => {
                    e.preventDefault();
                    onmenu(e, m.from, false, cloud || preset?.id === "names" ? [] : [{ label: t("Always put files like this in…"), run: () => teach(m.from) }]);
                  }}
                >
                  <input type="checkbox" checked={picked.has(i)} disabled={isLocked(m.from)} onchange={(e) => pick(["f:" + i], e.currentTarget.checked)} aria-label={t("Pick {name}", { name: file(m.from) })} />
                  <Icon src={pathIcon(m.from)} size={18} />
                  <span class="name">
                    {file(m.from)}
                    <small class="to" title="{m.from} → {m.to}">{byName ? t("now in {place}", { place: place(dir(m.from)) }) : "→ " + place(dir(m.to))}{file(m.to) !== file(m.from) ? " " + t("as {name}", { name: file(m.to) }) : ""}</small>
                  </span>
                  <span class="sz num">{bytes(m.size)}</span>
                  <StarLock path={m.from} onkeep={() => pick(["f:" + i], false)} />
                </div>
              {/each}
            </div>
          {/if}
        </li>
      {:else}
        <li class="empty muted">{t("Nothing of this kind to sort.")}</li>
      {/each}
    </ul>
  {:else}
    <div class="empty muted pick"><div><Pig size={88} play="idea" />{t("Pick what to gather.")}</div></div>
  {/if}

  {#if asking}<WhereTo onclose={() => ((asking = false), (waiting = null))} onpick={placed} />{/if}

  <section class="alone">
    <span>{t("Never look in:")}</span>
    {#each keep.locked as f (f)}<button title={f} onclick={() => toggle("locked", f).then(() => preset && choose(preset))} aria-label={t("Unlock {name}", { name: place(f) })}>{place(f)} ✕</button>{/each}
    <button class="add" onclick={addFolder}>+ {t("Add a folder")}</button>
  </section>

  {#if runs.length}
    <details class="history">
      <summary>{t("Past runs")} <span class="num">{runs.length}</span></summary>
      <div class="runs">
        {#each runs as r (r.id)}
          <div class="run" class:undone={r.undone}>
            <span class="name" title={wentTo(r.moves)}>{t(r.label)} <small>{t("{n} files", { n: count(r.moves.length) })} → {wentTo(r.moves)} · {ago(r.at)}{r.undone ? " · " + t("undone") : ""}</small></span>
            {#if !r.undone && r.moves.length}
              <button onclick={() => openPath(wentTo(r.moves)).catch((e) => (message = String(e)))}>{t("Open folder")}</button>
              <button disabled={busy} onclick={() => undo(r)}>{t("Undo")}</button>
            {/if}
          </div>
        {/each}
      </div>
    </details>
  {/if}
</div>

<style>
  .wrap {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-height: 0;
    flex: 1;
  }
  h1 {
    margin: 4px 0 4px;
    font-size: 22px;
    font-weight: 500;
    letter-spacing: -0.02em;
  }
  p {
    margin: 0;
    max-width: 760px;
  }
  .muted {
    color: var(--muted);
  }
  .presets {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 8px;
  }
  .look {
    display: grid;
    place-items: center;
    margin-bottom: 10px;
  }
  .alone {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--muted);
  }
  .alone button {
    padding: 6px 10px;
    border-radius: 999px;
    font-size: 12px;
  }
  .alone .add {
    background: none;
    border-style: dashed;
    color: var(--muted);
  }
  .preset {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px;
    text-align: left;
    background: var(--surface);
    border-radius: var(--r-lg);
  }
  .preset:hover:not(:disabled) {
    transform: translateY(-1px);
  }
  .preset[aria-pressed="true"] {
    border-color: var(--accent);
  }
  .bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    padding: 8px 10px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-lg);
  }
  .bar .num {
    margin-right: auto;
    font-size: 12px;
  }
  .note {
    font-size: 12px;
  }
  .message {
    font-size: 13px;
    color: var(--accent);
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 6px;
    overflow: auto;
    flex: 1;
    min-height: 120px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-lg);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 7px 10px;
    border-radius: var(--r);
    cursor: pointer;
    transition: background 0.15s;
  }
  .row:hover {
    background: var(--surface-2);
  }
  .row.on {
    background: color-mix(in srgb, var(--accent) 7%, transparent);
  }
  input[type="checkbox"] {
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--accent);
    flex: none;
  }
  .name {
    flex: 1;
    min-width: 0;
    font-size: 13px;
    line-height: 1.35;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name small {
    display: block;
    font-size: 11px;
    color: var(--faint);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .name .to {
    color: var(--accent);
    opacity: 0.8;
  }
  .sz {
    flex: none;
    font-size: 12px;
  }
  .empty {
    padding: 24px;
    text-align: center;
    font-size: 13px;
  }
  .sub {
    margin-left: 28px;
    padding: 5px 10px;
  }
  .more {
    flex: none;
    min-width: 96px;
  }
  .pick {
    flex: 1;
    display: grid;
    place-items: center;
    border: 1px dashed var(--line);
    border-radius: var(--r-lg);
  }
  summary {
    cursor: pointer;
    font-size: 13px;
    color: var(--muted);
  }
  .runs {
    max-height: 170px;
    margin-top: 8px;
    overflow: auto;
  }
  .run.undone {
    opacity: 0.55;
  }
  .spark {
    flex: none;
    color: var(--accent);
  }
  .small {
    margin-left: 6px;
    padding: 5px 9px;
    font-size: 12px;
  }
  .message button {
    margin-left: 8px;
  }
  .root {
    margin-left: auto;
    font-size: 13px;
  }
  .root strong {
    font: 500 12px/1.4 var(--mono);
    color: var(--ink);
  }
  .note span {
    margin-left: 8px;
  }
  .note strong {
    font-weight: 600;
    color: var(--ink);
  }
  .history {
    padding: 9px 12px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-lg);
  }
  .run {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 4px 0;
  }
</style>

<script lang="ts">
  import { onMount } from "svelte";
  import { openPath } from "@tauri-apps/plugin-opener";
  import { api, type Drive, type JunkView, type Move, type Preset, type Ram, type Run, type Settings } from "$lib/api";
  import { bytes, COLORS, count, driveIcon, folderOf, nameIn, pathIcon } from "$lib/format";
  import { feedPig } from "$lib/meal.svelte";
  import { prefs, savePrefs, t } from "$lib/prefs.svelte";
  import { withKeys } from "$lib/dragpick";
  import { wentTo } from "$lib/runs";
  import WhereTo from "$lib/WhereTo.svelte";
  import Ask from "$lib/Ask.svelte";
  import Icon from "$lib/Icon.svelte";
  import Pig from "$lib/Pig.svelte";

  let { drives, scan, go }: { drives: Drive[]; scan: (mount: string) => void; go: (place: "deep" | "suggest" | "dupes" | "names" | "ram" | "ai" | "grew") => void } = $props();

  type Card = "clean" | "ram" | "sort";
  let open = $state<"clean" | "ram" | null>(null);
  let busy = $state<Card | "undo" | null>(null);
  let said = $state<Partial<Record<Card, { text: string; bad?: boolean }>>>({});
  const say = (c: Card, text: string, bad = false) => (said[c] = { text, bad });

  let junk = $state<JunkView | null>(null);
  let ram = $state<Ram | null>(null);
  let loose = $state<Move[] | null>(null);
  let lastSort = $state<Run | null>(null);
  let presets = $state<Preset[]>([]);
  let root = $state({ folder: "", chosen: false });
  let settings = $state<Settings | null>(null);

  const loadJunk = () => api.junk().then((j) => (junk = j));
  const loadSort = () => api.plan("quick").then((m) => (loose = m));
  async function loadPlaces() {
    [presets, root] = await Promise.all([api.presets(), api.sortRoot()]);
  }
  async function loadRam() {
    ram = await api.ram();
    if (!shut) shut = new Set(ram.apps.filter((a) => !a.locked && (ram!.gaming.list.length ? ram!.gaming.list.includes(a.key) : a.suggested)).map((a) => a.key));
  }
  onMount(() => {
    loadJunk().catch((e) => say("clean", String(e), true));
    loadRam().catch((e) => say("ram", String(e), true));
    loadSort().catch((e) => say("sort", String(e), true));
    loadPlaces();
    loadMix().catch(() => {});
    api.settings().then((s) => (settings = s));
  });

  // ---- Clean ----
  const spots = $derived((junk?.spots ?? []).filter((s) => s.size && (!s.admin || junk!.admin)).sort((a, b) => b.size - a.size));
  const trash = $derived(spots.reduce((n, s) => n + s.size, 0));
  /** What the last smart clean added up to; before the first one, what is known without a scan. */
  const estimate = $derived(prefs.smart || trash + (junk?.bin[0] ?? 0));
  async function clean() {
    busy = "clean";
    try {
      const c = await api.junkClean(spots.map((s) => s.id));
      feedPig(c.freed, t("freed"));
      prefs.smart = Math.max(0, prefs.smart - c.freed);
      savePrefs();
      say("clean", c.freed ? t("Done: {size} more room.", { size: bytes(c.freed) }) : t("Nothing left to clean right now."));
      await loadJunk();
    } catch (e) {
      say("clean", String(e), true);
    }
    busy = null;
  }

  // ---- RAM ----
  /** Apps ticked to close: the gaming list when there is one, else the big ones nobody needs open. */
  let shut = $state<Set<string> | null>(null);
  const running = $derived((ram?.apps ?? []).filter((a) => !a.locked).slice(0, 12));
  const closing = $derived((ram?.apps ?? []).filter((a) => !a.locked && shut?.has(a.key)));
  const back = $derived(closing.reduce((n, a) => n + a.bytes, 0));
  function tick(key: string) {
    const next = new Set(shut);
    if (!next.delete(key)) next.add(key);
    shut = next;
  }
  async function free() {
    busy = "ram";
    const list = closing;
    try {
      const gone = await Promise.all(list.map((a) => api.ramClose(a.key).catch(() => false)));
      const closed = list.filter((_, i) => gone[i]);
      feedPig(closed.reduce((n, a) => n + a.bytes, 0), t("of RAM back"), closed.map((a) => pathIcon(a.exe)));
      const stayed = list.filter((_, i) => !gone[i]).map((a) => a.name);
      say("ram", t("Closed {n} apps.", { n: closed.length }) + (stayed.length ? " " + t("Stayed open: {names}.", { names: stayed.join(", ") }) : ""));
      await loadRam();
    } catch (e) {
      say("ram", String(e), true);
    }
    busy = null;
  }

  // ---- Tidy: up to three quick questions, then it runs ----
  type Question = "where" | "kinds" | "desk" | "years";
  let ask = $state<Question | null>(null);
  /** Kinds the user said no to. */
  let not = $state(new Set<string>());
  let desk = true;
  const all = $derived((loose ?? []).filter((m) => m.suggested));
  const onDesktop = (m: Move) => /\\desktop$/i.test(folderOf(m.from));
  const YEAR = /\\\d{4}$/;
  const kinds = $derived(
    presets
      .map((p) => ({ ...p, files: all.filter((m) => m.kind === p.id) }))
      .filter((p) => p.files.length)
      .sort((a, b) => b.files.length - a.files.length),
  );
  const wanted = $derived(all.filter((m) => !not.has(m.kind)));
  let wrong = $state("");
  /** Another folder for a kind; `pick` false goes back to the usual one. */
  async function sendTo(kind: string, pick: boolean) {
    const f = pick ? await api.pickFolder().catch(() => null) : null;
    if (pick && !f) return;
    try {
      await api.sortDest(kind, f);
      wrong = "";
      await loadPlaces();
      await loadSort();
    } catch (e) {
      wrong = t(String(e));
    }
  }
  async function setAuto(on: boolean) {
    if (!settings) return;
    // It works from the tray, so closing the window must not end the app.
    settings = { ...settings, autosort: on, tray: on || settings.tray };
    await api.setSettings($state.snapshot(settings)).catch((e) => say("sort", String(e), true));
  }

  function startTidy() {
    not = new Set();
    desk = true;
    said.sort = undefined;
    ask = root.chosen ? "kinds" : "where";
  }
  const mixed = (m: Move[]) => m.some(onDesktop) && !m.every(onDesktop);
  /** A question comes before anything moves. */
  const asks = (m: Move[]) => mixed(m) || m.some((x) => YEAR.test(folderOf(x.to)));
  /** The next question that matters for what was picked; after the last one it runs. */
  function next(from: Question) {
    if (from === "kinds" && mixed(wanted)) return (ask = "desk");
    if (from !== "years" && wanted.some((m) => (desk || !onDesktop(m)) && YEAR.test(folderOf(m.to)))) return (ask = "years");
    tidyUp(false);
  }
  async function tidyUp(flat: boolean) {
    ask = null;
    busy = "sort";
    if (settings && settings.flat !== flat) api.setSettings({ ...$state.snapshot(settings), flat }).then(() => (settings!.flat = flat));
    const from = new Set(wanted.filter((m) => desk || !onDesktop(m)).map((m) => m.from));
    try {
      if (flat) loose = await api.plan("quick", true);
      const r = await api.sortRun(loose!.flatMap((m, i) => (from.has(m.from) ? [i] : [])), "Quick tidy");
      lastSort = r.moves.length ? r : null;
      say("sort", (r.moves.length ? t("Moved {n} files to {place}.", { n: count(r.moves.length), place: wentTo(r.moves) }) : "") + (r.failed.length ? " " + t("{n} could not be moved ({why}).", { n: r.failed.length, why: r.failed[0][1] }) : ""));
    } catch (e) {
      say("sort", String(e), true);
    }
    await loadSort().catch((e) => say("sort", String(e), true));
    busy = null;
  }
  async function undo() {
    busy = "undo";
    try {
      const r = await api.undo(lastSort!.id);
      say("sort", t("Put {n} files back.", { n: count(r.moves.length - r.failed.length) }));
      lastSort = null;
      await loadSort();
    } catch (e) {
      say("sort", String(e), true);
    }
    busy = null;
  }

  const disks = $derived(drives.filter((d) => !d.cloud));

  // ---- The drive in the middle ----
  /** What each drive held at its last scan: bytes per part, kept so the ring has its colours right away. */
  type Mix = Record<string, Partial<Record<(typeof PARTS)[number][0], number>>>;
  const PARTS = [
    ["games", "Games", COLORS.game],
    ["apps", "Apps", COLORS.app],
    ["media", "Photos and videos", COLORS.image],
    ["system", "Windows and app data", "#a78bfa"],
    ["other", "Other files", COLORS.program],
  ] as const;
  const PART: Record<string, (typeof PARTS)[number][0]> = { games: "games", apps: "apps", projects: "apps", videos: "media", photos: "media", music: "media", system: "system" };
  let mix = $state<Mix>(JSON.parse(localStorage.getItem("mix") ?? "{}"));
  async function loadMix() {
    const s = await api.status();
    if (!s.hasResult || s.path.length > 3) return;
    const parts: Mix[string] = {};
    for (const k of await api.byKind()) {
      const p = PART[k.kind] ?? "other";
      parts[p] = (parts[p] ?? 0) + k.size;
    }
    mix[s.path] = parts;
    localStorage.setItem("mix", JSON.stringify(mix));
  }
  let chosen = $state("");
  const fullest = $derived([...disks].filter((d) => !d.removable).sort((a, b) => a.free / a.total - b.free / b.total)[0]);
  const disk = $derived(disks.find((d) => d.mount === chosen) ?? fullest ?? disks[0]);
  const R = 104;
  const ROUND = 2 * Math.PI * R;
  /** The ring's arcs, as shares of the whole drive. They always add up to what is used. */
  const arcs = $derived.by(() => {
    if (!disk) return [];
    const used = disk.total - disk.free;
    const known = mix[disk.mount];
    if (!known) return [{ name: "", color: disk.free / disk.total < 0.1 ? "var(--danger)" : "var(--accent)", size: used, from: 0 }];
    const sum = Object.values(known).reduce((n, v) => n + v, 0);
    const fit = Math.min(1, used / Math.max(1, sum));
    let from = 0;
    return PARTS.map(([id, name, color]) => {
      const size = (known[id] ?? 0) * fit + (id === "other" ? Math.max(0, used - sum) : 0);
      from += size;
      return { name, color, size, from: from - size };
    }).filter((a) => a.size > used * 0.005);
  });
  const tight = $derived([...disks].filter((d) => !d.removable && d.free / d.total < 0.1).sort((a, b) => a.free - b.free)[0]);
  const nameOf = (d: Drive) => d.label || t("Drive {d}", { d: d.mount.slice(0, 2) });

  const MORE = [
    ["ai", "Sort with AI", "M11 3.500l1.900 5.600 5.600 1.900-5.600 1.900L11 18.500l-1.900-5.600L3.500 11l5.600-1.900ZM18.500 16v5M16 18.500h5"],
    ["grew", "What grew", "M4 20V4M4 20h16M8 16l4-5 3 2.500 5-7M16 6.500h4v4"],
    ["suggest", "Unused apps", "M4 4h6v6H4ZM14 4h6v6h-6ZM4 14h6v6H4ZM17 13.500a3.500 3.500 0 1 0 0 7 3.500 3.500 0 0 0 0-7ZM17 15.500V17l1 .800"],
    ["dupes", "Double files", "M8 8h7l4 4v9H8ZM15 8v4h4M5 16V3h8"],
    ["names", "Gather homework", "M12 4 2 9l10 5 10-5ZM6 11v5c3.500 3 8.500 3 12 0v-5M22 9v6"],
  ] as const;

  const CARD_ICON = {
    cache: "M14 3l-3.500 8M7.500 10l7 3M7.500 10C6 14 4.500 16 2.500 17.500c3 2.500 6 3.500 9 3.500 1.500-2 2.500-5 3-8M7 17.500l-1.500 2M11 18l-1 2.500M18.500 12v4M16.500 14h4M19.500 5v3M18 6.500h3",
    smart: "M4 6l1.500 1.500L8 5M4 12l1.500 1.500L8 11M11 6h9M11 12h3M4 18h4M15.500 12.500a3.500 3.500 0 1 0 0 7 3.500 3.500 0 0 0 0-7ZM18 18.500l3 3",
    ram: "M3 7h18v9H3ZM7 10v3M11 10v3M15 10v3M5.500 16v3M9 16v3M12 16v3M15 16v3M18.500 16v3",
    tidy: "M12 2v6M9.500 5.500 12 8l2.500-2.500M3 9.500h5l2 2h11V21H3ZM5 2.500h3v4H5ZM16 2.500h3v4h-3Z",
  };
</script>

{#snippet icon(d: string)}
  <svg class="ico" viewBox="0 0 24 24" width="24" height="24" aria-hidden="true"><path {d} fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>
{/snippet}

{#snippet about(c: Card, text: string)}
  <p class:said={said[c]} class:bad={said[c]?.bad} role={said[c] ? "status" : undefined}>{said[c]?.text ?? text}</p>
{/snippet}

<div class="home">
  <section class="disk">
    <div class="hello">
      <Pig size={72} play={tight ? "surprised" : "wink"} />
      <h1>{tight ? t("{drive} is almost full.", { drive: nameOf(tight) }) : t("Your PC has room to breathe.")}</h1>
    </div>
    {#if disk}
      <button class="ring" onclick={() => scan(disk.mount)} title={t("See what takes up space")}>
        <svg viewBox="0 0 240 240" aria-hidden="true">
          <circle cx="120" cy="120" r={R} stroke="var(--surface-3)" />
          {#each arcs as a (a.name)}
            {@const long = (a.size / disk.total) * ROUND}
            <circle cx="120" cy="120" r={R} stroke={a.color} stroke-dasharray="{Math.max(1, long - (arcs.length > 1 ? 3 : 0))} {ROUND}" stroke-dashoffset={-(a.from / disk.total) * ROUND} />
          {/each}
        </svg>
        <span class="free"><strong class="num" class:warn={disk.free / disk.total < 0.1}>{bytes(disk.free)}</strong>{t("free of {size}", { size: bytes(disk.total) })}<em>{t("See what takes up space")}</em></span>
      </button>
      {#if arcs.length > 1}
        <ul class="parts">
          {#each arcs as a (a.name)}<li><i style="background:{a.color}"></i>{t(a.name)}<span class="num">{bytes(a.size)}</span></li>{/each}
        </ul>
      {/if}
      {#if disks.length > 1}
        <div class="drives" role="radiogroup" aria-label={t("Drives")}>
          {#each disks as d (d.mount)}
            <button role="radio" aria-checked={d === disk} onclick={() => (chosen = d.mount)}><Icon src={driveIcon(d.mount)} size={18} />{nameOf(d)}<span class="num" class:warn={d.free / d.total < 0.1}>{bytes(d.free)}</span></button>
          {/each}
        </div>
      {/if}
    {/if}
  </section>

  <section class="acts">
    <article>
      {@render icon(CARD_ICON.cache)}
      <div class="what">
        <h2>{t("Clear cache")}</h2>
        {@render about("clean", t("Clears up space without deleting any important file."))}
        {#if spots.length}<button class="plain" onclick={() => (open = "clean")}>{t("What goes?")}</button>{/if}
      </div>
      <p class="figure num">{junk ? bytes(trash) : "…"}</p>
      <button class="big" class:primary={trash} disabled={!trash || !!busy} onclick={clean}>{busy === "clean" ? t("Clearing…") : !junk ? t("Looking…") : trash ? t("Clear cache") : t("All clean")}</button>
    </article>

    <article>
      {@render icon(CARD_ICON.smart)}
      <div class="what">
        <h2>{t("Smart clean")}</h2>
        <p>{t("Shows you what else can go, one step at a time. You decide.")}</p>
      </div>
      <p class="figure num">{#if estimate}<small>{t("about")}</small>{bytes(estimate)}{/if}</p>
      <button class="big" onclick={() => go("deep")}>{t("Start")}</button>
    </article>

    <article>
      {@render icon(CARD_ICON.ram)}
      <div class="what">
        <h2>{t("Free up RAM")}</h2>
        {@render about("ram", t("Makes your PC faster by closing apps you are not using."))}
        <button class="plain" onclick={() => go("ram")}>{t("Gaming mode")}</button>
      </div>
      <p class="figure num"><small>{t("in use")}</small>{ram ? `${Math.round((1 - ram.available / ram.total) * 100)}%` : "…"}</p>
      <button class="big" disabled={!running.length || !!busy} onclick={() => (open = "ram")}>{busy === "ram" ? t("Closing…") : !ram ? t("Looking…") : t("Free up {size}", { size: bytes(back) })}</button>
    </article>

    <article>
      {@render icon(CARD_ICON.tidy)}
      <div class="what">
        <h2>{t("Tidy up files")}{#if settings?.autosort}<span class="auto">{t("automatic")}</span>{/if}</h2>
        {@render about("sort", t("Puts loose files from Downloads and the Desktop into folders: PDFs, Photos…"))}
        {#if lastSort}<button class="plain" disabled={!!busy} onclick={undo}>{t("Undo")}</button><button class="plain" onclick={() => openPath(wentTo(lastSort!.moves))}>{t("Where?")}</button>{/if}
      </div>
      <p class="figure num"><small>{t("loose files")}</small>{loose ? count(all.length) : "…"}</p>
      <button class="big" disabled={!all.length || !!busy} onclick={startTidy}>
        {busy === "sort" ? t("Tidying…") : busy === "undo" ? t("Putting files back…") : !loose ? t("Looking…") : all.length ? t("Tidy up") : t("All tidy")}
      </button>
    </article>
  </section>

  <nav class="more" aria-label={t("More")}>
    {#each MORE as [id, name, icon]}
      <button onclick={() => go(id)}>
        <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><path d={icon} fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>
        {t(name)}
      </button>
    {/each}
  </nav>
</div>

{#if open === "clean"}
  <Ask title={t("What goes?")} onclose={() => (open = null)}>
    <ul>
      {#each spots as s (s.id)}<li title={t(s.note)}><span>{t(s.label)}</span><span class="num">{bytes(s.size)}</span></li>{/each}
    </ul>
  </Ask>
{:else if open === "ram"}
  <Ask title={t("Close these apps?")} onclose={() => (open = null)}>
    <ul>
      {#each running as a (a.key)}
        <li><label><input type="checkbox" checked={shut?.has(a.key)} onchange={() => tick(a.key)} /><Icon src={pathIcon(a.exe)} size={20} /><span>{a.name}</span></label><span class="num">{bytes(a.bytes)}</span></li>
      {/each}
    </ul>
    <button class="primary big" disabled={!closing.length} onclick={() => ((open = null), free())}>{t("Close {n} apps · {size}", { n: closing.length, size: bytes(back) })}</button>
  </Ask>
{:else if ask === "where"}
  <WhereTo
    onclose={() => ask === "where" && (ask = null)}
    onpick={async () => {
      await loadPlaces();
      await loadSort().catch((e) => say("sort", String(e), true));
      ask = "kinds";
    }}
  />
{:else if ask === "kinds"}
  <Ask title={t("Put these files in folders?")} onclose={() => ask === "kinds" && (ask = null)}>
    <p>{t("They move out of Downloads and the Desktop. Nothing is deleted, and you can undo it.")}</p>
    <p class="root"><span>{t("Into folders in")}<strong>{root.folder}</strong></span><button class="change" onclick={() => (ask = "where")}>{t("Change")}</button></p>
    <ul>
      {#each kinds as k (k.id)}
        <li title={k.files.map((m) => nameIn(m.from)).slice(0, 15).join("\n")}>
          <label><input type="checkbox" checked={!not.has(k.id)} onchange={(e) => (not = withKeys(not, [k.id], !e.currentTarget.checked))} /><Icon src={pathIcon(k.files[0].from)} size={22} /><span>{t(k.label)} <em class="num">{count(k.files.length)}</em><small>{nameIn(k.files[0].from)}{k.files.length > 1 ? " " + t("and {n} more", { n: count(k.files.length - 1) }) : ""}</small><small>→ {k.folder.startsWith(root.folder + "\\") ? nameIn(root.folder) + k.folder.slice(root.folder.length) : k.folder}</small></span></label>
          {#if k.chosen}<button class="plain" onclick={() => sendTo(k.id, false)}>{t("Usual folder")}</button>{/if}
          <button class="change" onclick={() => sendTo(k.id, true)}>{t("Change")}</button>
        </li>
      {/each}
    </ul>
    {#if wrong}<p class="said bad" role="alert">{wrong}</p>{/if}
    <label class="keep"><input type="checkbox" checked={!!settings?.autosort} onchange={(e) => setAuto(e.currentTarget.checked)} />{t("From now on, sort new downloads automatically")}</label>
    <button class="primary big" disabled={!wanted.length} onclick={() => next("kinds")}>{asks(wanted) ? t("Next") : t("Move {n} files", { n: count(wanted.length) })}</button>
  </Ask>
{:else if ask === "desk"}
  <Ask title={t("Tidy the Desktop too?")} onclose={() => ask === "desk" && (ask = null)}>
    <div class="answers">
      <button class="big" onclick={() => ((desk = true), next("desk"))}>{t("Yes, the Desktop too")}<small>{t("{n} files", { n: count(wanted.length) })}</small></button>
      <button class="big" onclick={() => ((desk = false), next("desk"))}>{t("Only Downloads")}<small>{t("{n} files", { n: count(wanted.filter((m) => !onDesktop(m)).length) })}</small></button>
    </div>
  </Ask>
{:else if ask === "years"}
  <Ask title={t("How should I put them away?")} onclose={() => ask === "years" && (ask = null)}>
    <div class="answers">
      <button class="big" onclick={() => tidyUp(false)}>{t("A folder per year")}<small>Photos › 2026</small></button>
      <button class="big" onclick={() => tidyUp(true)}>{t("All in one folder")}<small>Photos</small></button>
    </div>
  </Ask>
{/if}

<style>
  /* Fills the window: the drive on the left, what to do about it on the right. */
  .home {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template: minmax(0, 1fr) auto / minmax(300px, 5fr) minmax(0, 7fr);
    gap: 12px 28px;
    animation: arrive 0.22s ease-out;
  }
  .disk {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    min-height: 0;
    padding: 4px 0 4px 8px;
  }
  .hello {
    align-self: stretch;
    display: flex;
    align-items: center;
    gap: 14px;
  }
  h1 {
    margin: 0;
    font-size: 24px;
    line-height: 1.2;
    font-weight: 500;
    letter-spacing: -0.03em;
  }
  h2 {
    margin: 0;
    font-size: 17px;
    line-height: 1.3;
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  p {
    margin: 0;
    color: var(--muted);
    line-height: 1.45;
  }
  .ring {
    position: relative;
    flex: 1 1 0;
    min-height: 180px;
    max-height: 540px;
    aspect-ratio: 1;
    max-width: 100%;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: none !important;
  }
  .ring svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    rotate: -90deg;
  }
  .ring circle {
    fill: none;
    stroke-width: 15;
    transition: stroke-dasharray 0.4s, stroke-dashoffset 0.4s, stroke-width 0.15s;
  }
  .ring:hover circle {
    stroke-width: 18;
  }
  .free {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    font-size: 14px;
    font-weight: 400;
    color: var(--muted);
  }
  .free strong {
    font-size: clamp(30px, 5.4vh, 50px);
    line-height: 1;
    font-weight: 500;
    letter-spacing: -0.05em;
    color: var(--ink);
  }
  .free em {
    margin-top: 2px;
    font-style: normal;
    font-size: 12px;
    color: var(--accent);
  }
  .free .warn,
  .warn {
    color: var(--danger);
  }
  @media (max-height: 700px) {
    .free em {
      display: none;
    }
  }
  .parts {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 6px 16px;
    font-size: 12px;
    color: var(--muted);
    overflow: visible;
  }
  .parts li {
    padding: 0;
    gap: 7px;
  }
  .parts i {
    width: 9px;
    height: 9px;
    border-radius: 3px;
  }
  .parts .num {
    padding: 0;
    color: var(--ink);
  }
  .drives {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 6px;
  }
  .drives button {
    display: flex;
    align-items: center;
    gap: 8px;
    border-color: transparent;
    background: none;
    color: var(--muted);
    border-radius: var(--r-lg);
  }
  .drives button[aria-checked="true"] {
    color: var(--ink);
    background: var(--surface-3);
  }
  .acts {
    display: grid;
    grid-auto-rows: minmax(0, 1fr);
    min-height: 0;
  }
  article {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto 158px;
    align-items: center;
    gap: 18px;
    min-height: 0;
    padding: 8px 0;
  }
  article + article {
    border-top: 1px solid var(--line);
  }
  .ico {
    box-sizing: content-box;
    padding: 13px;
    border-radius: 14px;
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 12%, transparent);
  }
  .what p {
    margin-top: 3px;
    font-size: 13px;
  }
  .figure {
    font-size: 24px;
    line-height: 1;
    text-align: right;
    white-space: nowrap;
    letter-spacing: -0.04em;
    color: var(--ink);
  }
  .figure small {
    display: block;
    margin-bottom: 7px;
    font: 400 12px/1 var(--sans);
    letter-spacing: 0;
    color: var(--muted);
  }
  .plain {
    border: 0;
    background: none;
    color: var(--accent);
    padding: 4px;
    margin: 4px 8px -4px -4px;
    font-size: 12px;
  }
  .plain:hover:not(:disabled) {
    background: none;
    color: var(--accent-hover);
  }
  label {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 10px;
    min-width: 0;
    cursor: pointer;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 46vh;
    overflow: auto;
    font-size: 13px;
  }
  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 7px 0;
  }
  li span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  li .num {
    flex: none;
    padding-right: 6px;
    font-size: 12px;
    color: var(--muted);
  }
  li em {
    margin-left: 6px;
    font-style: normal;
    color: var(--muted);
  }
  li small {
    display: block;
    margin-top: 3px;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 12px;
    color: var(--muted);
  }
  .root {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    margin: 0;
    color: var(--muted);
  }
  .root strong {
    display: block;
    margin-top: 4px;
    font: 500 13px/1.4 var(--mono);
    color: var(--ink);
    overflow-wrap: anywhere;
  }
  .change {
    padding: 7px 10px;
    font-size: 12px;
  }
  li .plain {
    margin: 0;
  }
  .keep {
    font-size: 13px;
    color: var(--muted);
  }
  .auto {
    margin-left: 8px;
    font-size: 12px;
    font-weight: 400;
    color: var(--accent);
  }
  .said {
    font-size: 13px;
    color: var(--accent);
  }
  .said.bad {
    color: var(--danger);
  }
  .answers {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }
  .answers button {
    padding: 22px 14px;
  }
  .answers button:hover {
    border-color: var(--accent);
  }
  .answers small {
    display: block;
    margin-top: 8px;
    font: 400 12px/1 var(--sans);
    color: var(--muted);
  }
  .more {
    grid-column: 1 / -1;
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 1fr;
    gap: 6px;
    padding-top: 10px;
    border-top: 1px solid var(--line);
  }
  .more button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    padding: 14px 8px;
    font-size: 14px;
    color: var(--muted);
    border-color: transparent;
    background: none;
    border-radius: var(--r-lg);
  }
  .more button:hover {
    color: var(--ink);
    background: var(--surface);
  }
  .more svg {
    flex: none;
    color: var(--accent);
  }
  @media (max-width: 1120px) {
    .home {
      column-gap: 18px;
    }
    article {
      grid-template-columns: auto minmax(0, 1fr) auto auto;
      gap: 12px;
    }
    /* No room to explain: the tooltips and the names have to do. What was just done still shows. */
    .what p:not(.said) {
      display: none;
    }
    article .big {
      padding: 12px 14px;
      font-size: 13px;
    }
    .figure {
      font-size: 19px;
    }
    .more button {
      font-size: 13px;
    }
  }
</style>

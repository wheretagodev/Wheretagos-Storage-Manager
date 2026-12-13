<script lang="ts">
  import { onMount } from "svelte";
  import { openPath } from "@tauri-apps/plugin-opener";
  import { api, type Drive, type JunkView, type Move, type Preset, type Ram, type Run, type Settings } from "$lib/api";
  import { bytes, count, driveIcon, folderOf, nameIn, pathIcon } from "$lib/format";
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
  <svg class="ico" viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path {d} fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>
{/snippet}

{#snippet note(c: Card)}
  {#if said[c]}<p class="said" class:bad={said[c]!.bad} role="status">{said[c]!.text}</p>{/if}
{/snippet}

<div class="home">
  <section class="hello">
    <Pig size={104} play={tight ? "surprised" : "wink"} />
    <h1>{tight ? t("{drive} is almost full.", { drive: nameOf(tight) }) : t("Your PC has room to breathe.")}</h1>
    <div class="drives">
      {#each disks as d (d.mount)}
        {@const full = d.free / d.total < 0.1}
        <button class="drive" onclick={() => scan(d.mount)} title={t("See what takes up space")}>
          <Icon src={driveIcon(d.mount)} size={26} />
          <span class="what">
            <span class="line"><strong>{nameOf(d)}</strong><span class:warn={full}>{t("{size} free", { size: bytes(d.free) })}</span></span>
            <span class="bar" class:full><i style="width:{(1 - d.free / d.total) * 100}%"></i></span>
          </span>
        </button>
      {/each}
    </div>
  </section>

  <section class="cards">
    <article>
      <h2>{@render icon(CARD_ICON.cache)}{t("Clear cache")}</h2>
      <p class="figure num">{junk ? bytes(trash) : "…"}</p>
      <p>{t("Clears up space without deleting any important file.")}</p>
      {@render note("clean")}
      <div class="do">
        <button class="primary big" disabled={!trash || !!busy} onclick={clean}>{busy === "clean" ? t("Clearing…") : !junk ? t("Looking…") : trash ? t("Clear cache") : t("All clean")}</button>
        {#if spots.length}<button class="plain" onclick={() => (open = "clean")}>{t("What goes?")}</button>{/if}
      </div>
    </article>

    <article>
      <h2>{@render icon(CARD_ICON.smart)}{t("Smart clean")}</h2>
      {#if estimate}<p class="figure num"><small class="to">{t("about")}</small>{bytes(estimate)}</p>{:else}<p class="figure"><svg viewBox="0 0 24 24" width="36" height="36" aria-hidden="true"><path d="M10.500 4a6.500 6.500 0 1 0 0 13 6.500 6.500 0 0 0 0-13ZM15.500 15.500 21 21M8 10.500h5" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" /></svg></p>{/if}
      <p>{t("Shows you what else can go, one step at a time. You decide.")}</p>
      <div class="do"><button class="primary big" onclick={() => go("deep")}>{t("Start")}</button></div>
    </article>

    <article>
      <h2>{@render icon(CARD_ICON.ram)}{t("Free up RAM")}</h2>
      <p class="figure num">{ram ? `${Math.round((1 - ram.available / ram.total) * 100)}%` : "…"}<small>{t("in use")}</small></p>
      <p>{t("Makes your PC faster by closing apps you are not using.")}</p>
      {@render note("ram")}
      <div class="do">
        <button class="primary big" disabled={!running.length || !!busy} onclick={() => (open = "ram")}>{busy === "ram" ? t("Closing…") : !ram ? t("Looking…") : t("Free up {size}", { size: bytes(back) })}</button>
        <button class="plain" onclick={() => go("ram")}>{t("Gaming mode")}</button>
      </div>
    </article>

    <article>
      <h2>{@render icon(CARD_ICON.tidy)}{t("Tidy up files")}{#if settings?.autosort}<span class="auto">{t("automatic")}</span>{/if}</h2>
      <p class="figure num">{loose ? count(all.length) : "…"}<small>{t("loose files")}</small></p>
      <p>{t("Puts loose files from Downloads and the Desktop into folders: PDFs, Photos…")}</p>
      {@render note("sort")}
      <div class="do">
        <button class="primary big" disabled={!all.length || !!busy} onclick={startTidy}>
          {busy === "sort" ? t("Tidying…") : busy === "undo" ? t("Putting files back…") : !loose ? t("Looking…") : all.length ? t("Tidy up") : t("All tidy")}
        </button>
        {#if lastSort}<button disabled={!!busy} onclick={undo}>{t("Undo")}</button><button class="plain" onclick={() => openPath(wentTo(lastSort!.moves))}>{t("Where?")}</button>{/if}
      </div>
    </article>
  </section>

  <section class="more">
    {#each MORE as [id, name, icon]}
      <button onclick={() => go(id)}>
        <svg viewBox="0 0 24 24" width="20" height="20" aria-hidden="true"><path d={icon} fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>
        {t(name)}
      </button>
    {/each}
  </section>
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
  .home {
    flex: 1;
    min-height: 0;
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 16px;
    animation: arrive 0.22s ease-out;
  }
  .hello {
    display: grid;
    grid-template-columns: auto 1fr minmax(260px, 340px);
    align-items: center;
    gap: 20px;
    padding: 8px 4px 4px;
  }
  h1 {
    margin: 0;
    font-size: 30px;
    line-height: 1.15;
    font-weight: 500;
    letter-spacing: -0.03em;
  }
  h2 {
    display: flex;
    align-items: center;
    min-height: 20px;
    margin: 0;
    font-size: 15px;
    font-weight: 600;
  }
  p {
    margin: 0;
    color: var(--muted);
    line-height: 1.5;
  }
  .drives {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .drive {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 9px 12px;
    text-align: left;
    background: none;
    border-color: transparent;
  }
  .what {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 7px;
  }
  .line {
    display: flex;
    justify-content: space-between;
    gap: 10px;
    color: var(--muted);
  }
  .line strong {
    color: var(--ink);
    font-weight: 500;
  }
  .warn {
    color: var(--danger);
  }
  .bar {
    height: 6px;
    border-radius: 3px;
    background: var(--surface-3);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .bar.full i {
    background: var(--danger);
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 12px;
  }
  article {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-height: 250px;
    padding: 18px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 14px;
  }
  .ico {
    flex: none;
    box-sizing: content-box;
    padding: 7px;
    margin-right: 10px;
    border-radius: 9px;
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 14%, transparent);
  }
  h2 .auto {
    margin-left: auto;
  }
  .figure {
    font-size: 36px;
    line-height: 1;
    color: var(--ink);
    letter-spacing: -0.05em;
  }
  .figure small {
    margin-left: 8px;
    font: 400 13px/1 var(--sans);
    letter-spacing: 0;
    color: var(--muted);
  }
  .do {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    align-content: flex-start;
    gap: 8px 12px;
    min-height: 68px;
    margin-top: auto;
  }
  .plain {
    border: 0;
    background: none;
    color: var(--muted);
    padding: 4px;
    margin: -4px;
    font-size: 12px;
  }
  .plain:hover:not(:disabled) {
    background: none;
    color: var(--ink);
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
    font-size: 12px;
    font-weight: 400;
    color: var(--accent);
  }
  .figure .to {
    margin: 0 8px 0 0;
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
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .more button {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 16px;
    font-size: 14px;
    color: var(--muted);
    border-color: transparent;
    background: none;
    border-radius: var(--r-lg);
  }
  .more button:hover {
    color: var(--ink);
  }
  .more button:hover,
  .drive:hover {
    background: var(--surface) !important;
  }
  .more svg,
  .figure svg {
    flex: none;
    color: var(--accent);
  }
  @media (max-width: 1080px) {
    .hello {
      grid-template-columns: auto 1fr;
    }
    .drives {
      grid-column: 1 / -1;
    }
    .cards {
      grid-template-columns: 1fr 1fr;
    }
  }
</style>

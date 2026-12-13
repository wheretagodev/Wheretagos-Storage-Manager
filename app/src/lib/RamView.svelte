<script lang="ts">
  import { onMount } from "svelte";
  import { flip } from "svelte/animate";
  import { slide } from "svelte/transition";
  import { api, type Ram, type RamApp, type Startup } from "$lib/api";
  import { bytes, pathIcon } from "$lib/format";
  import { feedPig } from "$lib/meal.svelte";
  import { prefs, savePrefs, t } from "$lib/prefs.svelte";
  import Icon from "$lib/Icon.svelte";

  let tab = $state<"now" | "start">("now");
  let ram = $state<Ram | null>(null);
  let startups = $state<Startup[]>([]);
  let admin = $state(false);
  let message = $state("");
  let failed = $state(false);
  let closing = $state(new Set<string>());
  let switching = $state(false);

  const fail = (e: unknown) => ((failed = true), (message = String(e)));
  const say = (s: string) => ((failed = false), (message = s));

  async function load() {
    if (document.hidden) return;
    ram = await api.ram();
  }
  onMount(() => {
    load().catch(fail);
    api.startups().then((s) => (startups = s), fail);
    api.status().then((s) => (admin = s.admin));
    const timer = setInterval(() => !switching && load().catch(fail), 3000);
    return () => clearInterval(timer);
  });

  const used = $derived(ram ? ram.total - ram.available : 0);
  const open = $derived(ram?.apps.filter((a) => !a.locked) ?? []);
  const locked = $derived(ram?.apps.filter((a) => a.locked) ?? []);
  const lockedSize = $derived(locked.reduce((n, a) => n + a.bytes, 0));
  /** The user's list, or the app's own pick until they change it. */
  const list = $derived(prefs.gamingPicked || ram?.gaming.list.length ? (ram?.gaming.list ?? []) : open.filter((a) => a.suggested).map((a) => a.key));
  const playing = $derived(!!ram?.gaming.closed);
  const onList = $derived(open.filter((a) => list.includes(a.key)));
  const canFree = $derived(onList.reduce((n, a) => n + a.bytes, 0));
  /** On the list but not running now. */
  const asleep = $derived(list.filter((k) => !open.some((a) => a.key === k)));

  async function setList(next: string[]) {
    if (!ram) return;
    ram.gaming.list = next;
    prefs.gamingPicked = true;
    savePrefs();
    await api.gamingSet(next).catch(fail);
  }
  const toggle = (a: RamApp) => setList(list.includes(a.key) ? list.filter((k) => k !== a.key) : [...list, a.key]);

  async function close(a: RamApp) {
    closing = new Set(closing).add(a.key);
    try {
      const gone = await api.ramClose(a.key);
      say(gone ? t("{name} is closed.", { name: a.name }) : t("{name} stayed open. It may be asking you something, or it does not close on request.", { name: a.name }));
      if (gone) feedPig(a.bytes, t("of RAM back"), [pathIcon(a.exe)]);
      await load();
    } catch (e) {
      fail(e);
    }
    closing = new Set([...closing].filter((k) => k !== a.key));
  }

  async function gaming() {
    switching = true;
    message = "";
    // Not saved as the user's choice: tomorrow the pick may be another.
    if (!playing && !ram!.gaming.list.length) await api.gamingSet(list).catch(fail);
    const auto = !prefs.gamingPicked && !ram!.gaming.list.length;
    const icons = onList.map((a) => pathIcon(a.exe));
    try {
      const r = await api.gamingToggle().finally(() => auto && api.gamingSet([]));
      if (r.on) {
        say(
          t("Gaming mode is on: closed {n} apps.", { n: r.done.length }) + (r.stayed.length ? " " + t("Stayed open: {names}.", { names: r.stayed.join(", ") }) : ""),
        );
        feedPig(r.freed, t("of RAM back"), icons);
      } else say(r.done.length ? t("Gaming mode is off. Opened again: {names}.", { names: r.done.join(", ") }) : t("Gaming mode is off."));
      await load();
    } catch (e) {
      fail(e);
    }
    switching = false;
  }

  async function setStartup(s: Startup) {
    try {
      await api.startupSet(s.id, !s.on);
      s.on = !s.on;
    } catch (e) {
      fail(e);
    }
  }
  const base = (k: string) => k.slice(k.lastIndexOf("\\") + 1).replace(/\.exe$/, "");
</script>

<div class="view">
  <div class="view-head">
    <div>
      <h1>{t("Free up RAM")}</h1>
    </div>
  </div>

  <div class="top">
    <div class="card">
      <div class="nums">
        <span class="big num">{bytes(used)}</span>
        <span class="num dim">{t("of {total} in use", { total: bytes(ram?.total ?? 0) })}</span>
      </div>
      <div class="meter tall"><span style="width:{ram ? (used / ram.total) * 100 : 0}%"></span></div>
    </div>
    <div class="card game" class:playing>
      <div>
        <strong>{t(playing ? "Gaming mode is on" : "Gaming mode")}</strong>
        <small>
          {#if playing}{t("Switch it off to open {n} apps again.", { n: ram!.gaming.closed!.length })}
          {:else if !onList.length}{t("Tick the apps to close while you play.")}
          {:else}{t("Closes {n} apps and gets {size} back.", { n: onList.length, size: bytes(canFree) })}{/if}
        </small>
      </div>
      <button class:primary={!playing} disabled={switching || (!playing && !onList.length)} onclick={gaming}>
        {switching ? t("Working…") : playing ? t("Switch off") : t("Switch on")}
      </button>
    </div>
  </div>
  {#if message}<p class="msg" class:err={failed} role="status">{message}</p>{/if}

  <div class="chips" role="tablist">
    <button role="tab" aria-selected={tab === "now"} onclick={() => (tab = "now")}>{t("Running now")} <span class="num">{open.length}</span></button>
    <button role="tab" aria-selected={tab === "start"} onclick={() => (tab = "start")}>{t("Starts with Windows")} <span class="num">{startups.filter((s) => s.on).length}</span></button>
    {#if tab === "now" && asleep.length}
      <span class="asleep">{t("Also on your gaming list:")}</span>
      {#each asleep as k (k)}<button title={t("Remove from the list")} onclick={() => setList(list.filter((x) => x !== k))}>{base(k)} ✕</button>{/each}
    {/if}
  </div>

  <ul class="listbox">
    {#if tab === "now"}
      {#if !ram}<li class="empty">{t("Looking…")}</li>{/if}
      {#each open as a (a.key)}
        <li animate:flip={{ duration: 250 }} out:slide={{ duration: 200 }}>
          <div class="row" class:on={list.includes(a.key)}>
            <Icon src={pathIcon(a.exe)} size={22} />
            <span class="name" title={a.count === 1 ? t("1 process") : t("{n} processes", { n: a.count })}>{a.name}</span>
            <label class="pick"><input type="checkbox" checked={list.includes(a.key)} onchange={() => toggle(a)} />{t("Close when gaming")}</label>
            <span class="sz num">{bytes(a.bytes)}</span>
            <button disabled={closing.has(a.key) || switching} onclick={() => close(a)}>{closing.has(a.key) ? t("Closing…") : t("Close")}</button>
          </div>
        </li>
      {/each}
      {#if locked.length}
        <li>
          <details>
            <summary class="row">
              <span class="name">{t("Windows and services")}</span>
              <span class="sz num">{bytes(lockedSize)}</span>
            </summary>
            {#each locked as a (a.key)}
              <div class="row small"><span class="name">{a.name}</span><span class="sz num">{bytes(a.bytes)}</span></div>
            {/each}
          </details>
        </li>
      {/if}
    {:else}
      {#each startups as s (s.id)}
        <li>
          <label class="row" class:on={s.on}>
            <input type="checkbox" checked={s.on} disabled={s.admin && !admin} onchange={() => setStartup(s)} />
            <Icon src={pathIcon(s.exe)} size={22} />
            <span class="name" title={s.exe}>{s.name}</span>
            {#if s.admin && !admin}<span class="badge">{t("needs admin")}</span>{/if}
          </label>
        </li>
      {:else}
        <li class="empty">{t("Nothing starts with Windows.")}</li>
      {/each}
    {/if}
  </ul>
</div>

<style>
  .top {
    display: grid;
    grid-template-columns: 1fr 1.3fr;
    gap: 12px;
  }
  .card {
    padding: 14px 16px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-lg);
  }
  .nums {
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin-bottom: 12px;
  }
  .big {
    font-size: 26px;
    font-weight: 500;
  }
  .dim {
    font-size: 12px;
    color: var(--muted);
  }
  .tall {
    height: 10px;
    border-radius: 5px;
  }
  .game {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    transition:
      border-color 0.3s,
      box-shadow 0.3s;
  }
  .game strong {
    display: block;
    font-weight: 600;
    margin-bottom: 4px;
  }
  .game small {
    font-size: 12px;
    color: var(--muted);
  }
  .game button {
    padding: 12px 18px;
    white-space: nowrap;
  }
  .game.playing {
    border-color: var(--accent);
    animation: glow 2.4s ease-in-out infinite alternate;
  }
  @keyframes glow {
    to {
      box-shadow: 0 0 22px color-mix(in srgb, var(--accent) 40%, transparent);
    }
  }
  .pick {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
  }
  .asleep {
    font-size: 12px;
    color: var(--muted);
    margin-left: 8px;
  }
  summary {
    cursor: pointer;
    list-style: none;
  }
  .small {
    padding: 4px 10px 4px 26px;
  }
</style>

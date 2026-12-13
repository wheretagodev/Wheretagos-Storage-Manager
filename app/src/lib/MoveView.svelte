<script lang="ts">
  import { onMount } from "svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { api, type Drive, type Migration, type Movable, type MoveStatus } from "$lib/api";
  import { ago, bytes, driveIcon, ownerIcon, place } from "$lib/format";
  import { t } from "$lib/prefs.svelte";
  import Icon from "$lib/Icon.svelte";
  import StarLock from "$lib/StarLock.svelte";
  import { isKept, isLocked, keptLast } from "$lib/keep.svelte";

  let { drives, scanned }: { drives: Drive[]; scanned: string } = $props();

  let target = $state(0.85);
  let list = $state<Movable[] | null>(null);
  let history = $state<Migration[]>([]);
  let st = $state<MoveStatus | null>(null);
  let message = $state("");
  let failed = $state(false);
  let confirmFinish = $state<string | null>(null);
  let timer: ReturnType<typeof setInterval> | undefined;

  const here = $derived(scanned.slice(0, 2).toUpperCase());
  const others = $derived(drives.filter((d) => !d.mount.toUpperCase().startsWith(here) && !d.removable && !d.cloud).sort((a, b) => b.free - a.free));
  let dest = $state("");
  $effect(() => {
    if (!dest && others.length) dest = others[0].mount;
  });
  const folder = $derived(dest ? dest.replace(/\\?$/, "\\") + "Apps" : "");

  async function load() {
    list = await api.movable(target);
    history = await api.migrations();
  }
  $effect(() => {
    target;
    load().catch((e) => ((failed = true), (message = String(e))));
  });

  onMount(() => {
    poll();
    return () => clearInterval(timer);
  });

  async function poll() {
    st = await api.migrateStatus();
    if (st.running) {
      timer ??= setInterval(poll, 400);
      return;
    }
    clearInterval(timer);
    timer = undefined;
    if (st.done) {
      if ("Ok" in st.done) {
        failed = false;
        message = t("{name} now lives in {to}. Press Try it below: if it works, let go of the old copy.", { name: st.done.Ok.name, to: place(st.done.Ok.to) });
      } else {
        failed = true;
        message = st.done.Err;
      }
      history = await api.migrations();
    }
  }

  let moving = $state<Movable | null>(null);
  async function move(m: Movable) {
    message = "";
    if (m.source === "steam" && !confirm(t("Move {name} to the Steam library on {drive}? Steam closes while it moves and opens again after.", { name: m.name, drive: dest }))) return;
    moving = m;
    try {
      await api.migrateStart(m.owner, folder);
      timer = setInterval(poll, 400);
      poll();
    } catch (e) {
      failed = true;
      message = String(e);
    }
  }

  let tried = $state(new Set<string>());
  async function tryIt(m: Migration) {
    try {
      await api.migrateTry(m.id);
      failed = false;
      message = t("Starting {name} from its new place…", { name: m.name });
    } catch (e) {
      failed = true;
      message = String(e);
    }
    tried = new Set(tried).add(m.id);
  }

  async function act(fn: () => Promise<Migration>) {
    try {
      const m = await fn();
      failed = false;
      message = m.state === "done" ? t("Old copy of {name} deleted.", { name: m.name }) : t("{name} is back where it was.", { name: m.name });
      confirmFinish = null;
      await load();
    } catch (e) {
      failed = true;
      message = String(e);
    }
  }

  /** Movable first, then what is better left alone, then what the user keeps. */
  const rows = $derived(list ? keptLast([...list.filter((m) => !m.blocked), ...list.filter((m) => m.blocked)], (m) => m.root) : null);

  const part = $derived(st?.total ? st.copied / st.total : 0);
  const driveOf = $derived(drives.find((d) => d.mount.toUpperCase().startsWith(here)));
</script>

<div class="view">
  <div class="view-head">
    <div>
      <h1>{t("Move apps")}</h1>
      <p class="lead">
        {t("Your shortcuts keep working, and the old copy stays until you say it works.")}
      </p>
    </div>
  </div>

  <div class="panel-bar">
    {#if driveOf}
      <span class="num muted">{here} {bytes(driveOf.free)} {t("free of")} {bytes(driveOf.total)}</span>
    {/if}
    <label class="inline">
      {t("Aim for")}
      <select bind:value={target} title={t("The app suggests enough to move until the drive is this full.")}>
        {#each [0.7, 0.8, 0.85, 0.9] as v}<option value={v}>{t("{p}% full", { p: v * 100 })}</option>{/each}
      </select>
    </label>
    <span class="grow"></span>
    <label class="inline">
      {t("Move to")}
      <select bind:value={dest}>
        {#each others as d}<option value={d.mount}>{d.mount.replace(/\\$/, "")} {d.label} · {bytes(d.free)} {t("free")}</option>{/each}
      </select>
    </label>
  </div>

  {#if st?.running}
    <div class="panel-bar">
      <span>{st.total ? t("Copying {name}…", { name: st.name }) : t("Getting {name} ready…", { name: st.name })}</span>
      <Icon src={driveIcon(here + "\\")} size={24} />
      <div class="road" role="meter" aria-valuenow={Math.round(part * 100)} aria-valuemin={0} aria-valuemax={100} aria-label={t("Copied")}>
        <span class="done" style="width:{part * 100}%"></span>
        <span class="rider" style="left:{part * 100}%">{#if moving}<Icon src={ownerIcon({ root: moving.root, name: moving.name })} size={28} />{/if}</span>
      </div>
      <Icon src={driveIcon(dest)} size={24} />
      <span class="num muted">{bytes(st.copied)} / {bytes(st.total)}</span>
      <button onclick={() => api.migrateCancel()}>{t("Cancel")}</button>
    </div>
  {/if}
  {#if message}<p class="msg" class:err={failed} role="status">{message}</p>{/if}

  {#if history.some((m) => m.state === "linked")}
    <ul class="listbox fixed">
      {#each history.filter((m) => m.state === "linked") as m (m.id)}
        <li class="row">
          <span class="name">
            {m.name}
            <small title="{m.from} → {m.to}">{t("Now in {place}", { place: place(m.to) })} · {ago(m.at)}</small>
            <small class="faint" title={m.old}>{t("The old copy ({size}) is still here, just in case.", { size: bytes(m.size) })}</small>
          </span>
          <button onclick={() => act(() => api.migrateRollback(m.id))}>{t("Undo the move")}</button>
          <button class:primary={!tried.has(m.id)} onclick={() => tryIt(m)}>{t("Try it")}</button>
          {#if confirmFinish === m.id}
            <button class="danger" onclick={() => act(() => api.migrateFinish(m.id))}>{t("Delete old copy for good")}</button>
          {:else}
            <button class:primary={tried.has(m.id)} onclick={() => (confirmFinish = m.id)}>{t("It works")}</button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  <ul class="listbox">
    {#if !rows}
      <li class="empty">{t("Looking…")}</li>
    {:else}
      {#each rows as m (m.owner)}
        <li class="row" class:on={m.suggested && !isKept(m.root)} class:kept={isKept(m.root) || m.blocked}>
          <Icon src={ownerIcon({ root: m.root, name: m.name })} size={22} />
          <span class="name">
            {m.name}
            <small>{t("used {when}", { when: ago(m.lastUsed) })}</small>
            {#if m.blocked}<small>{t("Better left where it is. {why}", { why: t(m.blocked) })}</small>{:else}<small class="faint" title={m.root}>{place(m.root)}</small>{/if}
          </span>
          {#if m.suggested && !isKept(m.root)}<span class="badge high">{t("suggested")}</span>{/if}
          <span class="sz num">{bytes(m.size)}</span>
          {#if m.launcher}
            <button
              title={t("In the launcher: the game's settings, then Installed files / Manage, then Move.")}
              onclick={() => openUrl("com.epicgames.launcher://store")}
            >
              {t("Move in Epic")}
            </button>
          {:else if !m.blocked}
            <button disabled={!dest || st?.running || isLocked(m.root)} onclick={() => move(m)}>{t("Move")}</button>
          {/if}
          <StarLock path={m.root} />
        </li>
      {:else}
        <li class="empty">{t("No installed apps in this scan. Scan a drive to see what can move.")}</li>
      {/each}
    {/if}
  </ul>
</div>

<style>
  .inline {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--muted);
    white-space: nowrap;
  }
  .muted {
    color: var(--muted);
    font-size: 12px;
  }
  /* The app's icon rides from one drive to the other. */
  .road {
    position: relative;
    flex: 1;
    height: 4px;
    margin: 18px 14px;
    border-radius: 2px;
    background: var(--surface-3);
  }
  .done {
    display: block;
    height: 100%;
    border-radius: 2px;
    background: var(--accent);
    transition: width 0.4s linear;
  }
  .rider {
    position: absolute;
    top: -12px;
    margin-left: -14px;
    transition: left 0.4s linear;
    animation: hop 0.5s ease-in-out infinite alternate;
  }
  @keyframes hop {
    to {
      transform: translateY(-4px) rotate(4deg);
    }
  }
  .fixed {
    flex: none;
    min-height: 0;
  }
</style>

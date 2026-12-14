<script lang="ts">
  import { onMount } from "svelte";
  import { openPath, openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
  import { api, type Cloud, type CloudItem, type Upload } from "$lib/api";
  import { ago, bytes, count, pathIcon } from "$lib/format";
  import { dragPick, withKeys } from "$lib/dragpick";
  import { byDefault, CLOUD_LABEL } from "$lib/cloud";
  import CloudIcon from "$lib/CloudIcon.svelte";
  import { isKept, isLocked } from "$lib/keep.svelte";
  import StarLock from "$lib/StarLock.svelte";
  import Pig from "$lib/Pig.svelte";
  import Sort from "$lib/Sort.svelte";
  import { feedPig } from "$lib/meal.svelte";
  import { prefs, savePrefs, t } from "$lib/prefs.svelte";
  import Icon from "$lib/Icon.svelte";

  /** The folder shown, kept by the page so the mouse's back button works here too. */
  let { dir = $bindable(""), onmenu }: { dir?: string; onmenu: (e: MouseEvent, path: string, isFolder: boolean) => void } = $props();
  let picked = $state(new Set<string>());
  let confirming = $state(false);
  let sorting = $state(false);
  /** Bytes and files per cloud folder, once measured. */
  let used = $state<Record<string, [number, number]>>({});

  let clouds = $state<Cloud[] | null>(null);
  let uploads = $state<Upload[]>([]);
  let items = $state<CloudItem[] | null>(null);
  let message = $state("");
  let failed = $state(false);
  const fail = (e: unknown) => ((failed = true), (message = String(e)));

  async function load() {
    const s = await api.cloud();
    for (const u of s.uploads)
      if (u.state === "done" && uploads.some((o) => o.id === u.id && o.state !== "done"))
        feedPig(u.size, t(u.copied ? "in the cloud, original in the Recycle Bin" : "in the cloud, space freed"), [pathIcon(u.name)]);
    // Only when something changed: this runs every few seconds.
    const next = byDefault(s.clouds);
    if (JSON.stringify(next) !== JSON.stringify(clouds)) clouds = next;
    for (const c of next) if (!used[c.root]) ((used[c.root] = [0, 0]), api.cloudUsed(c.root).then((u) => (used[c.root] = u), fail));
    uploads = s.uploads;
    if (!dir && next.length) dir = next[0].root;
  }
  onMount(() => {
    load().catch(fail);
    const timer = setInterval(() => load().catch(fail), 3000);
    return () => clearInterval(timer);
  });

  $effect(() => {
    if (dir) list(dir);
    picked = new Set();
    confirming = false;
  });
  async function list(d: string) {
    items = null;
    try {
      const l = await api.cloudList(d);
      if (d === dir) items = l;
    } catch (e) {
      fail(e);
    }
  }

  const here = $derived(clouds?.find((c) => dir === c.root || dir.startsWith(c.root + "\\")));
  const crumbs = $derived.by(() => {
    if (!here) return [];
    const rest = dir.slice(here.root.length).split("\\").filter(Boolean);
    return [{ name: CLOUD_LABEL[here.provider], path: here.root }, ...rest.map((name, i) => ({ name, path: [here.root, ...rest.slice(0, i + 1)].join("\\") }))];
  });

  async function keep(i: CloudItem, local: boolean) {
    try {
      await api.cloudKeep(i.path, local);
      failed = false;
      message = local ? t("{name} is downloading to this PC.", { name: i.name }) : t("OneDrive frees the space of {name} as soon as it is uploaded.", { name: i.name });
      setTimeout(() => list(dir), 2500);
    } catch (e) {
      fail(e);
    }
  }

  const pick = (keys: string[], on: boolean) => ((picked = withKeys(picked, keys, on)), (confirming = false));
  async function remove() {
    const paths = [...picked];
    confirming = false;
    try {
      await api.cloudDelete(paths);
      failed = false;
      message = t("Deleted {n} items. {cloud} keeps them in its own bin for about 30 days.", { n: paths.length, cloud: CLOUD_LABEL[here!.provider] });
      picked = new Set();
      delete used[here!.root]; // measured again with the next refresh
    } catch (e) {
      fail(e);
    }
    list(dir);
  }

  const PLANS = { google: [15, 100, 200, 2048, 5120, 10240, 20480, 30720], onedrive: [5, 100, 1024, 6144] };
  const MANAGE = { google: "https://one.google.com/storage", onedrive: "https://onedrive.live.com/?v=managestorage" };
  const gb = (g: number) => (g >= 1024 ? `${g / 1024} TB` : `${g} GB`);
  /** The cloud whose plan is being picked. */
  let choosing = $state<Cloud["provider"] | null>(null);
  /** Plan size and what is used of it: what the cloud's own app says, else the user's pick and our own count. */
  const planOf = (c: Cloud) => (c.quota?.used != null ? c.quota.total : prefs.cloudPlan[c.provider] ? prefs.cloudPlan[c.provider]! * 2 ** 30 : (c.quota?.total ?? 0));
  const usedOf = (c: Cloud) => c.quota?.used ?? (used[c.root]?.[1] ? used[c.root][0] : null);
  function setPlan(provider: Cloud["provider"], gb: number) {
    prefs.cloudPlan = { ...prefs.cloudPlan, [provider]: gb };
    savePrefs();
    choosing = null;
  }
  function favourite(c: Cloud) {
    prefs.cloud = c.provider;
    savePrefs();
    clouds = byDefault(clouds!);
  }

  const STATE: Record<Upload["state"], string> = { copying: "Copying to the cloud folder…", uploading: "Uploading… the space is freed when it is done", done: "In the cloud", failed: "Stopped" };
</script>

<div class="view">
  <div class="view-head">
    <div>
      <h1>{t("Cloud")}</h1>
    </div>
  </div>

  {#if clouds && !clouds.length}
    <div class="listbox empty">{t("No cloud app found. Install OneDrive or Google Drive for desktop, sign in, and come back.")}</div>
  {:else}
    <div class="clouds">
      {#each clouds ?? [] as c (c.root)}
        {@const u = usedOf(c)}
        {@const plan = planOf(c)}
        <article class:on={here?.root === c.root}>
          <button class="who" onclick={() => ((dir = c.root), (sorting = false))}>
            <CloudIcon provider={c.provider} size={30} />
            <span>
              <strong>{CLOUD_LABEL[c.provider]}</strong>
              <small>{u === null ? t("Measuring…") : plan ? t("{a} of {b} used", { a: bytes(u), b: bytes(plan) }) : t("{a} used", { a: bytes(u) })}</small>
            </span>
          </button>
          <button class="fav" class:on={prefs.cloud === c.provider} aria-pressed={prefs.cloud === c.provider} onclick={() => favourite(c)} title={t("Offer this one first")} aria-label={t("Offer this one first")}>
            <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M12 3.6l2.600 5.300 5.800.85-4.200 4.100 1 5.800L12 16.900l-5.200 2.750 1-5.800-4.200-4.100 5.800-.85Z" fill={prefs.cloud === c.provider ? "currentColor" : "none"} stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" /></svg>
          </button>
          {#if plan}<div class="meter"><span style="width:{Math.min(100, ((u ?? 0) / plan) * 100)}%"></span></div>{/if}
          <div class="plan">
            {#if c.quota?.used == null}
              <button class="link" aria-expanded={choosing === c.provider} onclick={() => (choosing = choosing === c.provider ? null : c.provider)}>{t(plan ? "Change plan size" : "Set plan size")}</button>
            {/if}
            <button class="link" onclick={() => openUrl(MANAGE[c.provider])} title={t("Opens the website, where mail and photos count too.")}>{t("See it online")}</button>
          </div>
          {#if choosing === c.provider}
            <div class="chips sizes">
              {#each PLANS[c.provider] as g}<button aria-pressed={plan === g * 2 ** 30} onclick={() => setPlan(c.provider, g)}>{gb(g)}</button>{/each}
            </div>
          {/if}
        </article>
      {/each}
    </div>

    {#if uploads.length}
      <ul class="listbox fixed">
        {#each uploads.slice(0, 20) as u (u.id)}
          {@const busy = u.state === "copying" || u.state === "uploading"}
          <li class="row">
            <Icon src={pathIcon(u.name)} size={20} />
            <span class="name">
              {u.name}
              <small class:bad={u.state === "failed"}>{t(STATE[u.state])}{u.error ? ": " + u.error : ""} · {CLOUD_LABEL[u.provider]} · {ago(u.at)}</small>
            </span>
            {#if busy}<span class="up" aria-hidden="true"><i></i><i></i><i></i></span>{/if}
            <span class="sz num">{bytes(u.size)}</span>
            {#if u.to}<button onclick={() => revealItemInDir(u.to)}>{t("Show in Explorer")}</button>{/if}
          </li>
        {/each}
      </ul>
      {#if uploads.some((u) => u.state === "done" || u.state === "failed")}
        <button class="clear" onclick={() => api.cloudClear().then(load, fail)}>{t("Clear finished")}</button>
      {/if}
    {/if}
    {#if message}<p class="msg" class:err={failed} role="status">{message}</p>{/if}

    <div class="panel-bar">
      {#if here}<CloudIcon provider={here.provider} />{/if}
      <nav class="crumbs grow" aria-label={t("Location")}>
        {#each crumbs as c, i}
          {#if i}<span aria-hidden="true">/</span>{/if}
          <button disabled={i === crumbs.length - 1} onclick={() => (dir = c.path)}>{c.name}</button>
        {/each}
      </nav>
      {#if confirming}
        <span class="ask">{t("This deletes them in the cloud too, on all your devices.")}</span>
        <button onclick={() => (confirming = false)}>{t("Cancel")}</button>
        <button class="danger" onclick={remove}>{t("Yes, delete {n}", { n: picked.size })}</button>
      {:else}
        {#if picked.size && !sorting}<button onclick={() => (confirming = true)}>{t("Delete {n}", { n: picked.size })}</button>{/if}
        {#if here}<button aria-pressed={sorting} class:primary={!sorting} onclick={() => (sorting = !sorting)}>{sorting ? t("Back to my files") : t("Sort this cloud")}</button>{/if}
        {#if dir}<button onclick={() => openPath(dir)}>{t("Open folder")}</button>{/if}
      {/if}
    </div>

    {#if sorting && here}
      {#key here.root}<Sort {onmenu} cloud={here.root} />{/key}
    {:else}
    <ul class="listbox" use:dragPick={{ has: (k) => picked.has(k), set: pick }}>
      {#if !items}<li class="empty">{t("Looking…")}</li>{/if}
      {#each [...(items ?? []).filter((i) => !isKept(i.path)), ...(items ?? []).filter((i) => isKept(i.path))] as i (i.path)}
        <li
          class="row"
          class:on={picked.has(i.path)}
          class:kept={isKept(i.path)}
          data-pick={isKept(i.path) ? undefined : i.path}
          data-file={i.isDir || i.cloudOnly ? undefined : i.path}
          oncontextmenu={(e) => {
            e.preventDefault();
            onmenu(e, i.path, i.isDir);
          }}
        >
          <input type="checkbox" checked={picked.has(i.path)} disabled={isLocked(i.path)} onchange={(e) => pick([i.path], e.currentTarget.checked)} aria-label={t("Pick {name}", { name: i.name })} />
          {#if i.isDir}
            <button class="open" onclick={() => (dir = i.path)}>
              <Icon src={pathIcon(i.path, true)} size={20} />
              <span class="name">{i.name}</span>
            </button>
          {:else}
            <Icon src={pathIcon("x." + (i.name.split(".").pop() ?? ""))} size={20} />
            <span class="name">{i.name}<small>{t("changed {when}", { when: ago(i.modified) })}</small></span>
          {/if}
          {#if here?.provider === "onedrive" && !i.isDir}
            <span class="badge" class:high={!i.cloudOnly}>{i.cloudOnly ? t("only in the cloud") : t("on this PC")}</span>
            {#if i.cloudOnly}
              <button onclick={() => keep(i, true)}>{t("Download")}</button>
            {:else}
              <button onclick={() => keep(i, false)}>{t("Free up space")}</button>
            {/if}
          {/if}
          {#if !i.isDir}<span class="sz num">{bytes(i.size)}</span>{/if}
          <StarLock path={i.path} onkeep={() => pick([i.path], false)} />
        </li>
      {:else}
        {#if items}<li class="empty"><div class="none"><Pig size={72} play="sleep" />{t("This folder is empty.")}</div></li>{/if}
      {/each}
    </ul>
    {/if}
  {/if}
</div>

<style>
  .clouds {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
    gap: 12px;
  }
  article {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 10px;
    padding: 12px 14px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-lg);
  }
  article.on {
    border-color: var(--line-strong);
  }
  article .meter,
  .sizes,
  .plan {
    grid-column: 1 / -1;
  }
  .sizes button[aria-pressed="true"] {
    background: var(--surface-3);
    color: var(--ink);
  }
  .who {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 2px;
    border: 0;
    background: none !important;
    text-align: left;
  }
  .who strong {
    display: block;
    font-size: 15px;
    font-weight: 600;
    line-height: 1.3;
  }
  .who small {
    font: 400 12px/1.4 var(--sans);
    color: var(--muted);
  }
  .fav {
    align-self: start;
    display: grid;
    padding: 6px;
    border: 0;
    background: none;
    color: var(--faint);
  }
  .fav.on {
    color: var(--accent);
  }
  .plan {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    color: var(--muted);
  }
  .link {
    border: 0;
    background: none;
    color: var(--muted);
    font-size: 12px;
  }
  .ask {
    font-size: 12px;
    color: var(--danger);
  }
  .none {
    display: grid;
    place-items: center;
    gap: 10px;
  }
  .fixed {
    flex: 0 1 auto;
    min-height: 0;
    max-height: 34%;
  }
  .clear {
    align-self: flex-end;
  }
  .bad {
    color: var(--danger) !important;
  }
  .crumbs {
    display: flex;
    align-items: center;
    min-width: 0;
    overflow: hidden;
  }
  .crumbs button {
    border: 0;
    background: none;
    padding: 6px;
    color: var(--muted);
    white-space: nowrap;
  }
  .crumbs button:disabled {
    opacity: 1;
    color: var(--ink);
  }
  .open {
    display: flex;
    align-items: center;
    gap: 12px;
    flex: 1;
    min-width: 0;
    padding: 4px 0;
    border: 0;
    background: none !important;
    text-align: left;
    font-weight: 400;
  }
  .open:hover .name {
    color: var(--accent);
  }
  /* Three dots rising towards the cloud. */
  .up {
    display: flex;
    gap: 4px;
  }
  .up i {
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--accent);
    animation: rise 1.1s ease-in-out infinite;
  }
  .up i:nth-child(2) {
    animation-delay: 0.18s;
  }
  .up i:nth-child(3) {
    animation-delay: 0.36s;
  }
  @keyframes rise {
    0% {
      transform: translateY(7px);
      opacity: 0;
    }
    50% {
      opacity: 1;
    }
    100% {
      transform: translateY(-7px);
      opacity: 0;
    }
  }
</style>

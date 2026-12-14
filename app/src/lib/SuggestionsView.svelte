<script lang="ts">
  import { api, type Suggestion } from "$lib/api";
  import { untrack } from "svelte";
  import { slide } from "svelte/transition";
  import { bytes, count, ownerIcon, pathIcon, place, reason } from "$lib/format";
  import { dragPick, withKeys } from "$lib/dragpick";
  import { feedPig } from "$lib/meal.svelte";
  import CloudButton from "$lib/CloudButton.svelte";
  import { prefs, t } from "$lib/prefs.svelte";
  import Icon from "$lib/Icon.svelte";
  import Select from "$lib/Select.svelte";
  import StarLock from "$lib/StarLock.svelte";
  import { isKept, isLocked, keptLast } from "$lib/keep.svelte";

  let { onmenu, only = "all" }: { onmenu: (e: MouseEvent, path: string, isFolder: boolean) => void; only?: "all" | "apps" } = $props();

  const GROUPS = [
    ["all", "All"],
    ["apps", "Apps & games"],
    ["video", "Videos"],
    ["installer", "Installers"],
    ["archive", "Archives"],
    ["image", "Disk images"],
    ["program", "Programs"],
    ["file", "Large files"],
  ] as const;
  const LABELS: Record<Suggestion["category"], string> = {
    game: "Game",
    app: "App",
    video: "Video",
    installer: "Installer",
    archive: "Archive",
    image: "Disk image",
    program: "Unregistered program",
    file: "Large file",
  };

  let list = $state<Suggestion[]>([]);
  let group = $state<(typeof GROUPS)[number][0]>(untrack(() => only));
  let picked = $state(new Set<string>());
  let confirming = $state(false);
  let busy = $state(false);
  let message = $state("");
  let failed = $state(false);
  let loaded = $state(false);

  $effect(() => {
    const days = prefs.unusedOnly ? Math.round(prefs.staleMonths * 30.4) : 0;
    api
      .suggestions(days)
      .then((l) => ((list = l), (picked = new Set()), (loaded = true)))
      .catch((e) => ((failed = true), (message = String(e))));
  });

  const isApp = (s: Suggestion) => s.owner !== null;
  const inGroup = (s: Suggestion, g: string) => g === "all" || (g === "apps" ? isApp(s) : s.category === g);
  let order = $state<"best" | "size" | "old">("best");
  const shown = $derived.by(() => {
    const l = list.filter((s) => inGroup(s, group));
    if (order === "size") l.sort((a, b) => b.size - a.size);
    if (order === "old") l.sort((a, b) => a.lastUsed - b.lastUsed);
    return keptLast(l, (s) => s.path);
  });
  const files = $derived(shown.filter((s) => !isApp(s) && !isKept(s.path)));
  const pickedSize = $derived(list.filter((s) => picked.has(s.path)).reduce((n, s) => n + s.size, 0));
  const total = $derived(list.reduce((n, s) => n + s.size, 0));

  function pick(paths: string[], on: boolean) {
    picked = withKeys(picked, paths, on);
    confirming = false;
  }

  function toggleAll() {
    pick(files.map((s) => s.path), !files.every((s) => picked.has(s.path)));
  }

  async function recycle() {
    busy = true;
    const paths = [...picked];
    try {
      await api.recycle(paths);
      feedPig(pickedSize, t("in the Recycle Bin"), paths.map((p) => pathIcon(p)));
      list = list.filter((s) => !picked.has(s.path));
      failed = false;
      message = t("Moved {n} items ({size}) to the Recycle Bin. The space comes back when you empty it.", { n: count(paths.length), size: bytes(pickedSize) });
      picked = new Set();
    } catch (e) {
      failed = true;
      message = String(e);
    }
    busy = false;
    confirming = false;
  }

  async function uninstall(s: Suggestion) {
    try {
      await api.uninstall(s.owner!);
      failed = false;
      message = t("Started the uninstaller for {name}. Scan again when it is done.", { name: s.name });
    } catch (e) {
      failed = true;
      message = String(e);
    }
  }
</script>

<div class="chips" role="tablist">
  {#each GROUPS as [id, label]}
    {@const n = list.filter((s) => inGroup(s, id)).length}
    {#if n > 0 || id === "all" || id === group}
      <button role="tab" aria-selected={group === id} onclick={() => (group = id)}>
        {t(label)} <span class="num muted">{n}</span>
      </button>
    {/if}
  {/each}
  <span class="order"><Select bind:value={order} label={t("Order")} options={[["best", t("Best first")], ["size", t("Largest first")], ["old", t("Longest unused first")]]} /></span>
  <span class="num muted">{t(prefs.unusedOnly ? "{size} could be freed" : "{size} in total", { size: bytes(total) })}</span>
</div>

<div class="panel-bar">
  <label class="check">
    <input type="checkbox" checked={files.length > 0 && files.every((s) => picked.has(s.path))} disabled={!files.length} onchange={toggleAll} />
    {t("Select all files")}
  </label>
  <span class="grow num">{t("{n} picked", { n: count(picked.size) })} · {bytes(pickedSize)}</span>
  <CloudButton paths={[...picked]} ondone={() => (picked = new Set())} />
  {#if confirming}
    <button onclick={() => (confirming = false)}>{t("Cancel")}</button>
    <button class="danger" disabled={busy} onclick={recycle}>{t("Yes, recycle {size}", { size: bytes(pickedSize) })}</button>
  {:else}
    <button class="primary" disabled={!picked.size || busy} onclick={() => (confirming = true)}>{t("Move to Recycle Bin")}</button>
  {/if}
</div>
{#if message}<p class="msg" class:err={failed} role="status">{message}</p>{/if}

<ul class="listbox" use:dragPick={{ has: (k) => picked.has(k), set: pick }}>
  {#each shown as s (s.path)}
    <li out:slide={{ duration: busy ? 220 : 0 }}>
      <div
        class="row"
        class:on={picked.has(s.path)}
        class:kept={isKept(s.path)}
        data-pick={isApp(s) || isKept(s.path) ? undefined : s.path}
        data-file={s.isDir ? undefined : s.path}
        role="presentation"
        oncontextmenu={(e) => {
          e.preventDefault();
          onmenu(e, s.path, s.isDir);
        }}
      >
        {#if isApp(s)}
          <span class="box" aria-hidden="true"></span>
        {:else}
          <input type="checkbox" checked={picked.has(s.path)} disabled={isLocked(s.path)} onchange={(e) => pick([s.path], e.currentTarget.checked)} aria-label={t("Pick {name}", { name: s.name })} />
        {/if}
        <Icon src={isApp(s) ? ownerIcon({ root: s.path, name: s.name }) : pathIcon(s.path, s.isDir)} size={22} />
        <span class="name">
          {s.name}
          <small>{t(LABELS[s.category])} · {reason(s.reason)}</small>
          <small class="faint" title={s.path}>{place(s.path)}</small>
        </span>
        <span class="sz num">{bytes(s.size)}</span>
        {#if isApp(s)}
          {#if s.canUninstall}
            <button disabled={isLocked(s.path)} onclick={() => uninstall(s)}>{t("Uninstall")}</button>
          {:else}
            <span class="hint">{t("Remove it in its launcher")}</span>
          {/if}
        {/if}
        <StarLock path={s.path} onkeep={() => pick([s.path], false)} />
      </div>
    </li>
  {:else}
    <li class="empty">{!loaded ? t("Looking…") : prefs.unusedOnly ? t("Nothing unused for {n} months in this scan.", { n: prefs.staleMonths }) : t("Nothing big in this scan.")}</li>
  {/each}
</ul>

<style>
  .order {
    margin-left: auto;
  }
  .muted {
    color: var(--muted);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
  }
  .box {
    width: 16px;
    flex: none;
  }
  .hint {
    font-size: 11px;
    color: var(--faint);
    white-space: nowrap;
  }
</style>

<script lang="ts">
  import { onMount } from "svelte";
  import { slide } from "svelte/transition";
  import { api, type Junk, type Suggestion } from "$lib/api";
  import { bytes, count, ownerIcon, pathIcon, reason } from "$lib/format";
  import { dragPick, withKeys } from "$lib/dragpick";
  import { feedPig } from "$lib/meal.svelte";
  import { prefs, t } from "$lib/prefs.svelte";
  import Icon from "$lib/Icon.svelte";
  import StarLock from "$lib/StarLock.svelte";
  import { isKept, isLocked, keptLast } from "$lib/keep.svelte";

  let { onmenu }: { onmenu: (e: MouseEvent, path: string, isFolder: boolean) => void } = $props();

  let junk = $state<Junk[] | null>(null);
  let found = $state<Suggestion[] | null>(null);
  let picked = $state(new Set<string>());
  let confirming = $state(false);
  let busy = $state(false);
  let message = $state("");
  let failed = $state(false);

  interface Item {
    key: string;
    name: string;
    why: string;
    size: number;
    icon: string | null;
    junk?: Junk;
    file?: Suggestion;
    app?: Suggestion;
  }

  const fromFound = (s: Suggestion): Item => ({
    key: s.path,
    name: s.name,
    why: reason(s.reason),
    size: s.size,
    icon: s.owner !== null ? ownerIcon({ root: s.path, name: s.name }) : pathIcon(s.path, s.isDir),
    ...(s.owner !== null ? { app: s } : { file: s }),
  });
  const bySize = (a: Item, b: Item) => b.size - a.size;
  /** The ten biggest, then everything the user keeps. */
  const top = (l: Item[]) => {
    l.sort(bySize);
    return [...l.filter((i) => !isKept(i.key)).slice(0, 10), ...l.filter((i) => isKept(i.key))];
  };
  const MIN = 10 << 20;

  /** Safe to remove without thinking: caches rebuild themselves, old installers were already used. */
  const safe = $derived(
    keptLast([
      ...(junk ?? []).map((j): Item => ({ key: `junk:${j.id}`, name: t(j.label), why: t(j.note), size: j.size, icon: null, junk: j })),
      ...(found ?? []).filter((s) => s.category === "installer").map(fromFound),
    ]
      .filter((i) => i.size >= MIN)
      .sort(bySize), (i) => i.key),
  );
  const apps = $derived(top((found ?? []).filter((s) => s.owner !== null).map(fromFound)));
  const yours = $derived(top((found ?? []).filter((s) => s.owner === null && s.category !== "installer").map(fromFound)));
  const all = $derived([...safe, ...yours]);
  const pickedItems = $derived(all.filter((i) => picked.has(i.key)));
  const pickedSize = $derived(pickedItems.reduce((n, i) => n + i.size, 0));

  async function load() {
    const fail = (e: unknown) => ((failed = true), (message = String(e)));
    const days = Math.round(prefs.staleMonths * 30.4);
    // The caches take longer to measure: show the rest first.
    await Promise.all([
      api.suggestions(days).then((l) => {
        found = l;
        picked = withKeys(picked, l.filter((s) => s.category === "installer" && !isKept(s.path)).map((s) => s.path), true);
      }, fail),
      api.junk().then((j) => {
        junk = j.spots.filter((s) => !s.admin || j.admin);
        picked = withKeys(picked, junk.map((s) => `junk:${s.id}`), true);
      }, fail),
    ]);
  }
  onMount(() => void load());

  async function clean() {
    busy = true;
    confirming = false;
    const items = pickedItems;
    let freed = 0;
    let binned = 0;
    try {
      const ids = items.flatMap((i) => (i.junk ? [i.junk.id] : []));
      if (ids.length) {
        freed = (await api.junkClean(ids)).freed;
        junk = junk!.filter((j) => !ids.includes(j.id));
      }
      const paths = items.flatMap((i) => (i.file ? [i.key] : []));
      if (paths.length) {
        await api.recycle(paths);
        binned = items.reduce((n, i) => (i.file ? n + i.size : n), 0);
        found = found!.filter((s) => !paths.includes(s.path));
      }
      failed = false;
      message = t("Freed {a} now. {b} more is in the Recycle Bin: empty it to get that space back.", { a: bytes(freed), b: bytes(binned) });
    } catch (e) {
      failed = true;
      message = String(e);
    }
    feedPig(freed + binned, t("cleaned up"), items.map((i) => i.icon));
    picked = new Set([...picked].filter((k) => all.some((i) => i.key === k)));
    busy = false;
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

{#snippet row(i: Item)}
  <li out:slide={{ duration: busy ? 220 : 0 }}>
    <div
      class="row"
      class:on={picked.has(i.key)}
      class:kept={!i.junk && isKept(i.key)}
      data-pick={i.app || (!i.junk && isKept(i.key)) ? undefined : i.key}
      data-file={i.file && !i.file.isDir ? i.key : undefined}
      role="presentation"
      title={i.junk?.paths.join("\n") ?? i.key}
      oncontextmenu={(e) => {
        e.preventDefault();
        if (!i.junk) onmenu(e, i.key, !!(i.app ?? i.file)?.isDir);
      }}
    >
      {#if i.app}
        <span class="box" aria-hidden="true"></span>
      {:else}
        <input type="checkbox" checked={picked.has(i.key)} disabled={!i.junk && isLocked(i.key)} onchange={(e) => (picked = withKeys(picked, [i.key], e.currentTarget.checked))} aria-label={t("Pick {name}", { name: i.name })} />
      {/if}
      {#if i.junk}
        <svg class="broom" viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="M20 4l-7 7M9 9l6 6M9 9c-3 .5-5 3-6 8l4-.5-.5 3.500c5-.5 8-2.500 8.500-5Z" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" /></svg>
      {:else}
        <Icon src={i.icon} size={22} />
      {/if}
      <span class="name">
        {i.name}
        <small>{i.why}</small>
      </span>
      <span class="sz num">{bytes(i.size)}</span>
      {#if i.app?.canUninstall}<button disabled={isLocked(i.key)} onclick={() => uninstall(i.app!)}>{t("Uninstall")}</button>{/if}
      {#if !i.junk}<StarLock path={i.key} onkeep={() => (picked = withKeys(picked, [i.key], false))} />{/if}
    </div>
  </li>
{/snippet}

<div class="panel-bar">
  <span class="grow num">{t("{n} picked", { n: count(pickedItems.length) })} · {bytes(pickedSize)}</span>
  {#if confirming}
    <span class="ask">{t("Caches are deleted for good; files go to the Recycle Bin.")}</span>
    <button onclick={() => (confirming = false)}>{t("Cancel")}</button>
    <button class="danger" onclick={clean}>{t("Yes, clean {size}", { size: bytes(pickedSize) })}</button>
  {:else}
    <button class="primary" disabled={!pickedItems.length || busy} onclick={() => (confirming = true)}>{busy ? t("Cleaning…") : t("Clean what is ticked")}</button>
  {/if}
</div>
{#if message}<p class="msg" class:err={failed} role="status">{message}</p>{/if}

<ul class="listbox" use:dragPick={{ has: (k) => picked.has(k), set: (k, on) => ((picked = withKeys(picked, k, on)), (confirming = false)) }}>
  {#if safe.length || !junk}<li class="head">{t("Safe to clean")}</li>{/if}
  {#each safe as i (i.key)}{@render row(i)}{/each}
  {#if !junk}<li class="empty small">{t("Measuring caches…")}</li>{/if}
  {#if apps.length}<li class="head">{t("Apps you stopped using")}</li>{/if}
  {#each apps as i (i.key)}{@render row(i)}{/each}
  {#if yours.length}<li class="head">{t("Your big old files: you decide")}</li>{/if}
  {#each yours as i (i.key)}{@render row(i)}{/each}
  {#if junk && found && !all.length && !apps.length}<li class="empty">{t("Nothing worth cleaning. This PC is in good shape.")}</li>{/if}
</ul>

<style>
  .head {
    padding: 14px 10px 6px;
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
  }
  .head:first-child {
    padding-top: 6px;
  }
  .box {
    width: 16px;
    flex: none;
  }
  .broom {
    flex: none;
    color: var(--accent);
  }
  .ask {
    font-size: 12px;
    color: var(--muted);
  }
  .small {
    padding: 12px;
  }
</style>

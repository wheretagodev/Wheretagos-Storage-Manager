<script lang="ts">
  import { onMount } from "svelte";
  import { api, type DupeStatus } from "$lib/api";
  import { ago, bytes, count, folderOf, pathIcon, place } from "$lib/format";
  import { slide } from "svelte/transition";
  import { dragPick, withKeys } from "$lib/dragpick";
  import { feedPig } from "$lib/meal.svelte";
  import { t } from "$lib/prefs.svelte";
  import Icon from "$lib/Icon.svelte";
  import Select from "$lib/Select.svelte";
  import StarLock from "$lib/StarLock.svelte";
  import { isKept, isLocked, spare } from "$lib/keep.svelte";

  let { onmenu }: { onmenu: (e: MouseEvent, path: string, isFolder: boolean) => void } = $props();

  let minMb = $state(10);
  let st = $state<DupeStatus | null>(null);
  let picked = $state(new Set<string>());
  let message = $state("");
  let failed = $state(false);
  let busy = $state(false);
  let timer: ReturnType<typeof setInterval> | undefined;

  onMount(() => {
    poll();
    return () => clearInterval(timer);
  });

  async function poll() {
    const was = st?.running;
    st = await api.dupesStatus();
    if (st.running) {
      timer ??= setInterval(poll, 300);
    } else {
      clearInterval(timer);
      timer = undefined;
      // Keep the newest copy of each group, pick the rest.
      if (was && st.groups) picked = new Set(st.groups.flatMap((g) => spare(g).map((f) => f.path)));
    }
  }

  async function start() {
    message = "";
    try {
      await api.dupesStart(minMb);
      st = { running: true, read: 0, total: 0, groups: null };
      timer = setInterval(poll, 300);
    } catch (e) {
      failed = true;
      message = String(e);
    }
  }

  /** One copy of each set always stays, however many rows a drag passes over. */
  function pick(paths: string[], on: boolean) {
    const next = withKeys(picked, paths, on);
    if (on) for (const g of st?.groups ?? []) if (g.files.every((f) => next.has(f.path))) next.delete((g.files.find((f) => !picked.has(f.path)) ?? g.files[0]).path);
    picked = next;
  }

  const sizeOf = (p: string) => st?.groups?.find((g) => g.files.some((f) => f.path === p))?.size ?? 0;
  const pickedSize = $derived([...picked].reduce((n, p) => n + sizeOf(p), 0));
  const waste = $derived(st?.groups?.reduce((n, g) => n + g.size * (g.files.length - 1), 0) ?? 0);

  async function recycle() {
    busy = true;
    const paths = [...picked];
    try {
      await api.recycle(paths);
      feedPig(pickedSize, t("of copies gone"), paths.map((p) => pathIcon(p)));
      failed = false;
      message = t("Moved {n} copies ({size}) to the Recycle Bin.", { n: count(paths.length), size: bytes(pickedSize) });
      if (st?.groups) {
        st.groups = st.groups.map((g) => ({ ...g, files: g.files.filter((f) => !picked.has(f.path)) })).filter((g) => g.files.length > 1);
      }
      picked = new Set();
    } catch (e) {
      failed = true;
      message = String(e);
    }
    busy = false;
  }
</script>

<div class="panel-bar">
  {#if st?.running}
    <span class="grow num">{t("Comparing files…")} {bytes(st.read)} / {bytes(st.total)}</span>
    <div class="meter wide"><span style="width:{st.total ? (st.read / st.total) * 100 : 0}%"></span></div>
    <button onclick={() => api.dupesCancel()}>{t("Cancel")}</button>
  {:else}
    <label class="inline">
      {t("Files bigger than")}
      <Select bind:value={minMb} options={[1, 10, 100, 1000].map((m) => [m, m >= 1000 ? "1 GB" : `${m} MB`])} />
    </label>
    <span class="grow num">
      {#if st?.groups}{t("{n} sets · {size} wasted", { n: count(st.groups.length), size: bytes(waste) })}{/if}
    </span>
    <button onclick={start}>{st?.groups ? t("Search again") : t("Find duplicates")}</button>
    <button class="primary" disabled={!picked.size || busy} onclick={recycle}>
      {t("Recycle {n} copies", { n: count(picked.size) })} · {bytes(pickedSize)}
    </button>
  {/if}
</div>
{#if message}<p class="msg" class:err={failed} role="status">{message}</p>{/if}

<ul class="listbox" use:dragPick={{ has: (k) => picked.has(k), set: pick }}>
  {#if !st?.groups}
    <li class="empty">
      {st?.running ? t("Reading files with the same size…") : t("Finds files with identical content outside apps. The newest copy of each set is kept.")}
    </li>
  {:else}
    {#each st.groups.slice(0, 400) as g, gi (gi + g.files[0].path)}
      <li class="group" out:slide={{ duration: busy ? 220 : 0 }}>
        <div class="ghead num">{bytes(g.size)} × {g.files.length}</div>
        {#each g.files as f, i (f.path)}
          <div
            class="row"
            role="presentation"
            data-pick={isKept(f.path) ? undefined : f.path}
            data-file={f.path}
            class:on={picked.has(f.path)}
            class:kept={isKept(f.path)}
            oncontextmenu={(e) => {
              e.preventDefault();
              onmenu(e, f.path, false);
            }}
          >
            <input type="checkbox" checked={picked.has(f.path)} disabled={isLocked(f.path)} onchange={(e) => pick([f.path], e.currentTarget.checked)} aria-label={t("Pick {name}", { name: f.path })} />
            <Icon src={pathIcon(f.path)} size={20} />
            <span class="name">
              {f.path.slice(f.path.lastIndexOf("\\") + 1)}
              <small class="faint" title={f.path}>{place(folderOf(f.path))}</small>
            </span>
            {#if i === 0}<span class="badge high">{t("newest")}</span>{/if}
            <span class="sz num">{ago(f.modified)}</span>
            <StarLock path={f.path} onkeep={() => pick([f.path], false)} />
          </div>
        {/each}
      </li>
    {:else}
      <li class="empty">{t("No duplicates found.")}</li>
    {/each}
  {/if}
</ul>

<style>
  .inline {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--muted);
  }
  .wide {
    flex: 0 0 220px;
  }
  .group + .group {
    margin-top: 8px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
  .ghead {
    font-size: 11px;
    color: var(--faint);
    padding: 2px 10px 4px;
  }
</style>

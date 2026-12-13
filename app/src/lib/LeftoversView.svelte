<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Leftover } from "$lib/api";
  import { ago, bytes, count, pathIcon, place } from "$lib/format";
  import { slide } from "svelte/transition";
  import { dragPick, withKeys } from "$lib/dragpick";
  import { feedPig } from "$lib/meal.svelte";
  import { t } from "$lib/prefs.svelte";
  import Icon from "$lib/Icon.svelte";
  import StarLock from "$lib/StarLock.svelte";
  import { isKept, isLocked, keptLast } from "$lib/keep.svelte";

  let { onmenu }: { onmenu: (e: MouseEvent, path: string, isFolder: boolean) => void } = $props();

  let list = $state<Leftover[] | null>(null);
  let picked = $state(new Set<string>());
  let message = $state("");
  let failed = $state(false);
  let busy = $state(false);

  onMount(async () => {
    try {
      list = await api.leftovers();
      picked = new Set(list.filter((l) => l.confidence === "high" && !isKept(l.path)).map((l) => l.path));
    } catch (e) {
      failed = true;
      message = String(e);
    }
  });

  const pickedSize = $derived(list?.filter((l) => picked.has(l.path)).reduce((n, l) => n + l.size, 0) ?? 0);

  const pick = (paths: string[], on: boolean) => (picked = withKeys(picked, paths, on));

  async function recycle() {
    busy = true;
    const paths = [...picked];
    try {
      await api.recycle(paths);
      feedPig(pickedSize, t("in the Recycle Bin"), [pathIcon("", true), pathIcon("", true), pathIcon("", true)]);
      failed = false;
      message = t("Moved {n} folders ({size}) to the Recycle Bin.", { n: count(paths.length), size: bytes(pickedSize) });
      list = list!.filter((l) => !picked.has(l.path));
      picked = new Set();
    } catch (e) {
      failed = true;
      message = String(e);
    }
    busy = false;
  }

  const LEVEL = { high: "Likely", medium: "Maybe", low: "Unsure" } as const;
</script>

<div class="panel-bar">
  <span class="grow num">{t("{n} picked", { n: picked.size })} · {bytes(pickedSize)}</span>
  <button class="primary" disabled={!picked.size || busy} onclick={recycle}>{t("Move to Recycle Bin")}</button>
</div>
{#if message}<p class="msg" class:err={failed} role="status">{message}</p>{/if}

<ul class="listbox" use:dragPick={{ has: (k) => picked.has(k), set: pick }}>
  {#if !list}
    <li class="empty">{t("Looking…")}</li>
  {:else}
    {#each keptLast(list, (l) => l.path) as l (l.path)}
      <li out:slide={{ duration: busy ? 220 : 0 }}>
        <div
          class="row"
          role="presentation"
          data-pick={isKept(l.path) ? undefined : l.path}
          class:on={picked.has(l.path)}
          class:kept={isKept(l.path)}
          oncontextmenu={(e) => {
            e.preventDefault();
            onmenu(e, l.path, true);
          }}
        >
          <input type="checkbox" checked={picked.has(l.path)} disabled={isLocked(l.path)} onchange={(e) => pick([l.path], e.currentTarget.checked)} aria-label={t("Pick {name}", { name: l.name })} />
          <Icon src={pathIcon(l.path, true)} size={20} />
          <span class="name">
            {l.name}
            <small>{t(l.reason.replace(/\d+/, "{n}"), { n: l.reason.match(/\d+/)?.[0] ?? "" })} · {t("changed {when}", { when: ago(l.modified) })}</small>
            <small class="faint" title={l.path}>{place(l.path)}</small>
          </span>
          <span class="badge" class:high={l.confidence === "high"}>{t(LEVEL[l.confidence])}</span>
          <span class="sz num">{bytes(l.size)}</span>
          <StarLock path={l.path} onkeep={() => pick([l.path], false)} />
        </div>
      </li>
    {:else}
      <li class="empty">{t("No leftovers found in this scan. Scan C: (or your user folder) to check AppData.")}</li>
    {/each}
  {/if}
</ul>

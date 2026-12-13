<script lang="ts">
  // What got bigger on the scanned drive since an earlier scan.
  import { onMount } from "svelte";
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { api, type Growth } from "$lib/api";
  import { ago, bytes, nameIn, pathIcon, place } from "$lib/format";
  import { t } from "$lib/prefs.svelte";
  import Icon from "$lib/Icon.svelte";
  import Pig from "$lib/Pig.svelte";

  let { onmenu }: { onmenu: (e: MouseEvent, path: string, isFolder: boolean) => void } = $props();

  let g = $state<Growth | null>(null);
  let error = $state("");
  const load = (since: number | null) => api.grown(since).then((r) => (g = r), (e) => (error = String(e)));
  onMount(() => void load(null));
  const total = $derived((g?.items ?? []).reduce((n, i) => n + i.by, 0));
</script>

{#if error}
  <p class="msg" role="alert">{error}</p>
{:else if !g}
  <p class="muted none">{t("Looking…")}</p>
{:else if !g.looks.length}
  <div class="none">
    <Pig size={120} play="wink" />
    <h1>{t("Now I know this drive.")}</h1>
    <p class="muted">{t("Scan it again another day and I will show you what grew.")}</p>
  </div>
{:else}
  <div class="top">
    <h1>{total ? t("{size} bigger", { size: bytes(total) }) : t("Nothing big changed.")}</h1>
    <span class="muted">{t("since")}</span>
    <div class="seg" role="radiogroup" aria-label={t("since")}>
      {#each g.looks.slice(0, 6) as l (l)}
        <button role="radio" aria-checked={l === g.since} title={new Date(l * 1000).toLocaleString()} onclick={() => load(l)}>{ago(l)}</button>
      {/each}
    </div>
  </div>
  {#if total}
    <ul class="listbox">
      {#each g.items.slice(0, 200) as i (i.path)}
        <li class="row" oncontextmenu={(e) => (e.preventDefault(), onmenu(e, i.path, i.isDir))}>
          <Icon src={pathIcon(i.path, i.isDir)} size={24} />
          <span class="name" title={i.path}>{i.app ?? (nameIn(i.path) || i.path)}<small>{place(i.path)}</small></span>
          <span class="muted num">{t("now {size}", { size: bytes(i.size) })}</span>
          <strong class="sz num">+{bytes(i.by)}</strong>
          <button onclick={() => revealItemInDir(i.path).catch((e) => (error = String(e)))}>{t("Show")}</button>
        </li>
      {/each}
    </ul>
  {/if}
{/if}

<style>
  .none {
    flex: 1;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 12px;
    text-align: center;
  }
  h1 {
    margin: 0;
    font-size: 26px;
    font-weight: 500;
    letter-spacing: -0.03em;
  }
  p {
    margin: 0;
  }
  .top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    margin-bottom: 12px;
  }
  .sz {
    color: var(--accent);
  }
</style>

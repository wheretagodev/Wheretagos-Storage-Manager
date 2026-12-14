<script lang="ts">
  // Files of the last scan by name, as you type.
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { api, type Found } from "$lib/api";
  import { ago, bytes, category, COLORS, count, folderOf, iconUrl, place } from "$lib/format";
  import { t } from "$lib/prefs.svelte";
  import Icon from "$lib/Icon.svelte";

  let { query, scanned, onopen, onmenu }: { query: string; scanned: string; onopen: (at: number[]) => void; onmenu: (e: MouseEvent, path: string, isFolder: boolean) => void } = $props();

  let found = $state<Found | null>(null);
  let error = $state("");
  $effect(() => {
    const q = query.trim();
    if (!q) return void (found = null);
    let old = false;
    const wait = setTimeout(() => api.find(q).then((f) => !old && ((found = f), (error = "")), (e) => (error = String(e))), 120);
    return () => ((old = true), clearTimeout(wait));
  });
</script>

<div class="view">
  <p class="lead">
    {#if error}{error}{:else if !found}{t("Type part of a name. Space shows a file.")}{:else}{t("{n} found in {place}", { n: count(found.count), place: place(scanned) })}{found.count > found.items.length ? " · " + t("the best {n}", { n: found.items.length }) : ""}{/if}
  </p>
  {#if found?.items.length}
    <ul class="listbox">
      {#each found.items as f (f.path)}
        {@const n = { ...f, hasChildren: false, children: [], hidden: 0 }}
        {@const file = f.kind.type === "file"}
        <li>
          <button
            class="row"
            data-file={file ? f.path : undefined}
            title={f.path}
            onclick={() => (file ? revealItemInDir(f.path) : onopen(f.at))}
            oncontextmenu={(e) => {
              e.preventDefault();
              onmenu(e, f.path, !file);
            }}
          >
            <Icon src={iconUrl(n, f.path)} size={22} color={COLORS[category(n)]} />
            <span class="name">{f.name}<small>{place(folderOf(f.path))}</small></span>
            <span class="sz muted">{ago(f.modified)}</span>
            <span class="sz num">{bytes(f.size)}</span>
          </button>
        </li>
      {/each}
    </ul>
  {:else if found}
    <p class="empty">{t("Nothing with that name. New files show up after the next scan.")}</p>
  {/if}
</div>

<style>
  button {
    width: 100%;
    border: 0;
    background: none;
    text-align: left;
    font-weight: 400;
  }
  .muted {
    color: var(--muted);
  }
</style>

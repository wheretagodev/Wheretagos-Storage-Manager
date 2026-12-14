<script lang="ts" module>
  export type CleanTab = "best" | "suggest" | "junk" | "dupes" | "left";
</script>

<script lang="ts">
  import { prefs, savePrefs, t } from "$lib/prefs.svelte";
  import Select from "$lib/Select.svelte";
  import SuggestedView from "$lib/SuggestedView.svelte";
  import SuggestionsView from "$lib/SuggestionsView.svelte";
  import JunkView from "$lib/JunkView.svelte";
  import DupesView from "$lib/DupesView.svelte";
  import LeftoversView from "$lib/LeftoversView.svelte";

  let { onmenu, ondeep, apps = false, tab = $bindable("best") }: { onmenu: (e: MouseEvent, path: string, isFolder: boolean) => void; ondeep: () => void; /** Unused opens with apps and games only. */ apps?: boolean; tab?: CleanTab } = $props();

  const TABS: [CleanTab, string][] = [
    ["best", "Suggested"],
    ["suggest", "Unused"],
    ["junk", "Cache"],
    ["dupes", "Duplicates"],
    ["left", "Leftovers"],
  ];

  const LEAD: Record<CleanTab, string> = {
    best: "Only what is safe is ticked.",
    suggest: "Apps, games and big files you stopped using.",
    junk: "Apps make these again by themselves. Deleted for good.",
    dupes: "The same file more than once. One copy always stays.",
    left: "What removed apps left behind. Only the likely ones are ticked.",
  };
</script>

<div class="view">
  <div class="view-head">
    <div>
      <h1>{t("Clean up")}</h1>
      <p class="lead">{t(LEAD[tab])}</p>
    </div>
    {#if tab === "suggest"}
      <label class="stale">
        <input type="checkbox" bind:checked={prefs.unusedOnly} onchange={savePrefs} />
        {t("Only unused for")}
        <Select bind:value={prefs.staleMonths} options={[3, 6, 12, 24].map((m) => [m, t("{n} months", { n: m })])} onchange={() => ((prefs.unusedOnly = true), savePrefs())} />
      </label>
    {:else if tab === "best"}
      <button onclick={ondeep}>{t("Guide me")}</button>
    {/if}
  </div>
  <nav class="tabs" aria-label={t("Clean up")}>
    {#each TABS as [id, label]}
      <button aria-current={tab === id ? "page" : undefined} onclick={() => (tab = id)}>{t(label)}</button>
    {/each}
  </nav>
  {#if tab === "best"}
    <SuggestedView {onmenu} />
  {:else if tab === "suggest"}
    <SuggestionsView {onmenu} only={apps ? "apps" : "all"} />
  {:else if tab === "junk"}
    <JunkView />
  {:else if tab === "dupes"}
    <DupesView {onmenu} />
  {:else}
    <LeftoversView {onmenu} />
  {/if}
</div>

<style>
  .stale {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--muted);
    white-space: nowrap;
  }
  .tabs {
    display: flex;
    gap: 18px;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    border: 0;
    border-radius: 0;
    background: none;
    padding: 9px 2px;
    color: var(--muted);
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
  }
  .tabs button:hover:not(:disabled) {
    background: none;
    color: var(--ink);
  }
  .tabs button[aria-current="page"] {
    color: var(--ink);
    border-bottom-color: var(--accent);
  }
</style>

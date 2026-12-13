<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Cloud } from "$lib/api";
  import { byDefault, CLOUD_LABEL, sendToCloud } from "$lib/cloud";
  import CloudIcon from "$lib/CloudIcon.svelte";
  import { t } from "$lib/prefs.svelte";

  let { paths, ondone }: { paths: string[]; ondone: () => void } = $props();
  let clouds = $state<Cloud[]>([]);
  let note = $state("");
  onMount(() => void api.cloud().then((c) => (clouds = c.clouds)));

  async function send(c: Cloud) {
    note = (await sendToCloud(paths, c)) ?? "";
    if (note) ondone();
  }
</script>

{#if note}<span class="note" role="status">{note}</span>{/if}
{#each byDefault(clouds) as c, i (c.root)}
  {@const label = t("Move to {cloud}", { cloud: CLOUD_LABEL[c.provider] })}
  <button disabled={!paths.length} onclick={() => send(c)} aria-label={label} title={label}><CloudIcon provider={c.provider} size={15} />{#if !i}{label}{/if}</button>
{/each}

<style>
  button {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .note {
    font-size: 12px;
    color: var(--accent);
  }
</style>

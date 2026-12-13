<script lang="ts">
  // Asked once, before the first file moves: the one folder everything is sorted into.
  import { onMount } from "svelte";
  import { api } from "$lib/api";
  import { t } from "$lib/prefs.svelte";
  import Ask from "$lib/Ask.svelte";

  let { onclose, onpick }: { onclose: () => void; onpick: () => void } = $props();
  let folder = $state("");
  let error = $state("");
  onMount(() => void api.sortRoot().then((r) => (folder = r.folder)));

  async function use(f: string | null) {
    if (!f) return;
    try {
      await api.sortRootSet(f);
      onpick();
    } catch (e) {
      error = t(String(e));
    }
  }
</script>

<Ask title={t("Where should your files go?")} {onclose}>
  <p>{t("One folder for everything, with a folder inside for each kind: PDFs, Photos, Videos…")}</p>
  <button class="primary big" disabled={!folder} onclick={() => use(folder)}>{t("Use this one")}<small>{folder}</small></button>
  <button class="big" onclick={() => api.pickFolder().then(use, (e) => (error = String(e)))}>{t("Choose or make another folder…")}</button>
  {#if error}<p class="bad" role="alert">{error}</p>{/if}
</Ask>

<style>
  p {
    margin: 0;
    line-height: 1.5;
    color: var(--muted);
  }
  .bad {
    color: var(--danger);
  }
  small {
    display: block;
    margin-top: 5px;
    font: 400 12px/1.4 var(--mono);
    overflow-wrap: anywhere;
  }
</style>

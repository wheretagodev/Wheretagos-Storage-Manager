<script lang="ts" module>
  /** What changed, shown once after an update. Raise `id` when the lines change. */
  const NEWS = {
    id: 4,
    lines: [
      "A new home: your drive, and the four things to do with it.",
      "Search: type a name at the top to find any file.",
      "Space shows a file without opening it.",
      "Move a sorted file to another folder and files like it follow.",
      "AI sort: a folder per year if you want, and it asks you to sign in when needed.",
      "While it scans, press an arrow key to play.",
    ],
  };
</script>

<script lang="ts">
  import { prefs, savePrefs, t } from "$lib/prefs.svelte";
  import Ask from "$lib/Ask.svelte";

  // Nothing is new to someone who just installed it.
  let open = $state(prefs.news !== null && prefs.news < NEWS.id);
  prefs.news = NEWS.id;
  savePrefs();
</script>

{#if open}
  <Ask title={t("What's new")} onclose={() => (open = false)}>
    <ul>
      {#each NEWS.lines as l}<li>{t(l)}</li>{/each}
    </ul>
    <button class="primary big" onclick={() => (open = false)}>{t("Got it")}</button>
  </Ask>
{/if}

<style>
  ul {
    display: grid;
    gap: 12px;
    margin: 0;
    padding-left: 18px;
    line-height: 1.45;
    color: var(--muted);
  }
  li::marker {
    color: var(--accent);
  }
</style>

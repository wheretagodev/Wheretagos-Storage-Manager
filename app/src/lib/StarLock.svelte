<script lang="ts">
  import { isLocked, isStarred, toggle } from "$lib/keep.svelte";
  import { t } from "$lib/prefs.svelte";

  /** `onkeep` runs when the path becomes starred or locked, so a list can untick it. */
  let { path, onkeep }: { path: string; onkeep?: () => void } = $props();
  const star = $derived(isStarred(path));
  const lock = $derived(isLocked(path));
  const flip = async (list: "starred" | "locked") => void ((await toggle(list, path)) && onkeep?.());
</script>

<span class="keep">
  <button class:on={star} aria-pressed={star} onclick={() => flip("starred")} aria-label={t("Keep")} title={t(star ? "Kept. Click to suggest it again." : "Keep this: it goes to the bottom and is never ticked for you.")}>
    <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><path d="M12 3.6l2.600 5.300 5.800.85-4.200 4.100 1 5.800L12 16.900l-5.200 2.750 1-5.800-4.200-4.100 5.800-.85Z" fill={star ? "currentColor" : "none"} stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" /></svg>
  </button>
  <button class:on={lock} aria-pressed={lock} onclick={() => flip("locked")} aria-label={t("Lock")} title={t(lock ? "Locked. Click to unlock." : "Lock this: the app will refuse to move or delete it.")}>
    <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><rect x="5" y="10.500" width="14" height="9.500" rx="2" fill={lock ? "currentColor" : "none"} stroke="currentColor" stroke-width="1.6" /><path d={lock ? "M8 10.500V8a4 4 0 0 1 8 0v2.500" : "M8 10.500V7a4 4 0 0 1 7.700-1.500"} fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" /></svg>
  </button>
</span>

<style>
  .keep {
    display: flex;
    flex: none;
  }
  button {
    display: grid;
    place-items: center;
    padding: 6px;
    border: 0;
    background: none;
    color: var(--faint);
  }
  button:hover:not(:disabled) {
    color: var(--ink);
  }
  button.on {
    color: var(--accent);
  }
</style>

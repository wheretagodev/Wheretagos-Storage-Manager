<script lang="ts">
  // One question in front of the page. Esc or a click outside closes it.
  import { onMount, type Snippet } from "svelte";
  import { t } from "$lib/prefs.svelte";

  let { title, onclose, children }: { title: string; onclose: () => void; children: Snippet } = $props();
  let el: HTMLDialogElement;
  onMount(() => el.showModal());
</script>

<dialog bind:this={el} aria-labelledby="ask-title" {onclose} onmousedown={(e) => e.target === el && el.close()}>
  <div class="in">
    <header>
      <h2 id="ask-title">{title}</h2>
      <button class="x" aria-label={t("Close")} onclick={() => el.close()}>✕</button>
    </header>
    {@render children()}
  </div>
</dialog>

<style>
  dialog {
    width: min(460px, calc(100vw - 40px));
    max-height: calc(100vh - 60px);
    padding: 0;
    color: var(--ink);
    background: var(--surface);
    border: 1px solid var(--line-strong);
    border-radius: 16px;
  }
  dialog[open] {
    animation: arrive 0.18s ease-out;
  }
  dialog::backdrop {
    background: rgb(0 0 0 / 0.55);
  }
  .in {
    display: flex;
    flex-direction: column;
    gap: 18px;
    padding: 20px;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }
  h2 {
    margin: 0;
    font-size: 20px;
    font-weight: 600;
    letter-spacing: -0.02em;
  }
  .x {
    border: 0;
    background: none;
    color: var(--muted);
  }
</style>

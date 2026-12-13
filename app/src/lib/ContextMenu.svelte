<script lang="ts">
  export type MenuItem = { label: string; run: () => void };
  let { x, y, items, onclose }: { x: number; y: number; items: MenuItem[]; onclose: () => void } = $props();
  let el: HTMLDivElement;
  let pos = $state({ left: 0, top: 0 });

  $effect(() => {
    // Keep the menu inside the window.
    const r = el.getBoundingClientRect();
    pos = { left: Math.min(x, innerWidth - r.width - 8), top: Math.min(y, innerHeight - r.height - 8) };
    el.querySelector("button")?.focus();
  });
</script>

<svelte:window onclick={onclose} onblur={onclose} onresize={onclose} onkeydown={(e) => e.key === "Escape" && onclose()} />

<div class="menu" role="menu" bind:this={el} style="left:{pos.left}px;top:{pos.top}px" tabindex="-1">
  {#each items as item}
    <button
      role="menuitem"
      onclick={() => {
        item.run();
        onclose();
      }}>{item.label}</button
    >
  {/each}
</div>

<style>
  .menu {
    position: fixed;
    z-index: 50;
    min-width: 190px;
    padding: 4px;
    background: var(--surface-2);
    border: 1px solid var(--line);
    border-radius: var(--r-lg);
    box-shadow: 0 12px 32px rgb(0 0 0 / 0.5);
    animation: pop 0.12s ease-out;
  }
  @keyframes pop {
    from {
      opacity: 0;
      transform: translateY(-3px);
    }
  }
  button {
    display: block;
    width: 100%;
    text-align: left;
    border: 0;
    background: none;
    padding: 7px 10px;
    border-radius: var(--r);
  }
  button:hover,
  button:focus-visible {
    background: var(--surface-3);
    outline: none;
  }
</style>

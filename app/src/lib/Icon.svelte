<script lang="ts">
  let { src, size = 16, color = "var(--tile-other)" }: { src: string | null; size?: number; color?: string } = $props();
  let failed = $state(false);
  $effect(() => {
    src;
    failed = false;
  });
</script>

{#if src && !failed}
  <img {src} alt="" width={size} height={size} loading="lazy" draggable="false" onerror={() => (failed = true)} />
{:else}
  <span style="width:{size}px;height:{size}px;background:{color}" aria-hidden="true"></span>
{/if}

<style>
  img,
  span {
    flex: none;
    display: block;
    object-fit: contain;
  }
  span {
    border-radius: 3px;
    transform: scale(0.7);
  }
</style>

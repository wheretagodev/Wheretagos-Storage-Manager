<script lang="ts">
  import { Tween } from "svelte/motion";
  import { cubicOut } from "svelte/easing";
  import { fly } from "svelte/transition";
  import { bytes } from "$lib/format";
  import { meal } from "$lib/meal.svelte";
  import Pig from "$lib/Pig.svelte";

  const PLAIN = ["pdf", "zip", "mp4", "png", "exe", "txt"].map((e) => `http://icon.localhost/ext/${e}`);
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  let shown = $state(0);
  const size = new Tween(0, { duration: still ? 0 : 1400, easing: cubicOut });

  $effect(() => {
    if (!meal.id) return;
    shown = meal.id;
    size.set(0, { duration: 0 });
    size.target = meal.bytes;
    const timer = setTimeout(() => (shown = 0), 4200);
    return () => clearTimeout(timer);
  });
</script>

{#if shown}
  {#key shown}
    <div class="freed" role="status" transition:fly={{ y: still ? 0 : 60, duration: 260 }}>
      <div class="pig">
        {#if !still}
          {#each meal.icons.length ? meal.icons : PLAIN as src, i}
            <img class="bite" {src} alt="" width="26" height="26" style="--i:{i};--x:{(i % 2 ? 1 : -1) * (90 + ((i * 37) % 80))}px;--y:{-60 - ((i * 53) % 70)}px" />
          {/each}
        {/if}
        <div class="logo"><Pig size={64} play="happy" every={1300} /></div>
      </div>
      <div>
        <strong class="num">{bytes(size.current)}</strong>
        <span>{meal.text}</span>
      </div>
    </div>
  {/key}
{/if}

<style>
  .freed {
    position: fixed;
    right: 24px;
    bottom: 24px;
    z-index: 40;
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 12px 22px 12px 14px;
    background: var(--surface-2);
    border: 1px solid var(--line-strong);
    border-radius: 16px;
    box-shadow: 0 16px 40px rgb(0 0 0 / 0.35);
    pointer-events: none;
  }
  strong {
    display: block;
    font-size: 26px;
    font-weight: 500;
    color: var(--accent);
  }
  span {
    font-size: 13px;
    color: var(--muted);
  }
  .pig {
    position: relative;
    width: 64px;
    height: 64px;
  }
  .logo {
    animation: chomp 0.24s ease-in-out 5 alternate 0.25s;
  }
  .bite {
    position: absolute;
    left: 19px;
    top: 26px;
    opacity: 0;
    animation: bite 0.6s cubic-bezier(0.5, 0, 0.9, 0.5) calc(var(--i) * 0.16s) both;
  }
  @keyframes bite {
    0% {
      opacity: 0;
      transform: translate(var(--x), var(--y)) rotate(40deg);
    }
    25% {
      opacity: 1;
    }
    90% {
      opacity: 1;
    }
    100% {
      opacity: 0;
      transform: translate(0, 0) scale(0.2) rotate(0);
    }
  }
  @keyframes chomp {
    to {
      transform: scale(1.12, 0.94);
    }
  }
</style>

<script lang="ts">
  // The detective pig, alive. `play` runs when it changes; with `every` it repeats.
  import { onMount } from "svelte";

  let { size = 64, play = "", every = 0 }: { size?: number; play?: string; every?: number } = $props();
  let el = $state<HTMLElement & { play(name: string): void; playRandom(): void }>();
  let ready = $state(false);

  onMount(() => void import("$lib/wheretago-pig.js").then(() => (ready = true)));

  $effect(() => {
    if (!ready || !el) return;
    const pig = el;
    const go = () => !document.hidden && (play ? pig.play(play) : pig.playRandom());
    if (play) go();
    if (!every) return;
    const timer = setInterval(go, every);
    return () => clearInterval(timer);
  });
</script>

<wheretago-pig bind:this={el} outfit="detective" hover style="width:{size}px;height:{size}px" aria-hidden="true"></wheretago-pig>

<style>
  wheretago-pig {
    flex: none;
    display: block;
  }
</style>

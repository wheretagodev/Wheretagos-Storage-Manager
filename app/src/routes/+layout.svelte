<script lang="ts">
  import "@fontsource-variable/epilogue/wght.css";
  import "@fontsource/jetbrains-mono/400.css";
  import "@fontsource/jetbrains-mono/500.css";
  import "../app.css";
  import { onMount } from "svelte";
  import { applyFrame, applyTheme, prefs, toggleFull } from "$lib/prefs.svelte";
  let { children } = $props();

  $effect(() => {
    prefs.frame;
    applyFrame().catch(() => {});
  });
  onMount(() => {
    applyTheme();
    // "System" follows Windows when it switches between light and dark.
    const m = matchMedia("(prefers-color-scheme: light)");
    const on = () => prefs.theme === "system" && applyTheme();
    m.addEventListener("change", on);
    return () => m.removeEventListener("change", on);
  });
</script>

<!-- No browser context menu: the app shows its own on items, text fields keep theirs. -->
<svelte:window
  onkeydown={(e) => {
    if (e.key !== "F11") return;
    e.preventDefault();
    if (!e.repeat) toggleFull();
  }}
  oncontextmenu={(e) => {
    if (!(e.target instanceof HTMLInputElement)) e.preventDefault();
  }}
/>

{@render children()}

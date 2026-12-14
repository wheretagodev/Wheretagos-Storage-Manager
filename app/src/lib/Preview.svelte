<script lang="ts" module>
  let path = $state("");
  /** Shows a file in front of the page. Space does the same for the one under the pointer. */
  export const preview = (file: string) => (path = file);
</script>

<script lang="ts">
  // The picture or text is made on demand by the backend and forgotten on closing.
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { folderOf, nameIn, pathIcon, place } from "$lib/format";
  import { t } from "$lib/prefs.svelte";
  import Icon from "$lib/Icon.svelte";

  let shown = $state<{ img?: string; text?: string } | null>(null);
  const close = () => (path = "");

  $effect(() => {
    if (!path) return;
    shown = null;
    const stop = new AbortController();
    let url = "";
    fetch(`http://icon.localhost/preview/${encodeURIComponent(path)}`, { signal: stop.signal })
      .then(async (r) => {
        if (!r.ok) return (shown = {});
        if (!r.headers.get("content-type")?.startsWith("image/")) return (shown = { text: await r.text() });
        const b = await r.blob();
        if (!stop.signal.aborted) shown = { img: (url = URL.createObjectURL(b)) };
      })
      .catch(() => !stop.signal.aborted && (shown = {}));
    return () => (stop.abort(), URL.revokeObjectURL(url));
  });

  /** The file before or after in the list behind. */
  function step(by: number) {
    const all = [...new Set([...document.querySelectorAll<HTMLElement>("[data-file]")].map((e) => e.dataset.file!))];
    const next = all[all.indexOf(path) + by];
    if (next) path = next;
  }

  /** The mouse moved since the last Tab: then Space is about what is under it, not about the box that has the focus. */
  let pointing = false;

  function onkey(e: KeyboardEvent) {
    if (e.key === "Tab") pointing = false;
    if (e.altKey || e.ctrlKey || e.metaKey) return;
    if (path) {
      const by = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
      if (by) step(by);
      else if (e.key === "Escape" || (e.key === " " && !(e.target as HTMLElement).closest(".look"))) close();
      else return;
    } else {
      const at = e.target as HTMLElement;
      if (e.key !== " " || at.closest?.("input:not([type=checkbox]), textarea, dialog, [role=dialog], [popover]")) return;
      if (!pointing && at.closest?.("input, button")) return;
      const under = document.querySelector<HTMLElement>("[data-file]:hover") ?? document.activeElement?.closest<HTMLElement>("[data-file]");
      if (!under || e.repeat) return;
      path = under.dataset.file!;
    }
    e.preventDefault();
    e.stopPropagation();
  }
</script>

<svelte:window onkeydowncapture={onkey} onpointermove={() => (pointing = true)} />

{#if path}
  <div class="scrim" role="presentation" onclick={close}></div>
  <div class="look" role="dialog" aria-modal="true" aria-label={nameIn(path)}>
    <header>
      <Icon src={pathIcon(path)} size={22} />
      <span class="name">{nameIn(path)}<small title={path}>{place(folderOf(path))}</small></span>
      <button onclick={() => revealItemInDir(path)}>{t("Show in Explorer")}</button>
      <button class="x" aria-label={t("Close")} onclick={close}>✕</button>
    </header>
    <div class="what">
      {#if !shown}
        <p>{t("Looking…")}</p>
      {:else if shown.img}
        <img src={shown.img} alt={nameIn(path)} draggable="false" />
      {:else if shown.text}
        <pre>{shown.text}</pre>
      {:else}
        <div class="none"><Icon src={pathIcon(path)} size={48} /><p>{t("This kind of file has no preview.")}</p></div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 60;
    background: rgb(0 0 0 / 0.6);
  }
  .look {
    position: fixed;
    z-index: 61;
    inset: 50% auto auto 50%;
    translate: -50% -50%;
    display: flex;
    flex-direction: column;
    max-width: calc(100vw - 80px);
    max-height: calc(100vh - 60px);
    min-width: min(480px, calc(100vw - 80px));
    background: var(--surface);
    border: 1px solid var(--line-strong);
    border-radius: 14px;
    overflow: hidden;
    animation: arrive 0.16s ease-out;
  }
  header {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 12px 12px 16px;
  }
  .name {
    flex: 1;
    width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
  }
  .name small {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 12px;
    font-weight: 400;
    color: var(--muted);
  }
  .x {
    border: 0;
    background: none;
    color: var(--muted);
  }
  .what {
    flex: 1;
    min-height: 240px;
    display: grid;
    place-items: center;
    overflow: auto;
    background: var(--bg);
  }
  img {
    display: block;
    max-width: 100%;
    max-height: calc(100vh - 130px);
  }
  pre {
    place-self: start;
    width: min(760px, 100%);
    margin: 0;
    padding: 18px 20px;
    font: 400 13px/1.6 var(--mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }
  .none {
    display: grid;
    justify-items: center;
    gap: 8px;
  }
  p {
    color: var(--muted);
  }
</style>

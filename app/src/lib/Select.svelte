<script lang="ts" generics="T extends string | number">
  // A drop-down drawn by the page: Windows' own list does not open reliably over a borderless window.
  let { value = $bindable(), options, onchange, disabled = false, label, title }: { value: T; options: [T, string][]; onchange?: () => void; disabled?: boolean; label?: string; title?: string } = $props();

  const id = $props.id();
  let button: HTMLButtonElement;
  let list: HTMLDivElement;
  let open = $state(false);

  function ontoggle(e: ToggleEvent) {
    open = e.newState === "open";
    if (open) (list.querySelector<HTMLElement>("[aria-selected=true]") ?? list.querySelector("button"))?.focus();
  }
  /** Under the button, or over it when there is no room. */
  function place(e: ToggleEvent) {
    if (e.newState !== "open") return;
    const b = button.getBoundingClientRect();
    const tall = options.length * 34 + 10;
    list.style.minWidth = `${b.width}px`;
    list.style.left = `${b.left}px`;
    list.style.top = `${b.bottom + 4 + tall > innerHeight ? b.top - 4 - tall : b.bottom + 4}px`;
  }
  function pick(v: T) {
    list.hidePopover();
    if (v === value) return;
    value = v;
    onchange?.();
  }
  function onkeydown(e: KeyboardEvent) {
    // Esc closes the list, not the dialog around it.
    if (e.key === "Escape") return e.stopPropagation();
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!by) return;
    e.preventDefault();
    const all = [...list.querySelectorAll("button")];
    all[(all.indexOf(document.activeElement as HTMLButtonElement) + by + all.length) % all.length].focus();
  }
</script>

<button bind:this={button} class="select" type="button" popovertarget={id} aria-haspopup="listbox" aria-expanded={open} aria-label={label ? `${label}: ${options.find((o) => o[0] === value)?.[1]}` : undefined} {title} {disabled}>
  {options.find((o) => o[0] === value)?.[1] ?? ""}
  <svg viewBox="0 0 12 12" width="10" height="10" aria-hidden="true"><path d="M2 4l4 4 4-4" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" /></svg>
</button>
<div bind:this={list} {id} popover="auto" role="listbox" tabindex="-1" onbeforetoggle={place} {ontoggle} {onkeydown}>
  {#each options as [v, text] (v)}
    <button type="button" role="option" aria-selected={v === value} onclick={() => pick(v)}>{text}</button>
  {/each}
</div>

<style>
  .select {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font: 500 13px/1 var(--sans);
    padding: 7px 9px;
  }
  div {
    position: fixed;
    inset: auto;
    margin: 0;
    padding: 4px;
    color: var(--ink);
    background: var(--surface-2);
    border: 1px solid var(--line-strong);
    border-radius: var(--r-lg);
    box-shadow: 0 12px 32px rgb(0 0 0 / 0.5);
  }
  div button {
    display: block;
    width: 100%;
    height: 34px;
    padding: 0 12px;
    text-align: left;
    white-space: nowrap;
    background: none;
    border: 0;
  }
  div button:hover,
  div button:focus-visible {
    background: var(--surface-3);
    outline: none;
  }
  div button[aria-selected="true"] {
    color: var(--accent);
  }
</style>

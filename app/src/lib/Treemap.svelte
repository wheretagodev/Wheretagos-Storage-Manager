<script lang="ts">
  import { hierarchy, treemap, treemapSquarify, type HierarchyRectangularNode } from "d3-hierarchy";
  import type { NodeView } from "./api";
  import { bytes, category, COLORS, iconUrl, join } from "./format";
  import Icon from "./Icon.svelte";

  let {
    node,
    base,
    onopen,
    onmenu,
  }: {
    node: NodeView;
    /** Filesystem path of `node`. */
    base: string;
    /** Child indexes below `node` of the folder to open. */
    onopen: (indexes: number[]) => void;
    onmenu: (e: MouseEvent, n: NodeView, path: string) => void;
  } = $props();

  let width = $state(0);
  let height = $state(0);
  /** Where the next zoom grows from: the tile that was clicked. */
  let origin = $state("50% 50%");
  let last = "";
  const outward = $derived.by(() => {
    const up = last.length > base.length;
    last = base;
    return up;
  });

  type Item = { n: NodeView; i: number };
  type Cell = HierarchyRectangularNode<Item>;
  const HEADER = 20;

  // Each node's own value is what its listed children don't cover (its hidden children),
  // so every area matches the real size.
  const cells = $derived.by(() => {
    if (width < 10 || height < 10) return [] as Cell[];
    const root = hierarchy<Item>({ n: node, i: -1 }, (d) => d.n.children.map((n, i) => ({ n, i })))
      .sum((d) => Math.max(0, d.n.size - d.n.children.reduce((s, c) => s + c.size, 0)))
      .sort((a, b) => (b.value ?? 0) - (a.value ?? 0));
    return treemap<Item>()
      .tile(treemapSquarify.ratio(1.2))
      .size([width, height])
      .paddingOuter(3)
      .paddingInner(2)
      .paddingTop((d) => (d.depth > 0 && d.children && d.y1 - d.y0 > 56 && d.x1 - d.x0 > 60 ? HEADER : 3))
      .round(true)(root)
      .descendants()
      .filter((d) => d.depth > 0 && d.x1 - d.x0 >= 3 && d.y1 - d.y0 >= 3);
  });

  const indexes = (d: Cell) =>
    d
      .ancestors()
      .reverse()
      .slice(1)
      .map((a) => a.data.i);
  const pathOf = (d: Cell) =>
    d
      .ancestors()
      .reverse()
      .slice(1)
      .reduce((p, a) => a.data.n.path ?? join(p, a.data.n.name), base);
  const title = (n: NodeView) => (n.kind.type === "owner" && n.owner ? n.owner.name : n.name);
  const tip = (n: NodeView) => (n.kind.type === "data" && n.owner ? `${n.name} (data of ${n.owner.name})` : title(n));

  function open(d: Cell) {
    // A file opens its folder; a folder or app opens itself.
    const ix = indexes(d);
    origin = `${(d.x0 + d.x1) / 2}px ${(d.y0 + d.y1) / 2}px`;
    onopen(d.data.n.hasChildren ? ix : ix.slice(0, -1));
  }
</script>

<div class="map" bind:clientWidth={width} bind:clientHeight={height} role="tree" aria-label="Space used, by size">
  {#key base}
  <div class="layer" class:out={outward} style="transform-origin:{origin}" role="presentation">
  {#each cells as d (indexes(d).join("/"))}
    {@const w = d.x1 - d.x0}
    {@const h = d.y1 - d.y0}
    {@const n = d.data.n}
    {@const cat = category(n)}
    {@const group = !!d.children}
    {@const p = pathOf(d)}
    {@const icon = group ? 0 : Math.min(56, Math.floor(Math.min(w * 0.5, (h - 38) * 0.7)))}
    <button
      class="tile {cat}"
      class:group
      class:headed={group && d.children![0].y0 - d.y0 >= HEADER}
      style="left:{d.x0}px;top:{d.y0}px;width:{w}px;height:{h}px;z-index:{d.depth};--c:{COLORS[cat]}"
      title="{title(n)} · {bytes(n.size)}"
      data-file={n.kind.type === "file" ? p : undefined}
      role="treeitem"
      aria-selected="false"
      onclick={(e) => {
        e.stopPropagation();
        open(d);
      }}
      oncontextmenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onmenu(e, n, p);
      }}
    >
      {#if w > 44 && h > 17 && (!group || d.children![0].y0 - d.y0 >= HEADER)}
        <span class="head">
          {#if w > 64 && icon < 18}<Icon src={iconUrl(n, p)} size={14} color={COLORS[cat]} />{/if}
          <span class="label">{title(n)}</span>
          {#if group || h <= 36}<span class="size num">{bytes(n.size)}</span>{/if}
        </span>
        {#if !group && h > 36}<span class="size num big">{bytes(n.size)}</span>{/if}
        {#if icon >= 18}<span class="mid"><Icon src={iconUrl(n, p)} size={icon} color="transparent" /></span>{/if}
      {/if}
    </button>
  {/each}
  </div>
  {/key}
</div>

<style>
  .layer {
    position: absolute;
    inset: 0;
    animation: zoom-in 0.26s cubic-bezier(0.2, 0.8, 0.3, 1);
  }
  .layer.out {
    animation-name: zoom-out;
    transform-origin: 50% 50% !important;
  }
  @keyframes zoom-in {
    from {
      opacity: 0;
      transform: scale(0.82);
    }
  }
  @keyframes zoom-out {
    from {
      opacity: 0;
      transform: scale(1.12);
    }
  }
  .map {
    position: relative;
    width: 100%;
    height: 100%;
    overflow: hidden;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--r-lg);
  }
  .tile {
    position: absolute;
    margin: 0;
    padding: 4px 6px;
    border: 0;
    border-radius: 4px;
    background: color-mix(in srgb, var(--c) 72%, var(--bg));
    color: var(--tile-ink);
    font: 500 11px/1.2 var(--sans);
    text-align: left;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    gap: 2px;
    transition: filter 0.12s;
  }
  /* Folders and other containers stay quiet so the coloured things inside read first. */
  .tile.group,
  .tile.folder {
    background: var(--c);
    color: var(--ink);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--ink) 6%, transparent);
  }
  .tile.group.app,
  .tile.group.game,
  .tile.group.data {
    background: color-mix(in srgb, var(--c) 28%, var(--surface));
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--c) 55%, transparent);
  }
  .tile.data:not(.group) {
    background: color-mix(in srgb, #2dd4bf 30%, var(--surface));
    color: var(--ink);
    box-shadow: inset 0 0 0 1px #2dd4bf80;
  }
  .tile.other:not(.group),
  .tile.program:not(.group) {
    color: var(--ink);
  }
  /* Stacking follows depth (inline z-index), so a hovered folder never covers what is inside it. */
  .tile:hover {
    filter: brightness(1.12) saturate(1.1);
  }
  .tile.group:hover {
    filter: none;
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .tile:active {
    filter: brightness(1.3);
  }
  .tile:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    height: 13px;
  }
  .label {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* The app's own icon in the middle of its block. */
  .mid {
    flex: 1;
    min-height: 0;
    display: grid;
    place-items: center;
    padding-bottom: 8px;
    filter: drop-shadow(0 2px 5px rgb(0 0 0 / 0.35));
  }
  .size {
    flex: none;
    font-size: 10px;
    opacity: 0.7;
    white-space: nowrap;
  }
  .size.big {
    font-size: 11px;
  }
</style>

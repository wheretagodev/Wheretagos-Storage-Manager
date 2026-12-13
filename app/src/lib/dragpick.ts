interface Options {
  has: (key: string) => boolean;
  set: (keys: string[], on: boolean) => void;
}

/**
 * Picking in a list whose rows carry `data-pick="key"`: click toggles one, dragging paints every row
 * passed over, Alt or Shift + click picks everything since the last click. Right clicks and the
 * row's own buttons are left alone; the keyboard still uses the checkboxes.
 */
export function dragPick(list: HTMLElement, options: Options) {
  let rows: HTMLElement[] = [];
  let start = -1;
  let last = -1;
  let on = true;
  /** How each row was before this drag, to put back the ones it leaves again. */
  let before = new Map<string, boolean>();
  let anchor: string | null = null;
  let pointer = { x: 0, y: 0 };
  let frame = 0;

  const key = (i: number) => rows[i].dataset.pick!;
  const keys = (a: number, b: number) => rows.slice(Math.min(a, b), Math.max(a, b) + 1).map((r) => r.dataset.pick!);

  function paint(to: number) {
    const now = keys(start, to);
    for (const k of now) if (!before.has(k)) before.set(k, options.has(k));
    const inside = new Set(now);
    const back = [...before].filter(([k]) => !inside.has(k));
    options.set(back.filter(([, was]) => was).map(([k]) => k), true);
    options.set(back.filter(([, was]) => !was).map(([k]) => k), false);
    options.set(now, on);
    last = to;
  }

  function follow() {
    const box = list.getBoundingClientRect();
    const edge = 28;
    if (pointer.y < box.top + edge) list.scrollBy(0, -12);
    else if (pointer.y > box.bottom - edge) list.scrollBy(0, 12);
    const y = Math.min(Math.max(pointer.y, box.top + 2), box.bottom - 2);
    const el = document.elementFromPoint(box.left + 24, y)?.closest<HTMLElement>("[data-pick]");
    const i = el ? rows.indexOf(el) : -1;
    if (i >= 0 && i !== last) paint(i);
    frame = requestAnimationFrame(follow);
  }

  function down(e: PointerEvent) {
    const target = e.target as HTMLElement;
    const row = target.closest<HTMLElement>("[data-pick]");
    if (e.button !== 0 || !row || target.closest("button, select, a")) return;
    e.preventDefault(); // no text selection
    rows = [...list.querySelectorAll<HTMLElement>("[data-pick]")];
    start = rows.indexOf(row);
    if ((e.altKey || e.shiftKey) && anchor !== null) {
      const from = rows.findIndex((r) => r.dataset.pick === anchor);
      if (from >= 0) {
        options.set(keys(from, start), true);
        return;
      }
    }
    before = new Map();
    on = !options.has(key(start));
    anchor = key(start);
    paint(start);
    pointer = { x: e.clientX, y: e.clientY };
    frame = requestAnimationFrame(follow);
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
  }
  const move = (e: PointerEvent) => (pointer = { x: e.clientX, y: e.clientY });
  function up() {
    cancelAnimationFrame(frame);
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", up);
  }

  list.addEventListener("pointerdown", down);
  return {
    update: (o: Options) => (options = o),
    destroy() {
      up();
      list.removeEventListener("pointerdown", down);
    },
  };
}

/** `set` with `keys` added or removed, as a new Set so Svelte notices. */
export function withKeys<T>(set: Set<T>, keys: T[], on: boolean): Set<T> {
  const next = new Set(set);
  for (const k of keys) on ? next.add(k) : next.delete(k);
  return next;
}

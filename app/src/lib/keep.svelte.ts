import { api } from "./api";

/** What the user told the app to leave alone: see keep.rs. */
export const keep = $state<{ starred: string[]; locked: string[] }>({ starred: [], locked: [] });

const key = (p: string) => p.replaceAll("/", "\\").replace(/\\+$/, "").toLowerCase();
const inside = (p: string, dir: string) => p === dir || p.startsWith(dir + "\\");
const starred = $derived(keep.starred.map(key));
const locked = $derived(keep.locked.map(key));

export async function loadKeep() {
  Object.assign(keep, await api.keep());
}

/** Starred, or inside a starred folder. */
export const isStarred = (p: string) => starred.some((k) => inside(key(p), k));
/** Locked, inside a locked folder, or holding something locked: the backend refuses all three. */
export const isLocked = (p: string) => locked.some((k) => inside(key(p), k) || inside(k, key(p)));
export const isKept = (p: string) => isStarred(p) || isLocked(p);

export async function toggle(list: "starred" | "locked", path: string): Promise<boolean> {
  const on = !keep[list].some((k) => key(k) === key(path));
  keep[list] = on ? [...keep[list], path] : keep[list].filter((k) => key(k) !== key(path));
  await api.setKeep($state.snapshot(keep));
  return on;
}

/** The same list with everything kept at the bottom. */
export function keptLast<T>(list: T[], path: (item: T) => string): T[] {
  return [...list.filter((i) => !isKept(path(i))), ...list.filter((i) => isKept(path(i)))];
}

/** The copies of a file to let go: never a kept one, and the newest of the others stays when none is kept. */
export function spare<F extends { path: string }>(g: { files: F[] }): F[] {
  const rest = g.files.filter((f) => !isKept(f.path));
  return rest.length < g.files.length ? rest : rest.slice(1);
}

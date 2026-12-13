/** What the pig is eating right now (see Freed.svelte), or null. */
export const meal = $state<{ bytes: number; text: string; icons: (string | null)[]; id: number }>({ bytes: 0, text: "", icons: [], id: 0 });

/** Plays the "space freed" animation: the icons fly into the pig and the number counts up. */
export function feedPig(bytes: number, text: string, icons: (string | null)[] = []) {
  if (bytes <= 0) return;
  Object.assign(meal, { bytes, text, icons: icons.filter(Boolean).slice(0, 7), id: meal.id + 1 });
}

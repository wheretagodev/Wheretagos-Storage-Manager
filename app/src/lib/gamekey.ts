const KEYS = ["KeyW", "KeyA", "KeyS", "KeyD", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Space"];

/** The game key behind a key press, or null. By place on the keyboard first (so WASD works on any
 *  layout), else by its letter: macro and remapping tools send keys without a place. */
export function gameKey(e: KeyboardEvent): string | null {
  if (KEYS.includes(e.code)) return e.code;
  const name = e.key === " " ? "Space" : e.key.length === 1 ? "Key" + e.key.toUpperCase() : e.key;
  // A letter with a known place elsewhere is not WASD on this layout.
  return KEYS.includes(name) && (!e.code || !e.code.startsWith("Key")) ? name : null;
}

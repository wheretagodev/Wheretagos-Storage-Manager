import type { Move } from "./api";
import { folderOf } from "./format";

/** The folder most of these files went to, without the year or group folder when they spread over several. */
export function wentTo(moves: Move[]): string {
  const dirs = [...new Set(moves.map((m) => folderOf(m.to)))];
  if (dirs.length < 2) return dirs[0] ?? "";
  const parts = dirs.map((d) => d.split("\\"));
  let n = 0;
  while (parts.every((p) => n < p.length && p[n] === parts[0][n])) n++;
  return parts[0].slice(0, n).join("\\");
}

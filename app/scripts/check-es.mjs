// Lists UI texts without a Spanish translation: `npm run check:es`.
import { readdirSync, readFileSync } from "node:fs";

const es = readFileSync("src/lib/es.ts", "utf8");
const has = new Set([...es.matchAll(/^\s+(?:"((?:[^"\\]|\\.)*)"|(\w+)):/gm)].map((m) => (m[1] ?? m[2]).replace(/\\(.)/g, "$1")));
const files = [...readdirSync("src/lib").map((f) => `src/lib/${f}`), "src/routes/+page.svelte"].filter((f) => /\.(svelte|ts)$/.test(f) && !f.endsWith("es.ts"));
const missing = new Set();
for (const f of files) {
  const src = readFileSync(f, "utf8");
  // Every plain string passed to t(), ternaries included.
  for (const call of src.matchAll(/\bt\(((?:[^()"]|"(?:[^"\\]|\\.)*"|\([^()]*\))*)\)/g)) {
    const first = call[1].split(/,\s*\{/)[0];
    for (const s of first.matchAll(/"((?:[^"\\]|\\.)*)"/g)) {
      const before = first.slice(0, s.index);
      if (/(===|!==)\s*$/.test(before)) continue;
      const text = s[1].replace(/\\(.)/g, "$1");
      if (text !== "{n}" && !has.has(text)) missing.add(text);
    }
  }
}
for (const m of missing) console.log(m);
process.exit(missing.size ? 1 : 0);

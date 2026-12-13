<script lang="ts">
  // Walks through everything that could go, one question at a time. Nothing goes without a click,
  // and everything but the cache goes to the Recycle Bin, which comes last.
  import { onMount, untrack } from "svelte";
  import { api, type Suggestion } from "$lib/api";
  import { ago, bytes, count, ownerIcon, pathIcon, place } from "$lib/format";
  import { dragPick, withKeys } from "$lib/dragpick";
  import { isKept, spare } from "$lib/keep.svelte";
  import { feedPig } from "$lib/meal.svelte";
  import { prefs, savePrefs, t } from "$lib/prefs.svelte";
  import Icon from "$lib/Icon.svelte";
  import Pig from "$lib/Pig.svelte";
  import StarLock from "$lib/StarLock.svelte";

  let { onclose, onmenu }: { onclose: () => void; onmenu: (e: MouseEvent, path: string, isFolder: boolean) => void } = $props();

  interface Item {
    key: string;
    name: string;
    note: string;
    size: number;
    icon: string | null;
    on: boolean;
    /** Set for things with a place on the disk: whether it is a folder. */
    dir?: boolean;
    app?: Suggestion;
  }
  type Id = "cache" | "installers" | "apps" | "files" | "dupes" | "left" | "bin";
  const STEPS: Record<Id, { title: string; note: string; pig: string }> = {
    cache: { title: "Clear the cache?", note: "Apps make these files again by themselves.", pig: "wink" },
    installers: { title: "Delete old installers?", note: "You already used them.", pig: "idea" },
    apps: { title: "Still using these?", note: "You have not opened them in months.", pig: "magnify" },
    files: { title: "Still need these big files?", note: "Tick what can go.", pig: "magnify" },
    dupes: { title: "Delete the extra copies?", note: "One copy of each always stays.", pig: "idea" },
    left: { title: "Delete what old apps left behind?", note: "Only the likely ones are ticked.", pig: "magnify" },
    bin: { title: "Empty the Recycle Bin?", note: "This gives you the space back. It can't be undone.", pig: "surprised" },
  };
  const ORDER = Object.keys(STEPS) as Id[];

  let items = $state<Partial<Record<Id, Item[]>>>({});
  let at = $state(0);
  let picked = $state(new Set<string>());
  let started = $state(new Set<string>());
  let busy = $state(false);
  let error = $state("");
  let freed = $state(0);
  let reading = $state<{ read: number; total: number } | null>(null);
  const id = $derived<Id | undefined>(ORDER[at]);
  const list = $derived(id ? items[id] : undefined);
  const chosen = $derived((list ?? []).filter((i) => picked.has(i.key) && !isKept(i.key)));
  const size = $derived(chosen.reduce((n, i) => n + i.size, 0));

  /** Found so far, each file once: what is ticked by itself, and what only the user can judge. */
  const found = $derived.by(() => {
    const seen = new Set<string>();
    const sum = { sure: 0, ask: 0 };
    for (const i of ORDER.flatMap((o) => items[o] ?? [])) {
      if (seen.has(i.key) || isKept(i.key)) continue;
      seen.add(i.key);
      sum[i.on ? "sure" : "ask"] += i.size;
    }
    return sum;
  });
  const looking = $derived(ORDER.some((o) => !items[o]));
  $effect(() => {
    if (looking) return;
    prefs.smart = found.sure;
    untrack(savePrefs);
  });

  const MB = 1 << 20;
  const MOST = 40;
  const top = (l: Item[]) => l.filter((i) => !isKept(i.key)).sort((a, b) => b.size - a.size).slice(0, MOST);
  const file = (s: Suggestion, on: boolean): Item => ({ key: s.path, name: s.name, note: place(s.path), size: s.size, icon: pathIcon(s.path, s.isDir), on, dir: s.isDir });
  const name = (p: string) => p.slice(p.lastIndexOf("\\") + 1);

  async function caches(): Promise<Item[]> {
    const j = await api.junk();
    items.bin = j.bin[1] ? [{ key: "bin", name: t("Recycle Bin"), note: t("{n} items", { n: count(j.bin[1]) }), size: j.bin[0], icon: null, on: true }] : [];
    return j.spots.filter((s) => s.size >= MB && (!s.admin || j.admin)).map((s) => ({ key: s.id, name: t(s.label), note: "", size: s.size, icon: null, on: true })).sort((a, b) => b.size - a.size);
  }

  let timer: ReturnType<typeof setTimeout> | undefined;
  let searching = false;
  async function dupes() {
    const s = await api.dupesStatus();
    reading = s.running ? s : null;
    if (s.running) {
      timer = setTimeout(() => dupes().catch(() => (items.dupes = [])), 400);
      return;
    }
    searching = false;
    items.dupes = top((s.groups ?? []).flatMap((g) => spare(g).map((f) => ({ key: f.path, name: name(f.path), note: place(f.path), size: g.size, icon: pathIcon(f.path), on: true, dir: false }))));
  }

  onMount(() => {
    const skip = (...ids: Id[]) => (e: unknown) => {
      error = String(e);
      for (const i of ids) items[i] = [];
    };
    caches().then((l) => (items.cache = l)).catch(skip("cache", "bin"));
    api.suggestions(Math.round(prefs.staleMonths * 30.4)).then((l) => {
      items.installers = top(l.filter((s) => s.owner === null && s.category === "installer").map((s) => file(s, true)));
      items.apps = top(l.filter((s) => s.owner !== null && s.canUninstall).map((s) => ({ ...file(s, false), note: t("used {when}", { when: ago(s.lastUsed) }), icon: ownerIcon({ root: s.path, name: s.name }), app: s })));
      items.files = top(l.filter((s) => s.owner === null && s.category !== "installer").map((s) => file(s, false)));
    }, skip("installers", "apps", "files"));
    api.leftovers().then((l) => (items.left = top(l.map((x) => ({ key: x.path, name: x.name, note: place(x.path), size: x.size, icon: pathIcon(x.path, true), on: x.confidence === "high", dir: true })))), skip("left"));
    // Reads the disk for a while: starts now, so it is ready when its turn comes.
    api.dupesStatus().then(async (s) => {
      if (!s.running && !s.groups) {
        await api.dupesStart(10);
        searching = true;
      }
      await dupes();
    }).catch(() => (items.dupes = []));
    return () => {
      clearTimeout(timer);
      if (searching) api.dupesCancel();
    };
  });

  // A step with nothing to say is passed over; what is ticked by default is set when its list arrives.
  let ready = $state<Id | null>(null);
  $effect(() => {
    if (!list || busy || ready === id) return;
    if (!list.length) at++;
    else {
      picked = new Set(list.filter((i) => i.on).map((i) => i.key));
      ready = id!;
    }
  });

  async function remove() {
    busy = true;
    error = "";
    const paths = chosen.map((i) => i.key);
    try {
      let got = size;
      if (id === "cache") got = (await api.junkClean(paths)).freed;
      else if (id === "bin") {
        await api.emptyBin();
        const left = (await api.junk()).bin;
        got = Math.max(0, size - left[0]);
      } else await api.recycle(paths);
      feedPig(got, t(id === "cache" || id === "bin" ? "freed" : "in the Recycle Bin"), chosen.map((i) => i.icon));
      // Things in the bin count once it is emptied.
      if (id === "cache" || id === "bin") {
        freed += got;
        items[id] = [];
      } else {
        // The same file can wait in a later step.
        for (const k of ORDER.slice(at + 1)) items[k] = items[k]?.filter((i) => !paths.includes(i.key));
        items[id!] = items[id!]!.filter((i) => !paths.includes(i.key));
        items.bin = [{ key: "bin", name: t("Recycle Bin"), note: "", size: (items.bin?.[0]?.size ?? 0) + got, icon: null, on: true }];
      }
      at++;
    } catch (e) {
      error = String(e);
    }
    busy = false;
  }

  async function uninstall(i: Item) {
    try {
      await api.uninstall(i.app!.owner!);
      started = new Set(started).add(i.key);
      error = "";
    } catch (e) {
      error = String(e);
    }
  }
  const skip = () => ((error = ""), at++);
</script>

<div class="deep">
  <div class="dots" role="progressbar" aria-valuenow={Math.min(at + 1, ORDER.length)} aria-valuemin={1} aria-valuemax={ORDER.length} aria-label={t("Smart clean")}>
    {#each ORDER as o, i (o)}<i class:past={i < at} class:now={i === at}></i>{/each}
  </div>

  {#if !id}
    <div class="end">
      <Pig size={150} play="win" />
      <h1>{freed ? t("You got {size} back!", { size: bytes(freed) }) : t("All done!")}</h1>
      <button class="primary big" onclick={onclose}>{t("Done")}</button>
    </div>
  {:else}
    <div class="ask">
      {#key id}<Pig size={96} play={STEPS[id].pig} />{/key}
      <div class="what">
        <h1>{t(STEPS[id].title)}</h1>
        <p>{t(STEPS[id].note)}</p>
      </div>
      <p class="sum" title={found.ask ? t("Another {size} in big files, apps and leftovers, if you no longer need them.", { size: bytes(found.ask) }) : undefined}>
        <strong class="num">{bytes(found.sure)}</strong>{t(looking ? "can go so far…" : "can go")}
      </p>
    </div>
    {#if error}<p class="msg err" role="alert">{error}</p>{/if}

    {#if !list}
      <div class="listbox empty">
        {t("Looking…")}
        {#if id === "dupes" && reading}<div class="meter"><span style="width:{reading.total ? (reading.read / reading.total) * 100 : 0}%"></span></div>{/if}
      </div>
    {:else}
      <ul class="listbox" use:dragPick={{ has: (k) => picked.has(k), set: (k, on) => (picked = withKeys(picked, k, on)) }}>
        {#each list as i (i.key)}
          {@const kept = id !== "cache" && id !== "bin" && isKept(i.key)}
          <li class="row" class:on={picked.has(i.key)} class:kept data-pick={i.app || kept ? undefined : i.key} oncontextmenu={(e) => i.dir !== undefined && (e.preventDefault(), onmenu(e, i.key, i.dir))}>
            {#if !i.app}<input type="checkbox" checked={picked.has(i.key)} disabled={kept} onchange={(e) => (picked = withKeys(picked, [i.key], e.currentTarget.checked))} aria-label={t("Pick {name}", { name: i.name })} />{/if}
            {#if i.icon}<Icon src={i.icon} size={24} />{/if}
            <span class="name" title={i.key}>{i.name}{#if i.note}<small>{i.note}</small>{/if}</span>
            <span class="sz num">{bytes(i.size)}</span>
            {#if i.app}<button disabled={kept || started.has(i.key)} onclick={() => uninstall(i)}>{started.has(i.key) ? t("Started") : t("Uninstall")}</button>{/if}
            {#if id === "bin"}<button onclick={() => api.openBin()}>{t("Look inside")}</button>{/if}
            {#if id !== "cache" && id !== "bin"}<StarLock path={i.key} onkeep={() => (picked = withKeys(picked, [i.key], false))} />{/if}
          </li>
        {/each}
      </ul>
    {/if}

    <div class="do">
      <button class="plain" onclick={onclose}>{t("Stop here")}</button>
      <span class="grow">{#if list?.[0]?.dir !== undefined}{t("Right click one to see where it is.")}{/if}</span>
      {#if id === "apps" && list}
        <button class="primary big" onclick={skip}>{t("Next")}</button>
      {:else}
        <button class="big" disabled={busy} onclick={skip}>{t("Skip")}</button>
        <button class="primary big" disabled={busy || !chosen.length} onclick={remove}>{busy ? t("Working…") : size ? t("Delete {size}", { size: bytes(size) }) : t("Delete")}</button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .deep {
    flex: 1;
    min-height: 0;
    width: min(760px, 100%);
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 16px;
    padding: 8px 0;
  }
  .dots {
    display: flex;
    gap: 6px;
  }
  .dots i {
    flex: 1;
    height: 5px;
    border-radius: 3px;
    background: var(--surface-3);
    transition: background 0.3s;
  }
  .dots .past {
    background: color-mix(in srgb, var(--accent) 45%, var(--surface-3));
  }
  .dots .now {
    background: var(--accent);
  }
  .ask {
    display: flex;
    align-items: center;
    gap: 20px;
  }
  h1 {
    margin: 0;
    font-size: 28px;
    font-weight: 500;
    letter-spacing: -0.03em;
  }
  p {
    margin: 6px 0 0;
    color: var(--muted);
  }
  .err {
    color: var(--danger);
  }
  .listbox.empty {
    display: grid;
    place-content: center;
    gap: 14px;
  }
  .listbox .meter {
    width: 260px;
  }
  .do {
    display: flex;
    gap: 8px;
  }
  .what {
    flex: 1;
  }
  .sum {
    margin: 0;
    text-align: right;
  }
  .sum strong {
    display: block;
    font-size: 26px;
    font-weight: 500;
    color: var(--accent);
  }
  .grow {
    flex: 1;
    align-self: center;
    font-size: 13px;
    color: var(--muted);
  }
  .plain {
    border: 0;
    background: none;
    color: var(--muted);
  }
  .end {
    flex: 1;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 18px;
  }
</style>

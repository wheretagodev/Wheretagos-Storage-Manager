<script lang="ts">
  import { onMount } from "svelte";
  import { api, type Lesson, type Settings } from "$lib/api";
  import { CLOUD_LABEL } from "$lib/cloud";
  import CloudIcon from "$lib/CloudIcon.svelte";
  import { keep, toggle } from "$lib/keep.svelte";
  import WhereTo from "$lib/WhereTo.svelte";
  import { place } from "$lib/format";
  import { prefs, savePrefs, t, type Frame, type Lang, type Theme } from "$lib/prefs.svelte";
  import Select from "$lib/Select.svelte";

  let { onclose }: { onclose: () => void } = $props();
  let s = $state<Settings | null>(null);
  let error = $state("");

  let root = $state("");
  let asking = $state(false);
  let lessons = $state<Lesson[]>([]);
  const loadLessons = () => api.lessons().then((l) => (lessons = l));
  const loadRoot = () => api.sortRoot().then((r) => (root = r.folder));

  onMount(async () => {
    loadRoot();
    loadLessons();
    s = await api.settings();
  });

  async function save() {
    if (!s) return;
    try {
      await api.setSettings($state.snapshot(s));
      error = "";
    } catch (e) {
      error = String(e);
    }
  }

  async function addFolder() {
    const f = await api.pickFolder().catch(() => null);
    if (f && !keep.locked.includes(f)) toggle("locked", f);
  }

  const themes: [Theme, string][] = [
    ["system", "Like Windows"],
    ["light", "Light"],
    ["dark", "Night"],
  ];
  const frames: [Frame, string][] = [
    ["normal", "Normal"],
    ["borderless", "Borderless"],
    ["full", "Full screen (F11)"],
  ];
  const langs: [Lang, string][] = [
    ["en", "English"],
    ["es", "Español"],
  ];
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && !asking && onclose()} />

<div class="scrim" role="presentation" onclick={onclose}></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="settings-title">
  <header>
    <h2 id="settings-title">{t("Settings")}</h2>
    <button class="x" aria-label={t("Close")} onclick={onclose}>✕</button>
  </header>

  <section>
    <h3>{t("Look")}</h3>
    <div class="field">
      <span>{t("Theme")}</span>
      <div class="seg" role="radiogroup">
        {#each themes as [id, label]}
          <button role="radio" aria-checked={prefs.theme === id} onclick={() => ((prefs.theme = id), savePrefs())}>{t(label)}</button>
        {/each}
      </div>
    </div>
    <div class="field">
      <span>{t("Window")}</span>
      <div class="seg" role="radiogroup">
        {#each frames as [id, label]}
          <button role="radio" aria-checked={prefs.frame === id} onclick={() => ((prefs.frame = id), savePrefs())}>{t(label)}</button>
        {/each}
      </div>
    </div>
    <div class="field">
      <span>{t("Language")}</span>
      <div class="seg" role="radiogroup">
        {#each langs as [id, label]}
          <button role="radio" aria-checked={prefs.lang === id} onclick={() => ((prefs.lang = id), savePrefs())}>{label}</button>
        {/each}
      </div>
    </div>
    <label class="field check">
      <input type="checkbox" bind:checked={prefs.paths} onchange={savePrefs} />
      <span>{t("Show full Windows paths (C:\\Users\\…)")}</span>
    </label>
    <div class="field">
      <span>{t("Favourite cloud")}</span>
      <div class="seg" role="radiogroup">
        {#each ["google", "onedrive"] as const as c}
          <button class="cloud" role="radio" aria-checked={prefs.cloud === c} onclick={() => ((prefs.cloud = c), savePrefs())}><CloudIcon provider={c} size={14} />{CLOUD_LABEL[c]}</button>
        {/each}
      </div>
    </div>
  </section>

  <section>
    <h3>{t("Sort files")}</h3>
    <div class="field"><span>{t("Goes to")}<br /><code>{root}</code></span><button onclick={() => (asking = true)}>{t("Change")}</button></div>
    <p class="help">{t("Move a sorted file to another folder and files like it go there too.")}</p>
    {#each lessons as l (JSON.stringify(l.what))}
      <div class="field">
        <span title={l.to}>{l.what.by === "name" ? `${l.what.start}…` : t("{ext} from {site}", { ext: l.what.ext.toUpperCase(), site: l.what.site })} → {place(l.to)}</span>
        <button onclick={() => api.lessonForget($state.snapshot(l)).then(loadLessons, (e) => (error = String(e)))}>{t("Forget")}</button>
      </div>
    {/each}
  </section>
  {#if asking}<WhereTo onclose={() => (asking = false)} onpick={() => ((asking = false), loadRoot())} />{/if}

  <section>
    <h3>{t("Leave alone")}</h3>
    <p class="help">{t("The app never moves or deletes anything in these places.")}</p>
    {#each keep.locked as f (f)}
      <div class="field"><span title={f}>{place(f)}</span><button onclick={() => toggle("locked", f)}>{t("Unlock")}</button></div>
    {/each}
    <button onclick={addFolder}>+ {t("Add a folder")}</button>
  </section>

  <section>
    <h3>{t("Clean up")}</h3>
    <label class="field">
      <span>{t("Suggest things unused for")}</span>
      <Select bind:value={prefs.staleMonths} options={[3, 6, 12, 24].map((m) => [m, t("{n} months", { n: m })])} onchange={savePrefs} />
    </label>
  </section>

  {#if s}
    <section>
      <h3>{t("Background")}</h3>
      <label class="field check">
        <input type="checkbox" bind:checked={s.autosort} onchange={() => ((s!.tray ||= s!.autosort), save())} />
        <span>{t("Tidy Downloads by itself: a day after they arrive, files go to their folder")}</span>
      </label>
      <label class="field check">
        <input type="checkbox" bind:checked={s.alerts} onchange={save} />
        <span>{t("Warn me when a drive is almost full")}</span>
      </label>
      <label class="field sub">
        <span>{t("Below")}</span>
        <Select bind:value={s.alertGb} options={[5, 10, 20, 50].map((g) => [g, `${g} GB`])} onchange={save} disabled={!s.alerts} />
        <span>{t("or")}</span>
        <Select bind:value={s.alertShare} options={[0.05, 0.1, 0.15, 0.2].map((v) => [v, `${v * 100}%`])} onchange={save} disabled={!s.alerts} />
        <span>{t("free")}</span>
      </label>
      <label class="field check">
        <input type="checkbox" bind:checked={s.tray} onchange={save} />
        <span>{t("Keep running in the tray when the window is closed")}</span>
      </label>
      <label class="field check">
        <input type="checkbox" bind:checked={s.autostart} onchange={save} />
        <span>{t("Start with Windows (in the tray)")}</span>
      </label>
      <label class="field check" title={t("Asks GitHub for the newest version. Nothing about you or your files is sent.")}>
        <input type="checkbox" bind:checked={s.updates} onchange={save} />
        <span>{t("Update by itself")}</span>
      </label>
    </section>
  {/if}
  {#if error}<p class="msg err">{error}</p>{/if}
  <p class="about">Wheretago's Storage Manager · MIT · {t("Everything runs on this PC. Only what you send to an AI leaves it, and only when you ask it to sort.")}</p>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    background: color-mix(in srgb, #000 45%, transparent);
    z-index: 50;
  }
  .dialog {
    position: fixed;
    z-index: 51;
    top: 50%;
    left: 50%;
    translate: -50% -50%;
    width: min(520px, calc(100vw - 32px));
    max-height: calc(100vh - 48px);
    overflow: auto;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 14px;
    padding: 18px 20px;
    box-shadow: 0 24px 60px color-mix(in srgb, #000 35%, transparent);
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  h2 {
    margin: 0;
    font-size: 18px;
    font-weight: 500;
  }
  .x {
    border: 0;
    background: none;
    color: var(--muted);
    font-size: 15px;
    padding: 6px 8px;
  }
  section {
    margin-top: 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  h3 {
    margin: 0;
    font: 500 11px/1 var(--mono);
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--faint);
  }
  .field {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    font-size: 13px;
  }
  .help {
    margin: 0;
    font-size: 12px;
    color: var(--muted);
  }
  .cloud {
    display: flex;
    align-items: center;
    gap: 7px;
  }
  .check {
    justify-content: flex-start;
  }
  .sub {
    justify-content: flex-start;
    padding-left: 26px;
    color: var(--muted);
  }
  .about {
    margin: 18px 0 0;
    font-size: 11px;
    color: var(--faint);
  }
</style>

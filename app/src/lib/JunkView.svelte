<script lang="ts">
  import { onMount } from "svelte";
  import { api, type JunkView } from "$lib/api";
  import { bytes, count } from "$lib/format";
  import { feedPig } from "$lib/meal.svelte";
  import { t } from "$lib/prefs.svelte";

  let data = $state<JunkView | null>(null);
  let picked = $state(new Set<string>());
  let busy = $state(false);
  let confirming = $state(false);
  let message = $state("");
  let failed = $state(false);

  async function load() {
    data = await api.junk();
    picked = new Set(data.spots.filter((s) => !s.admin || data!.admin).map((s) => s.id));
  }
  onMount(() => {
    load().catch((e) => ((message = String(e)), (failed = true)));
  });

  const pickedSize = $derived(data?.spots.filter((s) => picked.has(s.id)).reduce((n, s) => n + s.size, 0) ?? 0);

  function toggle(id: string) {
    const next = new Set(picked);
    if (!next.delete(id)) next.add(id);
    picked = next;
    confirming = false;
  }

  async function clean() {
    busy = true;
    confirming = false;
    try {
      const c = await api.junkClean([...picked]);
      failed = false;
      feedPig(c.freed, t("freed"));
      message = t("Freed {size} ({n} files). {k} files in use were left alone.", { size: bytes(c.freed), n: count(c.removed), k: count(c.skipped) });
      await load();
    } catch (e) {
      failed = true;
      message = String(e);
    }
    busy = false;
  }

  async function emptyBin() {
    try {
      await api.emptyBin();
      await load();
    } catch (e) {
      failed = true;
      message = String(e);
    }
  }
</script>

<div class="panel-bar">
  <span class="grow num">{t("{n} picked", { n: picked.size })} · {bytes(pickedSize)}</span>
  {#if confirming}
    <button onclick={() => (confirming = false)}>{t("Cancel")}</button>
    <button class="danger" disabled={busy} onclick={clean}>{t("Yes, delete {size} for good", { size: bytes(pickedSize) })}</button>
  {:else}
    <button class="primary" disabled={!picked.size || busy} onclick={() => (confirming = true)}>{busy ? t("Cleaning…") : t("Clean")}</button>
  {/if}
</div>
{#if message}<p class="msg" class:err={failed} role="status">{message}</p>{/if}

<ul class="listbox">
  {#if !data}
    <li class="empty">{t("Measuring caches…")}</li>
  {:else}
    {#each data.spots as s (s.id)}
      {@const locked = s.admin && !data.admin}
      <li>
        <label class="row" class:on={picked.has(s.id)} title={s.paths.join("\n")}>
          <input type="checkbox" checked={picked.has(s.id)} disabled={locked} onchange={() => toggle(s.id)} />
          <span class="name">
            {t(s.label)}
            <small>{t(s.note)}</small>
            {#if locked}<small class="faint">{t("Needs the app to run as administrator.")}</small>{/if}
          </span>
          <span class="sz num">{bytes(s.size)}</span>
        </label>
      </li>
    {/each}
    <li>
      <div class="row">
        <span class="box"></span>
        <span class="name">
          {t("Recycle Bin")}
          <small>{t("{n} items. Windows asks before emptying it.", { n: count(data.bin[1]) })}</small>
        </span>
        <span class="sz num">{bytes(data.bin[0])}</span>
        <button onclick={() => api.openBin()}>{t("Look inside")}</button>
        <button disabled={!data.bin[1]} onclick={emptyBin}>{t("Empty")}</button>
      </div>
    </li>
  {/if}
</ul>

<style>
  .box {
    width: 16px;
    flex: none;
  }
</style>

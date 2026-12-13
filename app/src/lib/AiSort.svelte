<script lang="ts">
  // An AI sorts by what files are for. It sees file names only, and its answer is shown before anything moves.
  import { onMount } from "svelte";
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { api, type AiReady, type Move } from "$lib/api";
  import { count } from "$lib/format";
  import { prefs, t } from "$lib/prefs.svelte";
  import Pig from "$lib/Pig.svelte";

  let { onplan }: { onplan: (plan: Move[]) => void } = $props();

  let ready = $state<AiReady | null>(null);
  let asking = $state("");
  let chat = $state(false);
  let copied = $state(false);
  let answer = $state("");
  let error = $state("");
  const fail = (e: unknown) => (error = String(e));

  /** The first lines of documents go along with the names. */
  let deep = $state(false);
  function read(next: boolean) {
    deep = next;
    ready = null;
    copied = false;
    api.aiReady(prefs.lang, next).then((r) => next === deep && (ready = r), fail);
  }
  onMount(() => read(false));

  async function run(tool: [string, string]) {
    error = "";
    asking = tool[1];
    try {
      onplan(await api.aiRun(tool[0], ready!.question));
    } catch (e) {
      fail(e);
    }
    asking = "";
  }
  async function copy() {
    await navigator.clipboard.writeText(ready!.question).then(() => (copied = true), fail);
  }
  const use = () => ((error = ""), api.aiAnswer(answer).then(onplan, fail));
</script>

<div class="ai">
  <Pig size={96} play={asking ? "magnify" : "idea"} every={asking ? 2600 : 0} />
  {#if asking}
    <h2>{t("{name} is sorting your files…", { name: asking })}</h2>
    <p>{t("This can take a minute or two.")}</p>
  {:else if !chat}
    <h2>{t("Sort by what files are for")}</h2>
    <p>{t("School work, official documents, receipts… An AI puts your {n} loose files in folders.", { n: ready ? count(ready.files) : "…" })}</p>
    <div class="seg" role="radiogroup" aria-label={t("What the AI sees")}>
      <button role="radio" aria-checked={!deep} onclick={() => read(false)}>{t("Names only")}</button>
      <button role="radio" aria-checked={deep} onclick={() => read(true)}>{t("Deep: first lines too")}</button>
    </div>
    <p class="sees">{t(deep ? "The AI also gets how each document starts and the site it came from. Long numbers and e-mails are hidden." : "The AI gets file names, nothing else.")}</p>
    {#if error}<p class="msg err" role="alert">{error}</p>{/if}
    <div class="do">
      {#each ready?.tools ?? [] as tool (tool[0])}<button class="primary big" disabled={!ready?.files} onclick={() => run(tool)}>{t("Ask {name}", { name: tool[1] })}</button>{/each}
      <button class="big" class:primary={!ready?.tools.length} disabled={!ready?.files} onclick={() => ((chat = true), (error = ""))}>{t("Use any AI chat, free")}</button>
    </div>
  {:else}
    <ol>
      <li>
        <span>{t("Copy the question, or drop the file, into ChatGPT, Gemini, Claude…")}</span>
        <div class="do">
          <button class:primary={!copied} onclick={copy}>{t(copied ? "Copied" : "Copy the question")}</button>
          <button onclick={() => api.aiFile(ready!.question).then(revealItemInDir).catch(fail)}>{t("Show the file")}</button>
        </div>
      </li>
      <li>
        <span>{t("Paste its answer here")}</span>
        <textarea bind:value={answer} rows="6" placeholder={t("School work: 1, 4, 10-12")} aria-label={t("Paste its answer here")}></textarea>
      </li>
    </ol>
    {#if error}<p class="msg err" role="alert">{t(error)}</p>{/if}
    <div class="do">
      <button onclick={() => (chat = false)}>{t("Back")}</button>
      <button class="primary" disabled={!answer.trim()} onclick={use}>{t("See the folders")}</button>
    </div>
  {/if}
</div>

<style>
  .ai {
    flex: 1;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 14px;
    padding: 20px;
    text-align: center;
    border: 1px dashed var(--line);
    border-radius: var(--r-lg);
  }
  h2 {
    margin: 0;
    font-size: 20px;
    font-weight: 600;
    letter-spacing: -0.02em;
  }
  p {
    margin: 0;
    max-width: 460px;
    line-height: 1.5;
    color: var(--muted);
  }
  .sees {
    min-height: 3em;
    font-size: 13px;
  }
  .err {
    color: var(--danger);
  }
  .do {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 8px;
  }
  ol {
    display: grid;
    gap: 18px;
    width: min(520px, 100%);
    margin: 0;
    padding: 0 0 0 20px;
    text-align: left;
  }
  li span {
    display: block;
    margin-bottom: 10px;
  }
  li .do {
    justify-content: flex-start;
  }
  textarea {
    width: 100%;
    padding: 10px 12px;
    font: 400 13px/1.5 var(--mono);
    color: var(--ink);
    background: var(--surface-2);
    border: 1px solid var(--line);
    border-radius: var(--r);
    resize: vertical;
  }
</style>

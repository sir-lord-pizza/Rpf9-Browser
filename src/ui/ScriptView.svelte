<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { app, type ViewPart } from '../lib/app.svelte';
  import { csharp } from '../lib/csharp.svelte';
  import { bytes, download } from '../lib/format';
  import { scripts } from '../lib/scripts.svelte';
  import type { TreeNode } from '../lib/tree';
  import Icon from './Icon.svelte';
  import TextView from './TextView.svelte';

  let { listing, node }: { listing: ViewPart; node: TreeNode } = $props();

  type Tab = 'code' | 'cs' | 'asm';
  type Written = { data: Uint8Array; notices: string[]; about: string[] };
  const EXTENSION = { code: 'c', cs: 'cs', asm: 'asm' };

  const saved = localStorage.getItem('scriptTab') as Tab;
  let tab = $state<Tab>(saved in EXTENSION ? saved : 'cs');
  let done = $state.raw<{ code?: Written; cs?: Written }>({});
  let errors = $state.raw<{ code?: string; cs?: string }>({});
  let help = $state(false);
  const tokens = { code: 0, cs: 0 };

  let now = $derived(tab === 'asm' ? undefined : done[tab]);
  let error = $derived(tab === 'asm' ? undefined : errors[tab]);
  let shown = $derived(tab === 'asm' ? listing.data : now?.data);
  let status = $derived(tab === 'cs' ? csharp.status : scripts.status);

  async function write(t: 'code' | 'cs'): Promise<Written | null> {
    if (t === 'cs') return csharp.code(node);
    const r = await scripts.code(node);
    return r && { data: r.data, notices: r.notice ? [r.notice] : [], about: [] };
  }

  async function load(t: 'code' | 'cs') {
    const my = ++tokens[t];
    done = { ...done, [t]: undefined };
    errors = { ...errors, [t]: undefined };
    try {
      const r = await write(t);
      if (my === tokens[t] && r) done = { ...done, [t]: r };
    } catch (e) {
      if (my === tokens[t]) errors = { ...errors, [t]: (e as Error).message };
    }
    if (my === tokens[t]) busy[t] = false;
  }

  const busy = { code: false, cs: false };

  $effect(() => {
    void [scripts.version, csharp.version];
    const t = tab;
    if (t === 'asm') return;
    untrack(() => {
      if (done[t] || busy[t]) return;
      busy[t] = true;
      void load(t);
    });
  });

  const seen = { code: scripts.version, cs: csharp.version };
  $effect.pre(() => {
    const versions = { code: scripts.version, cs: csharp.version };
    for (const t of ['code', 'cs'] as const) {
      if (versions[t] === seen[t]) continue;
      seen[t] = versions[t];
      tokens[t]++;
      busy[t] = false;
      done = { ...untrack(() => done), [t]: undefined };
    }
  });

  // the way back can go to a place in the other tab
  $effect.pre(() => {
    const j = app.jumpTo;
    if (j?.node === node && j.tab && untrack(() => tab) !== j.tab) pick(j.tab);
  });

  onDestroy(() => {
    tokens.code++;
    tokens.cs++;
  });

  function pick(t: Tab) {
    tab = t;
    localStorage.setItem('scriptTab', t);
  }

  function showBetter() {
    const better = csharp.showBetter();
    if (better) done = { ...done, cs: better };
  }

  function save() {
    if (shown) download(`${node.name.replace(/[\\/:*?"<>|]/g, '_')}.${EXTENSION[tab]}`, shown as BlobPart, 'text/plain');
  }
</script>

<div class="sv">
  <div class="bar">
    <div class="pills">
      <button class:on={tab === 'cs'} onclick={() => pick('cs')}>C#</button>
      <button class:on={tab === 'code'} onclick={() => pick('code')} title="The decompiler that this page used before C#">Code (old)</button>
      <button class:on={tab === 'asm'} onclick={() => pick('asm')}>Instructions</button>
    </div>
    {#if shown}<span class="muted size">{bytes(shown.length)}</span>{/if}
    <span class="grow"></span>
    {#if now?.about.length}<button class="btn small" onclick={() => (help = !help)} aria-expanded={help} title="What the words in this code mean"><Icon name="info" size={13} />Explain</button>{/if}
    <button class="btn small" onclick={save} disabled={!shown}><Icon name="download" size={13} />Save as .{EXTENSION[tab]}</button>
  </div>
  {#each now?.notices ?? [] as notice (notice)}
    <div class="notice"><Icon name="alert" size={13} />{notice}</div>
  {/each}
  {#if tab === 'cs' && now && csharp.better}
    <div class="notice better" role="status">
      {#if csharp.better === 'working' || csharp.better === 'adding'}
        <Icon name="spinner" size={13} />Making a better version of this code in the background. The first time, that takes a minute or two for each archive. You can read on.
        <span class="grow"></span>{#if csharp.better === 'working'}<button class="btn small" onclick={() => csharp.stopBetter()}>Stop</button>{/if}
      {:else if csharp.better === 'made'}
        <Icon name="check" size={13} />A better version of this code is ready. The place where you are reading can move.
        <span class="grow"></span><button class="btn small" onclick={showBetter}>Show the better version</button>
      {:else}
        <Icon name="info" size={13} />{csharp.better === 'failed' ? 'The better version of this code could not be made. This version still works.' : 'A better version of this code is possible. Your computer needs a minute or two and about 2 GB of free memory for it, one time for each archive.'}
        <span class="grow"></span><button class="btn small" onclick={() => csharp.makeBetter(node)}>{csharp.better === 'failed' ? 'Try again' : 'Make the better version'}</button>
      {/if}
    </div>
  {/if}
  {#if help && now?.about.length}
    <div class="help">
      <p>The game does not keep everything of its original code. These are the notes of the decompiler of <a href="https://github.com/ragetools/openrage" target="_blank" rel="noreferrer">OpenRage</a> on how to read this script.</p>
      <ul>
        {#each now.about as line, i (i)}<li>{line}</li>{/each}
      </ul>
    </div>
  {/if}
  {#if tab === 'asm'}
    <TextView data={listing.data} {node} lang="asm" />
  {:else if now}
    {#key tab}<TextView data={now.data} {node} lang={tab === 'cs' ? 'c#' : 'c'} code={tab === 'cs' ? 'cs' : 'code'} />{/key}
  {:else if error}
    <div class="blank">
      <Icon name="alert" size={24} />
      <p>{error}</p>
      <button class="btn" onclick={() => tab !== 'asm' && load(tab)}>Try again</button>
    </div>
  {:else}
    <div class="blank muted">
      <Icon name="spinner" size={20} />
      <p>{status || 'Reading the script'}</p>
      <p class="small">
        {#if tab === 'cs'}The first time, the decompiler and its lists of names are downloaded. That is about 12 MB.
        {:else}The first script of an archive takes longer, because scripts use parts of each other. After that, the other scripts open fast.{/if}
      </p>
    </div>
  {/if}
</div>

<style>
  .sv {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--line);
    font-size: 12px;
  }
  .grow {
    flex: 1;
  }
  .size {
    white-space: nowrap;
  }
  .pills {
    display: flex;
    gap: 4px;
  }
  .pills button {
    border: 1px solid var(--line);
    background: var(--bg-2);
    color: var(--fg-1);
    border-radius: 6px;
    padding: 3px 9px;
    font-size: 12px;
  }
  .pills button.on {
    border-color: var(--accent-line);
    background: var(--accent-bg);
    color: var(--fg);
  }
  .notice {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--line);
    background: var(--amber-bg);
    color: var(--amber);
    font-size: 12px;
  }
  .notice.better {
    background: var(--bg-2);
    color: var(--fg-1);
  }
  .help {
    max-height: 40%;
    overflow: auto;
    padding: 10px 16px;
    border-bottom: 1px solid var(--line);
    background: var(--bg-2);
    color: var(--fg-1);
    font-size: 12px;
    line-height: 1.5;
  }
  .help p {
    margin: 0 0 8px;
  }
  .help ul {
    margin: 0;
    padding-left: 18px;
  }
  .help li {
    margin-bottom: 4px;
    overflow-wrap: anywhere;
  }
  .blank {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    padding: 30px;
    text-align: center;
  }
  .blank p {
    margin: 0;
    max-width: 360px;
  }
  .small {
    font-size: 12px;
  }
</style>

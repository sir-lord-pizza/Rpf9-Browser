<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import type { ViewPart } from '../lib/parts';
  import { csharp, type CsCode } from '../lib/csharp.svelte';
  import { bytes, download, fileName } from '../lib/format';
  import type { TreeNode } from '../lib/tree';
  import Icon from './Icon.svelte';
  import TextView from './TextView.svelte';

  let { listing, node }: { listing: ViewPart; node: TreeNode } = $props();

  type Tab = 'cs' | 'asm';

  let tab = $state<Tab>(localStorage.getItem('scriptTab') === 'asm' ? 'asm' : 'cs');
  let done = $state.raw<CsCode | undefined>();
  let error = $state('');
  let help = $state(false);
  let turn = 0;
  let busy = false;

  let now = $derived(tab === 'cs' ? done : undefined);
  let shown = $derived(tab === 'asm' ? listing.data : now?.data);

  async function load() {
    const my = ++turn;
    busy = true;
    done = undefined;
    error = '';
    try {
      const code = await csharp.code(node);
      if (my === turn && code) done = code;
    } catch (e) {
      if (my === turn) error = (e as Error).message;
    }
    if (my === turn) busy = false;
  }

  let seen = csharp.version;
  $effect(() => {
    const { version } = csharp;
    if (tab === 'asm') return;
    untrack(() => {
      if (version === seen && (done || busy)) return;
      seen = version;
      void load();
    });
  });

  // links and the way back go to places in the C# code
  $effect.pre(() => {
    const j = app.jumpTo;
    if (j?.node === node && j.exact && untrack(() => tab) !== 'cs') pick('cs');
  });

  onDestroy(() => {
    turn++;
  });

  function pick(t: Tab) {
    tab = t;
    localStorage.setItem('scriptTab', t);
  }

  function showBetter() {
    const better = csharp.showBetter();
    if (better) done = better;
  }

  function save() {
    if (shown) download(`${fileName(node.name)}.${tab}`, shown as BlobPart, 'text/plain');
  }
</script>

<div class="sv">
  <div class="bar">
    <div class="pills">
      <button class={{ on: tab === 'cs' }} onclick={() => pick('cs')}>C#</button>
      <button class={{ on: tab === 'asm' }} onclick={() => pick('asm')}>Instructions</button>
    </div>
    {#if shown}<span class="muted size">{bytes(shown.length)}</span>{/if}
    <span class="grow"></span>
    {#if now?.about.length}<button class="btn small" onclick={() => (help = !help)} aria-expanded={help} title="What the words in this code mean"><Icon name="info" size={13} />Explain</button>{/if}
    <button class="btn small" onclick={save} disabled={!shown}><Icon name="download" size={13} />Save as .{tab}</button>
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
    <TextView data={listing.data} {node} part="asm" lang="asm" />
  {:else if now}
    <TextView data={now.data} {node} lang="c#" isCs />
  {:else if error}
    <div class="blank">
      <Icon name="alert" size={24} />
      <p>{error}</p>
      <button class="btn" onclick={load}>Try again</button>
    </div>
  {:else}
    <div class="blank muted">
      <Icon name="spinner" size={20} />
      <p>{csharp.status || 'Reading the script'}</p>
      <p class="small">The first time, the decompiler and its lists of names are downloaded. That is about 12 MB.</p>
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

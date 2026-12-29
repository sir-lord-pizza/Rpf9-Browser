<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import type { ViewPart } from '../lib/app.svelte';
  import { bytes, download } from '../lib/format';
  import { scripts } from '../lib/scripts.svelte';
  import type { TreeNode } from '../lib/tree';
  import Icon from './Icon.svelte';
  import TextView from './TextView.svelte';

  let { listing, node }: { listing: ViewPart; node: TreeNode } = $props();

  let tab = $state<'code' | 'asm'>(localStorage.getItem('scriptTab') === 'asm' ? 'asm' : 'code');
  let code = $state.raw<Uint8Array | null>(null);
  let notice = $state('');
  let error = $state('');
  let token = 0;

  let shown = $derived(tab === 'code' ? code : listing.data);

  async function load() {
    const my = ++token;
    code = null;
    error = '';
    try {
      const r = await scripts.code(node);
      if (my !== token || !r) return;
      notice = r.notice;
      code = r.data;
    } catch (e) {
      if (my === token) error = (e as Error).message;
    }
  }

  $effect(() => {
    void scripts.version;
    if (tab === 'code') untrack(() => !code && void load());
  });

  let seen = scripts.version;
  $effect.pre(() => {
    if (scripts.version !== seen) {
      seen = scripts.version;
      token++;
      code = null;
    }
  });

  onDestroy(() => token++);

  function pick(t: 'code' | 'asm') {
    tab = t;
    localStorage.setItem('scriptTab', t);
  }

  function save() {
    if (shown) download(`${node.name.replace(/[\\/:*?"<>|]/g, '_')}.${tab === 'code' ? 'c' : 'asm'}`, shown as BlobPart, 'text/plain');
  }
</script>

<div class="sv">
  <div class="bar">
    <div class="pills">
      <button class:on={tab === 'code'} onclick={() => pick('code')}>Code</button>
      <button class:on={tab === 'asm'} onclick={() => pick('asm')}>Instructions</button>
    </div>
    {#if shown}<span class="muted">{bytes(shown.length)}</span>{/if}
    <span class="grow"></span>
    <button class="btn small" onclick={save} disabled={!shown}><Icon name="download" size={13} />Save as .{tab === 'code' ? 'c' : 'asm'}</button>
  </div>
  {#if tab === 'code' && notice && code}
    <div class="notice"><Icon name="alert" size={13} />{notice}</div>
  {/if}
  {#if tab === 'asm'}
    <TextView data={listing.data} {node} lang="asm" />
  {:else if code}
    <TextView data={code} {node} lang="c" links />
  {:else if error}
    <div class="blank">
      <Icon name="alert" size={24} />
      <p>{error}</p>
      <button class="btn" onclick={load}>Try again</button>
    </div>
  {:else}
    <div class="blank muted">
      <Icon name="spinner" size={20} />
      <p>{scripts.status || 'Reading the script'}</p>
      <p class="small">The first script of an archive takes longer, because scripts use parts of each other. After that, the other scripts open fast.</p>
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

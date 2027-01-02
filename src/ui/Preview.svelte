<script lang="ts">
  import { untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { extract } from '../lib/extract.svelte';
  import { bytes, count, download } from '../lib/format';
  import { extOf, looksLikeText, viewKindByName, type ViewKind } from '../lib/kinds';
  import { isContainer, pathOf, type TreeNode } from '../lib/tree';
  import HexView from './HexView.svelte';
  import Icon from './Icon.svelte';
  import { describe, describeContent } from '../lib/filetypes';
  import { iconFor } from './icons';
  import InfoView from './InfoView.svelte';
  import TextureView from './TextureView.svelte';
  import TextView from './TextView.svelte';
  import ConvertedView from './ConvertedView.svelte';
  import ScriptView from './ScriptView.svelte';
  import ModelView from './ModelView.svelte';
  import VideoView from './VideoView.svelte';
  import type { ViewPart } from '../lib/parts';

  const AUTO_READ = 512 * 1024 * 1024;
  const SNIFF_LIMIT = 16 * 1024 * 1024;

  type Kind = ViewKind | 'archive' | 'container' | null;

  let n = $derived(app.file);
  type About = ReturnType<typeof describe>;
  // what the last file of each type turned out to be, so that the tabs do not jump while the next one is read
  const seen = new Map<string, { preview: boolean; about: About }>();
  let guess = $state.raw<{ preview: boolean; about: About }>({ preview: true, about: null });
  type Tab = 'preview' | 'hex' | 'info';
  const TABS: Tab[] = ['preview', 'info', 'hex'];

  function savedOrder(): Tab[] {
    try {
      const list = JSON.parse(localStorage.getItem('previewTabs') ?? '[]') as Tab[];
      return [...list.filter((t) => TABS.includes(t)), ...TABS.filter((t) => !list.includes(t))];
    } catch {
      return TABS;
    }
  }

  let order = savedOrder();
  let tab = $state<Tab>('info');
  let picked = false;
  let data = $state.raw<Uint8Array | null>(null);
  let loading = $state(false);
  let error = $state('');
  let kind = $state<Kind>(null);
  let imageUrl = $state('');
  let parts = $state.raw<ViewPart[]>([]);
  let converting = $state(false);
  let explainOpen = $state(localStorage.getItem('explainer') !== '0');
  let token = 0;

  let about = $derived(n ? (describe(n) ?? (parts[0] ? describeContent(parts[0].kind, parts[0].lang) : kind === null ? guess.about : null)) : null);
  let hasPreview = $derived(kind === null ? guess.preview : kind !== 'hex' && kind !== 'container');

  function baseKind(x: TreeNode): Kind {
    if (x.kind === 'texture') return 'texture';
    if (x.kind === 'archive') return 'archive';
    if (isContainer(x)) return 'container';
    const k = viewKindByName(x.name);
    if ((k === 'texture' || k === 'model') && !(x.row && x.row[9] > 0)) return null;
    return k;
  }

  $effect(() => {
    const x = n;
    untrack(() => reset(x));
  });

  $effect(() => {
    if (n?.kind === 'file' && kind !== null) seen.set(extOf(n.name), { preview: hasPreview, about });
  });

  function reset(x: TreeNode | null) {
    token++;
    picked = false;
    error = '';
    data = null;
    loading = false;
    if (imageUrl) URL.revokeObjectURL(imageUrl);
    imageUrl = '';
    parts = [];
    converting = false;
    if (!x) return;
    kind = baseKind(x);
    guess = seen.get(extOf(x.name)) ?? { preview: true, about: null };
    chooseTab();
    if ((kind === 'text' || kind === 'image') && x.size <= AUTO_READ) void load(x);
    else if (kind === null && x.size <= AUTO_READ) void convert(x);
    else if (kind === null) kind = 'hex';
  }

  // the hex tab can read a file while it is still being converted, so neither may cancel the other
  async function load(x: TreeNode) {
    const my = token;
    loading = true;
    try {
      const b = await app.read(x);
      if (my !== token) return;
      data = b;
      if (kind === null && !converting) {
        kind = looksLikeText(b) ? 'text' : 'hex';
        chooseTab();
      }
      if (kind === 'image') imageUrl = URL.createObjectURL(new Blob([b as BlobPart]));
    } catch (e) {
      if (my === token) error = (e as Error).message;
    } finally {
      if (my === token) loading = false;
    }
  }

  async function convert(x: TreeNode) {
    const my = token;
    converting = true;
    let found: ViewPart[] = [];
    try {
      found = await app.view(x);
    } catch (e) {
      if (my === token) error = (e as Error).message;
    }
    if (my !== token) return;
    converting = false;
    if (found.length) {
      parts = found;
      kind = 'view';
      chooseTab();
    } else if (x.size <= SNIFF_LIMIT) {
      error = '';
      await load(x);
    } else {
      error = '';
      kind = 'hex';
      chooseTab();
    }
  }

  function chooseTab() {
    const can = (t: Tab) => (t === 'preview' ? hasPreview : t === 'hex' ? kind !== 'container' : true);
    if (picked && can(tab)) return;
    tab = order.find(can) ?? 'info';
  }

  function pick(t: Tab) {
    picked = true;
    tab = t;
    order = [t, ...order.filter((x) => x !== t)];
    localStorage.setItem('previewTabs', JSON.stringify(order));
  }

  $effect(() => {
    void n;
    if (tab === 'hex') untrack(() => n && !data && !loading && n.size <= AUTO_READ && void load(n));
  });

  function toggleExplain() {
    explainOpen = !explainOpen;
    localStorage.setItem('explainer', explainOpen ? '1' : '0');
  }

  function copyPath() {
    if (n) void navigator.clipboard.writeText(pathOf(n));
  }

  async function downloadRaw() {
    if (!n) return;
    try {
      download(`${n.name}.raw`, (await app.read(n, true)) as BlobPart);
    } catch (e) {
      app.toast('error', (e as Error).message);
    }
  }

  function extractContainer() {
    if (n) extract.askNode(n);
  }
</script>

<div class="preview">
  {#if !n}
    <div class="blank">
      <Icon name="eye" size={28} />
      <p>Select a file to see it here.</p>
      <p class="muted">Text files get syntax colors, textures show as images, and every file has a hex view and its details.</p>
    </div>
  {:else}
    <div class="head">
      <span class="ico {n.kind}"><Icon name={iconFor(n)} size={18} /></span>
      <div class="title">
        <div class="nm" title={n.name}>{n.name}</div>
        <div class="path muted" title={pathOf(n)}>{pathOf(n)}</div>
      </div>
      <div class="actions">
        <button class="btn ghost small icon" onclick={copyPath} title="Copy path" aria-label="Copy path"><Icon name="copy" size={14} /></button>
        {#if isContainer(n)}
          <button class="btn small" onclick={extractContainer}><Icon name="download" size={13} />Extract</button>
        {:else}
          {#if n.row}
            <button class="btn ghost small" onclick={downloadRaw} title="The bytes as stored in the archive, still compressed and encrypted">Raw</button>
          {/if}
          <button class="btn small" onclick={() => n && extract.file(n)}><Icon name="download" size={13} />Download</button>
        {/if}
        <button class="btn ghost small icon" onclick={() => app.select(null)} title="Close (Esc)" aria-label="Close"><Icon name="x" size={15} /></button>
      </div>
    </div>
    {#if about}
      <div class={['about', { open: explainOpen }]}>
        <button class="about-head" onclick={toggleExplain} aria-expanded={explainOpen}>
          <Icon name="info" size={14} />
          <span class="about-title">{about.title}</span>
          <span class="about-hint muted">{explainOpen ? 'Hide' : 'What is this?'}</span>
          <span class="about-chev"><Icon name="chevron" size={12} /></span>
        </button>
        {#if explainOpen}<p>{about.text}</p>{/if}
      </div>
    {/if}
    <div class="tabs">
      {#if hasPreview}
        <button class={{ on: tab === 'preview' }} onclick={() => pick('preview')}>Preview</button>
      {/if}
      <button class={{ on: tab === 'info' }} onclick={() => pick('info')}>Details</button>
      {#if kind !== 'container'}
        <button class={{ on: tab === 'hex' }} onclick={() => pick('hex')}>Hex</button>
      {/if}
    </div>
    <div class="content">
      {#if tab === 'info'}
        <InfoView node={n} />
      {:else if tab === 'preview' && kind === 'texture'}
        <TextureView node={n} />
      {:else if tab === 'preview' && kind === 'model'}
        {#key n.id}<ModelView node={n} />{/key}
      {:else if tab === 'preview' && kind === 'video'}
        {#key n.id}<VideoView node={n} />{/key}
      {:else if tab === 'preview' && kind === 'view' && parts[0]?.lang === 'asm'}
        {#key n.id}<ScriptView listing={parts[0]} node={n} />{/key}
      {:else if tab === 'preview' && kind === 'view'}
        <ConvertedView {parts} node={n} />
      {:else if tab === 'preview' && kind === 'menu'}
        <div class="blank">
          <Icon name="store" size={28} />
          <p>This is a menu. Open it to see its scripts, pictures, clips, shapes and fonts.</p>
          <button class="btn primary" onclick={() => (app.menu = n)}><Icon name="open" size={14} />Open the menu</button>
          <p class="muted">You can also double click it in the list.</p>
        </div>
      {:else if tab === 'preview' && kind === 'archive'}
        <div class="blank">
          <Icon name="archive" size={28} />
          <p>This is a nested archive.</p>
          <button class="btn primary" onclick={() => n && app.navigate(n)}><Icon name="open" size={14} />Open it</button>
        </div>
      {:else if tab === 'preview' && converting}
        <div class="blank muted wait"><Icon name="spinner" size={20} />Reading the data</div>
      {:else if loading}
        <div class="blank muted wait"><Icon name="spinner" size={20} />Reading {bytes(n.size)}</div>
      {:else if error}
        <div class="blank"><Icon name="alert" size={24} /><p>{error}</p></div>
      {:else if !data}
        <div class="blank">
          <p>This file is {bytes(n.size)}. It is not opened by itself because it is very large.</p>
          <button class="btn" onclick={() => n && load(n)}>Open it anyway</button>
        </div>
      {:else if tab === 'hex'}
        <HexView {data} />
      {:else if kind === 'text'}
        <TextView {data} node={n} />
      {:else if kind === 'image' && imageUrl}
        <div class="img"><img src={imageUrl} alt={n.name} /></div>
      {:else}
        <HexView {data} />
      {/if}
    </div>
    <div class="foot muted">
      {#if data}{count(data.length)} bytes{:else}{bytes(n.size)}{/if}
    </div>
  {/if}
</div>

<style>
  .wait {
    animation: appear 0.1s 0.15s both;
  }
  @keyframes appear {
    from {
      opacity: 0;
    }
  }
  .preview {
    height: 100%;
    display: flex;
    flex-direction: column;
    min-width: 0;
    background: var(--bg-1);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 12px;
    border-bottom: 1px solid var(--line);
    min-height: 54px;
  }
  .ico {
    color: var(--fg-2);
  }
  .ico.archive {
    color: var(--accent);
  }
  .ico.texture,
  .ico.store {
    color: var(--teal);
  }
  .title {
    flex: 1;
    min-width: 0;
  }
  .nm {
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .path {
    font-size: 11.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    direction: rtl;
    text-align: left;
  }
  .actions {
    display: flex;
    gap: 6px;
  }
  .tabs {
    display: flex;
    gap: 2px;
    padding: 0 10px;
    border-bottom: 1px solid var(--line);
  }
  .tabs button {
    border: 0;
    background: none;
    color: var(--fg-2);
    padding: 8px 10px;
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
    font-weight: 500;
  }
  .tabs button:hover {
    color: var(--fg);
  }
  .tabs button.on {
    color: var(--fg);
    border-bottom-color: var(--accent);
  }
  .content {
    flex: 1;
    min-height: 0;
    position: relative;
    display: flex;
    flex-direction: column;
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
    color: var(--fg-1);
  }
  .blank p {
    margin: 0;
    max-width: 360px;
  }
  .blank :global(svg) {
    color: var(--fg-3);
  }
  .img {
    flex: 1;
    overflow: auto;
    display: grid;
    place-items: center;
    padding: 16px;
    background: repeating-conic-gradient(#1b1824 0 25%, #15121d 0 50%) 0 0 / 20px 20px;
  }
  .img img {
    max-width: 100%;
  }
  .about {
    border-bottom: 1px solid var(--line);
    background: linear-gradient(180deg, rgba(255, 95, 162, 0.05), transparent);
  }
  .about-head {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    border: 0;
    background: none;
    padding: 8px 12px;
    text-align: left;
    color: var(--fg);
  }
  .about-head :global(svg) {
    color: var(--accent-2);
  }
  .about-title {
    font-weight: 600;
    font-size: 12.5px;
  }
  .about-hint {
    flex: 1;
    font-size: 11.5px;
  }
  .about-chev {
    color: var(--fg-3);
    transition: transform 0.12s;
  }
  .about.open .about-chev {
    transform: rotate(90deg);
  }
  .about p {
    margin: 0;
    padding: 0 14px 11px 34px;
    font-size: 12.5px;
    line-height: 1.55;
    color: var(--fg-1);
    max-height: 180px;
    overflow: auto;
  }
  .foot {
    height: 26px;
    display: flex;
    align-items: center;
    padding: 0 14px;
    border-top: 1px solid var(--line);
    font-size: 11.5px;
  }
</style>

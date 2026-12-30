<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { ViewPart } from '../lib/app.svelte';
  import { bytes, download } from '../lib/format';
  import type { TreeNode } from '../lib/tree';
  import Icon from './Icon.svelte';
  import ModelView from './ModelView.svelte';
  import SoundList from './SoundList.svelte';
  import TextView from './TextView.svelte';

  let { parts, node }: { parts: ViewPart[]; node: TreeNode } = $props();

  const EXT: Record<string, string> = { json: 'json', xml: 'xml', asm: 'asm', 'image/png': 'png', 'model/gltf-binary': 'glb', 'application/x-shockwave-flash': 'swf' };

  let active = $state(0);
  let first = $derived(parts[Math.min(active, parts.length - 1)]);
  let urls = new Map<ViewPart, string>();

  $effect(() => {
    const text = parts.findIndex((p) => p.kind === 'text');
    active = parts.some((p) => p.kind === 'model') && localStorage.getItem('boundsText') === '1' ? Math.max(text, 0) : 0;
  });

  function pick(i: number) {
    active = i;
    if (parts.some((p) => p.kind === 'model')) localStorage.setItem('boundsText', parts[i].kind === 'text' ? '1' : '0');
  }

  function url(p: ViewPart): string {
    let u = urls.get(p);
    if (!u) {
      u = URL.createObjectURL(new Blob([p.data as BlobPart], { type: p.mime }));
      urls.set(p, u);
    }
    return u;
  }

  onDestroy(() => {
    for (const u of urls.values()) URL.revokeObjectURL(u);
  });

  function base() {
    return node.name.replace(/[\\/:*?"<>|]/g, '_');
  }

  function extOf(p: ViewPart): string {
    return EXT[p.mime] ?? 'bin';
  }

  function save(p: ViewPart) {
    const ext = EXT[p.lang] ?? extOf(p);
    download(`${base()}.${ext}`, p.data as BlobPart, p.mime);
  }
</script>

<div class="cv">
  {#if parts.length > 1}
    <div class="pills">
      {#each parts as p, i (p.label + i)}
        <button class:on={i === active} onclick={() => pick(i)}>{p.label}</button>
      {/each}
    </div>
  {/if}
  {#if first}
    {#if first.kind === 'text'}
      <div class="bar">
        <span class="muted">{bytes(first.data.length)} of {first.label}</span>
        <span class="grow"></span>
        <button class="btn small" onclick={() => save(first)}><Icon name="download" size={13} />Save as .{EXT[first.lang] ?? 'txt'}</button>
      </div>
      <TextView data={first.data} {node} part={first.label} lang={first.lang} />
    {:else if first.kind === 'model'}
      {#key first}<ModelView {node} bounds={first.data} />{/key}
    {:else if first.kind === 'image'}
      <div class="bar">
        <span class="muted">{first.label}</span>
        <span class="grow"></span>
        <button class="btn small" onclick={() => save(first)}><Icon name="download" size={13} />Save as PNG</button>
      </div>
      <div class="img"><img src={url(first)} alt={first.label} /></div>
    {:else if first.kind === 'sounds'}
      {#key first}<SoundList list={first.data} {node} />{/key}
    {:else}
      <div class="blank">
        <Icon name="file" size={28} />
        <p>{first.label}: {bytes(first.data.length)}</p>
        <p class="muted">The browser cannot show this format. Save it and open it with a program that knows it.</p>
        <button class="btn primary" onclick={() => save(first)}><Icon name="download" size={14} />Save as .{extOf(first)}</button>
      </div>
    {/if}
  {/if}
</div>

<style>
  .cv {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .pills {
    display: flex;
    gap: 4px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
    flex-wrap: wrap;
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
  .img {
    flex: 1;
    overflow: auto;
    display: grid;
    place-items: center;
    padding: 16px;
    background: repeating-conic-gradient(#1b1824 0 25%, #15121d 0 50%) 0 0 / 20px 20px;
  }
  .img img {
    min-width: min(100%, 420px);
    max-width: 100%;
    image-rendering: pixelated;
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
</style>

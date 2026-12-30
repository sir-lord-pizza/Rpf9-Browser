<script lang="ts">
  import { onDestroy } from 'svelte';
  import type { ViewPart } from '../lib/app.svelte';
  import { bytes, download } from '../lib/format';
  import type { TreeNode } from '../lib/tree';
  import Icon from './Icon.svelte';
  import ModelView from './ModelView.svelte';
  import TextView from './TextView.svelte';

  let { parts, node }: { parts: ViewPart[]; node: TreeNode } = $props();

  const EXT: Record<string, string> = { json: 'json', xml: 'xml', asm: 'asm', 'audio/ogg': 'opus', 'audio/wav': 'wav', 'image/png': 'png', 'model/gltf-binary': 'glb', 'application/x-shockwave-flash': 'swf' };

  let audio = $derived(parts.filter((p) => p.kind === 'audio'));
  let others = $derived(parts.filter((p) => p.kind !== 'audio'));
  let groups = $derived([...others.map((p) => ({ label: p.label, parts: [p] })), ...(audio.length ? [{ label: audio.length === 1 ? 'Sound' : `Sounds (${audio.length})`, parts: audio }] : [])]);
  let active = $state(0);
  let group = $derived(groups[Math.min(active, groups.length - 1)]);
  let urls = new Map<ViewPart, string>();

  $effect(() => {
    const text = parts.findIndex((p) => p.kind === 'text');
    active = parts.some((p) => p.kind === 'model') && localStorage.getItem('boundsText') === '1' ? Math.max(text, 0) : 0;
  });

  function pick(i: number) {
    active = i;
    if (parts.some((p) => p.kind === 'model')) localStorage.setItem('boundsText', groups[i].parts[0].kind === 'text' ? '1' : '0');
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
    return EXT[p.mime] ?? (p.label.startsWith('Sound') ? 'xma' : 'bin');
  }

  function save(p: ViewPart, i = 0) {
    const ext = EXT[p.lang] ?? extOf(p);
    download(`${base()}${i ? `_${String(i).padStart(3, '0')}` : ''}.${ext}`, p.data as BlobPart, p.mime);
  }
</script>

<div class="cv">
  {#if groups.length > 1}
    <div class="pills">
      {#each groups as g, i (g.label + i)}
        <button class:on={i === active} onclick={() => pick(i)}>{g.label}</button>
      {/each}
    </div>
  {/if}
  {#if group}
    {@const first = group.parts[0]}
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
    {:else if first.kind === 'audio'}
      <div class="sounds">
        <p class="muted">This file holds {group.parts.length === 1 ? 'one sound' : `${group.parts.length} sounds`}. Opus sounds are played as they are stored. Xbox XMA2 sounds are converted to WAV first, because browsers cannot play XMA2.</p>
        {#each group.parts as p, i (i)}
          <div class="sound">
            <div class="label"><Icon name="file" size={13} /><span>{p.label}</span><span class="muted">{bytes(p.data.length)}</span></div>
            <audio controls preload="none" src={url(p)}></audio>
            <button class="btn ghost small icon" onclick={() => save(p, group.parts.length > 1 ? i + 1 : 0)} title="Save this sound" aria-label="Save this sound"><Icon name="download" size={14} /></button>
          </div>
        {/each}
      </div>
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
  .sounds {
    flex: 1;
    overflow: auto;
    padding: 10px 12px;
  }
  .sounds p {
    margin: 0 0 10px;
    font-size: 12px;
  }
  .sound {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 4px 8px;
    align-items: center;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--bg-2);
    margin-bottom: 6px;
  }
  .label {
    grid-column: 1 / -1;
    display: flex;
    gap: 8px;
    align-items: center;
    font-size: 12px;
  }
  .label span:nth-child(2) {
    flex: 1;
    font-family: var(--mono);
  }
  audio {
    width: 100%;
    height: 32px;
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

<script lang="ts">
  import { onDestroy } from 'svelte';
  import { SvelteMap } from 'svelte/reactivity';
  import { app } from '../lib/app.svelte';
  import type { TreeNode } from '../lib/tree';
  import type { TextureInfo } from '../lib/types';
  import Icon from './Icon.svelte';

  let { node, list, order, current, scroll = $bindable(0), onpick }: { node: TreeNode; list: TextureInfo[]; order: number[]; current: number; scroll?: number; onpick: (index: number) => void } = $props();

  const TILE = 112;
  const ROW = 132;
  const THUMB = 96;
  const KEPT = 600;

  let host = $state<HTMLDivElement>();
  let width = $state(400);
  let height = $state(400);
  let columns = $derived(Math.max(1, Math.floor((width - 12) / TILE)));
  let first = $derived(Math.max(0, Math.floor(scroll / ROW) - 1) * columns);
  let visible = $derived(order.slice(first, first + (Math.ceil(height / ROW) + 3) * columns));

  const thumbs = new SvelteMap<number, HTMLCanvasElement | null>();
  let working = false;
  let gone = false;
  onDestroy(() => (gone = true));
  $effect(() => {
    if (host && host.scrollTop !== scroll) host.scrollTop = scroll;
  });

  // only what is on screen now is read, so fast scrolling does not leave a long queue behind
  async function work() {
    if (working) return;
    working = true;
    for (;;) {
      const i = visible.find((x) => !thumbs.has(x));
      if (gone || i === undefined) break;
      thumbs.set(i, await thumb(i).catch(() => null));
      if (thumbs.size > KEPT) for (const k of thumbs.keys()) if (thumbs.size > KEPT && !visible.includes(k)) thumbs.delete(k);
    }
    working = false;
  }

  $effect(() => {
    void visible;
    void work();
  });

  async function thumb(i: number): Promise<HTMLCanvasElement> {
    const t = list[i];
    let level = 0;
    while (level < t.levels - 1 && Math.max(t.width, t.height) >> (level + 1) >= THUMB) level++;
    const r = await app.textureRgba(node, i, 0, level);
    const full = document.createElement('canvas');
    full.width = r.width;
    full.height = r.height;
    const ctx = full.getContext('2d')!;
    if (r.png) ctx.drawImage(await createImageBitmap(new Blob([r.data], { type: 'image/png' })), 0, 0);
    else ctx.putImageData(new ImageData(new Uint8ClampedArray(r.data), r.width, r.height), 0, 0);
    const scale = THUMB / Math.max(r.width, r.height);
    if (scale >= 1) return full;
    const small = document.createElement('canvas');
    small.width = Math.max(1, Math.round(r.width * scale));
    small.height = Math.max(1, Math.round(r.height * scale));
    small.getContext('2d')!.drawImage(full, 0, 0, small.width, small.height);
    return small;
  }

  function show(canvas: HTMLCanvasElement) {
    return (el: HTMLElement) => {
      el.append(canvas);
      return () => canvas.remove();
    };
  }
</script>

<div class="grid" bind:this={host} bind:clientWidth={width} bind:clientHeight={height} onscroll={(e) => (scroll = e.currentTarget.scrollTop)}>
  <div style="height:{Math.ceil(order.length / columns) * ROW + 12}px; position:relative">
    {#each visible as i, k (i)}
      {@const t = list[i]}
      {@const c = thumbs.get(i)}
      <button class={['tile', { on: i === current }]} style="left:{6 + ((first + k) % columns) * TILE}px; top:{6 + Math.floor((first + k) / columns) * ROW}px" onclick={() => onpick(i)} title="{t.name}, {t.width}×{t.height}">
        <span class="pic">
          {#if c}<span class="fit" {@attach show(c)}></span>{:else if c === null}<Icon name="alert" size={16} />{/if}
        </span>
        <span class="name">{t.name}</span>
      </button>
    {/each}
  </div>
  {#if !order.length}<p class="muted">No image has this name.</p>{/if}
</div>

<style>
  .grid {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .tile {
    position: absolute;
    width: 106px;
    height: 126px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding: 4px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--bg-2);
  }
  .tile:hover {
    border-color: var(--line-2);
    background: var(--bg-3);
  }
  .tile.on {
    border-color: var(--accent);
  }
  .pic {
    width: 96px;
    height: 88px;
    flex: none;
    display: grid;
    place-items: center;
    border-radius: 5px;
    color: var(--fg-3);
    background: repeating-conic-gradient(#2a2635 0 25%, #1d1a26 0 50%) 0 0 / 12px 12px;
  }
  .fit {
    display: grid;
    place-items: center;
  }
  .fit :global(canvas) {
    max-width: 92px;
    max-height: 84px;
  }
  .name {
    width: 100%;
    font-size: 10.5px;
    line-height: 1.2;
    text-align: center;
    overflow: hidden;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    line-clamp: 2;
    -webkit-line-clamp: 2;
  }
  p {
    padding: 0 14px;
  }
</style>

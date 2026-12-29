<script lang="ts">
  import { downloadZip } from 'client-zip';
  import { onDestroy } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { bytes, count, download } from '../lib/format';
  import type { TreeNode } from '../lib/tree';
  import type { TextureInfo } from '../lib/types';
  import Icon from './Icon.svelte';
  import TextureGrid from './TextureGrid.svelte';

  let { node }: { node: TreeNode } = $props();

  let list = $state.raw<TextureInfo[]>([]);
  let index = $state(0);
  let slice = $state(0);
  let level = $state(0);
  let zoom = $state(0);
  let channels = $state({ r: true, g: true, b: true, a: true });
  let loading = $state(false);
  let error = $state('');
  let image = $state.raw<{ width: number; height: number; png: boolean; data: Uint8Array } | null>(null);
  let canvas = $state<HTMLCanvasElement>();
  let pngUrl = $state('');
  let stage = $state<HTMLDivElement>();
  let token = 0;

  let tex = $derived(list[index]);
  let asGrid = $state(false);
  let gridScroll = $state(0);
  let filter = $state('');
  let order = $derived.by(() => {
    const f = filter.trim().toLowerCase();
    const all = list.map((_, i) => i).filter((i) => list[i].name.toLowerCase().includes(f));
    return all.sort((a, b) => list[a].name.localeCompare(list[b].name, undefined, { numeric: true }));
  });
  let place = $derived(order.indexOf(index));

  function pick(i: number | undefined) {
    if (i === undefined) return;
    if (i !== index) {
      image = null;
      index = i;
      slice = 0;
      level = 0;
      zoom = 0;
    }
    asGrid = false;
  }

  function keydown(e: KeyboardEvent) {
    if (asGrid || list.length < 2 || app.menu || app.dialog || e.ctrlKey || e.metaKey || e.altKey) return;
    if (/^(INPUT|SELECT|TEXTAREA)$/.test((e.target as HTMLElement).tagName)) return;
    if (e.key === 'ArrowLeft') pick(order[place - 1]);
    else if (e.key === 'ArrowRight') pick(order[place + 1]);
  }

  $effect(() => {
    const n = node;
    index = 0;
    slice = 0;
    level = 0;
    zoom = 0;
    error = '';
    list = [];
    image = null;
    asGrid = false;
    gridScroll = 0;
    filter = '';
    void loadList(n);
  });

  async function loadList(n: TreeNode) {
    const my = ++token;
    loading = true;
    try {
      let l: TextureInfo[];
      if (n.kind === 'texture') {
        const t = n.storeTexture!;
        l = [{ name: t.name ?? t.hash, width: t.width, height: t.height, depth: t.arraySize, kind: t.volume ? 3 : t.cube ? 2 : 1, levels: t.levels, dxgi: t.dxgi, format: t.format, tileMode: t.tileMode, bytes: 0 }];
      } else l = await app.textures(n);
      if (my !== token) return;
      list = l;
      asGrid = l.length > 1;
      if (asGrid) loading = false;
      if (!l.length) {
        error = 'This texture dictionary is empty.';
        loading = false;
      }
    } catch (e) {
      if (my === token) {
        error = (e as Error).message;
        loading = false;
      }
    }
  }

  $effect(() => {
    if (!tex || asGrid) return;
    void loadImage(node, index, slice, level);
  });

  async function loadImage(n: TreeNode, t: number, s: number, lv: number) {
    const my = ++token;
    loading = true;
    error = '';
    try {
      const r = await app.textureRgba(n, t, s, lv);
      if (my !== token) return;
      image = { ...r, data: new Uint8Array(r.data) };
    } catch (e) {
      if (my === token) {
        error = (e as Error).message;
        image = null;
      }
    } finally {
      if (my === token) loading = false;
    }
  }

  $effect(() => {
    const img = image;
    const c = channels;
    pngUrl = '';
    if (!img) return;
    if (img.png) {
      const url = URL.createObjectURL(new Blob([img.data as BlobPart], { type: 'image/png' }));
      pngUrl = url;
      return () => URL.revokeObjectURL(url);
    }
    if (!canvas) return;
    canvas.width = img.width;
    canvas.height = img.height;
    const ctx = canvas.getContext('2d')!;
    const px = new Uint8ClampedArray(img.data.length);
    px.set(img.data);
    const solo = [c.r, c.g, c.b, c.a].filter(Boolean).length === 1;
    for (let i = 0; i < px.length; i += 4) {
      if (solo) {
        const v = c.r ? px[i] : c.g ? px[i + 1] : c.b ? px[i + 2] : px[i + 3];
        px[i] = px[i + 1] = px[i + 2] = v;
        px[i + 3] = 255;
        continue;
      }
      if (!c.r) px[i] = 0;
      if (!c.g) px[i + 1] = 0;
      if (!c.b) px[i + 2] = 0;
      if (!c.a) px[i + 3] = 255;
    }
    ctx.putImageData(new ImageData(px, img.width, img.height), 0, 0);
  });

  let fitScale = $derived.by(() => {
    if (!image || !stage) return 1;
    return Math.min(1, (stage.clientWidth - 32) / image.width, (stage.clientHeight - 32) / image.height);
  });
  let scale = $derived(zoom === 0 ? fitScale : zoom);

  function zoomBy(f: number) {
    zoom = Math.min(16, Math.max(0.05, scale * f));
  }

  function wheel(e: WheelEvent) {
    if (!e.ctrlKey && !e.metaKey) return;
    e.preventDefault();
    zoomBy(e.deltaY < 0 ? 1.25 : 0.8);
  }

  const clean = (name: string) => name.replace(/[\\/:*?"<>|]/g, '_');

  function baseName() {
    return clean(tex?.name || node.name);
  }

  let job = $state<{ done: number; total: number; stop: boolean } | null>(null);
  onDestroy(() => job && (job.stop = true));
  $effect(() => {
    void node;
    return () => job && (job.stop = true);
  });

  async function pngOf(n: TreeNode, t: number, layer: number): Promise<Blob> {
    const r = await app.textureRgba(n, t, layer, 0);
    if (r.png) return new Blob([r.data], { type: 'image/png' });
    const c = document.createElement('canvas');
    c.width = r.width;
    c.height = r.height;
    c.getContext('2d')!.putImageData(new ImageData(new Uint8ClampedArray(r.data), r.width, r.height), 0, 0);
    return new Promise((resolve, reject) => c.toBlob((b) => (b ? resolve(b) : reject(new Error('the PNG could not be made'))), 'image/png'));
  }

  async function saveAll(kind: 'png' | 'dds') {
    const n = node;
    const all = order.map((i) => ({ i, t: list[i] }));
    const failed: string[] = [];
    const used = new Set<string>();
    job = { done: 0, total: all.length, stop: false };
    const my = job;
    async function* files() {
      for (const [n1, { i, t }] of all.entries()) {
        let name = clean(t.name || `texture_${i + 1}`);
        // Windows sees names that only differ in case as the same file
        while (used.has(name.toLowerCase())) name += `_${i + 1}`;
        used.add(name.toLowerCase());
        const layers = kind === 'png' ? Math.max(1, t.depth) : 1;
        for (let layer = 0; layer < layers; layer++) {
          if (my.stop) return;
          try {
            const input = kind === 'png' ? await pngOf(n, i, layer) : await app.textureDds(n, i);
            yield { name: `${name}${layers > 1 ? `_layer${layer}` : ''}.${kind}`, input };
          } catch (e) {
            failed.push(`${name}: ${(e as Error).message}`);
          }
        }
        my.done = n1 + 1;
      }
    }
    try {
      const zip = await downloadZip(files()).blob();
      if (my.stop) return;
      if (failed.length < all.length) download(`${clean(n.name.replace(/\.\w+$/, ''))}_${kind}.zip`, zip, 'application/zip');
      if (failed.length) app.toast('error', `${count(failed.length)} images could not be saved. ${failed.slice(0, 3).join(', ')}`);
      else app.toast('success', `Saved ${count(all.length)} images.`);
    } catch (e) {
      app.toast('error', `The zip file could not be made: ${(e as Error).message}`);
    } finally {
      if (job === my) job = null;
    }
  }

  function savePng() {
    if (!image) return;
    const layer = slice ? `_layer${slice}` : '';
    if (image.png) return download(`${baseName()}${layer}.png`, image.data as BlobPart, 'image/png');
    canvas?.toBlob((b) => b && download(`${baseName()}${layer}${level ? `_mip${level}` : ''}.png`, b, 'image/png'), 'image/png');
  }

  async function saveDds() {
    try {
      download(`${baseName()}.dds`, (await app.textureDds(node, index)) as BlobPart);
    } catch (e) {
      app.toast('error', `DDS export failed: ${(e as Error).message}`);
    }
  }
</script>

<svelte:window onkeydown={keydown} />

<div class="tv">
  {#if list.length > 1}
    <div class="bar">
      {#if asGrid}
        <input class="input find" placeholder="Filter by name" bind:value={filter} oninput={() => (gridScroll = 0)} />
        <span class="muted">{count(order.length)}{filter.trim() ? ` of ${count(list.length)}` : ''} images</span>
      {:else}
        <button class="btn small" onclick={() => (asGrid = true)}><Icon name="texture" size={13} />All images</button>
        <button class="btn ghost small" onclick={() => pick(order[place - 1])} disabled={place <= 0} title="Previous image (left arrow)">Previous</button>
        <button class="btn ghost small" onclick={() => pick(order[place + 1])} disabled={place < 0 || place >= order.length - 1} title="Next image (right arrow)">Next</button>
        <b class="tn" title={tex?.name}>{tex?.name}</b>
      {/if}
      <span class="grow"></span>
      {#if job}
        <span class="muted"><Icon name="spinner" size={12} />Saving {count(job.done)} of {count(job.total)}</span>
        <button class="btn small" onclick={() => job && (job.stop = true)}>Stop</button>
      {:else if asGrid}
        {@const what = filter.trim() ? 'Shown' : 'All'}
        <button class="btn small" onclick={() => saveAll('png')} disabled={!order.length} title="These images as PNG, in one zip file"><Icon name="download" size={13} />{what} as PNG</button>
        <button class="btn small" onclick={() => saveAll('dds')} disabled={!order.length} title="These images as the game stores them, with their smaller versions, in one zip file"><Icon name="download" size={13} />{what} as DDS</button>
      {/if}
    </div>
  {/if}
  {#if asGrid}
    <TextureGrid {node} {list} {order} current={image ? index : -1} bind:scroll={gridScroll} onpick={pick} />
  {/if}
  {#if tex && !asGrid}
    <div class="bar">
      <span class="badge teal">{tex.format}</span>
      <span class="muted">{tex.width}×{tex.height}</span>
      {#if tex.depth > 1}<span class="muted">{tex.kind === 3 ? 'volume' : tex.kind === 2 ? 'cube' : 'array'} of {tex.depth}</span>{/if}
      {#if tex.bytes}<span class="muted">{bytes(tex.bytes)}</span>{/if}
      <span class="grow"></span>
      {#if tex.depth > 1}
        <label class="muted">{tex.kind === 2 ? 'Face' : 'Layer'}
          <select class="input sel" bind:value={slice}>
            {#each Array.from({ length: tex.depth }, (_, i) => i) as s (s)}
              <option value={s}>{s}</option>
            {/each}
          </select>
        </label>
      {/if}
      {#if tex.levels > 1 && !image?.png}
        <label class="muted">Mip
          <select class="input sel" bind:value={level} onchange={() => (zoom = 0)}>
            {#each Array.from({ length: tex.levels }, (_, i) => i) as l (l)}
              <option value={l}>{l}: {Math.max(1, tex.width >> l)}×{Math.max(1, tex.height >> l)}</option>
            {/each}
          </select>
        </label>
      {/if}
      {#if !image?.png}
        <div class="chans">
          {#each ['r', 'g', 'b', 'a'] as const as ch (ch)}
            <button class="ch {ch}" class:on={channels[ch]} onclick={() => (channels = { ...channels, [ch]: !channels[ch] })}>{ch.toUpperCase()}</button>
          {/each}
        </div>
      {/if}
      <button class="btn ghost small icon" onclick={() => zoomBy(0.8)} title="Zoom out" aria-label="Zoom out"><Icon name="zoomout" size={14} /></button>
      <span class="zoom mono">{Math.round(scale * 100)}%</span>
      <button class="btn ghost small icon" onclick={() => zoomBy(1.25)} title="Zoom in" aria-label="Zoom in"><Icon name="zoomin" size={14} /></button>
      <button class="btn ghost small icon" onclick={() => (zoom = 0)} title="Fit" aria-label="Fit"><Icon name="fit" size={14} /></button>
      <button class="btn ghost small" onclick={() => (zoom = 1)}>1:1</button>
      <button class="btn small" onclick={savePng} disabled={!image}>PNG</button>
      <button class="btn small" onclick={saveDds}>DDS</button>
    </div>
  {/if}
  <div class="stage" class:off={asGrid} bind:this={stage} onwheel={wheel}>
    {#if error}
      <div class="msg"><Icon name="alert" size={20} /><p>{error}</p><button class="btn small" onclick={saveDds}>Try DDS download</button></div>
    {:else if loading && !image}
      <div class="msg muted"><Icon name="spinner" size={20} />Decoding texture</div>
    {/if}
    {#if image && !error}
      {#if image.png}
        <img src={pngUrl} alt={tex?.name} style="width:{image.width * scale}px; height:{image.height * scale}px" />
      {:else}
        <canvas bind:this={canvas} style="width:{image.width * scale}px; height:{image.height * scale}px" class:pixel={scale >= 2}></canvas>
      {/if}
    {:else if !error}
      <canvas bind:this={canvas} style="display:none"></canvas>
    {/if}
  </div>
  {#if image?.png && !asGrid}<div class="note muted">HDR texture, shown tone mapped. The DDS keeps the full range.</div>{/if}
</div>

<style>
  .tv {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .stage.off {
    display: none;
  }
  .find {
    height: 26px;
    width: 180px;
    font-size: 12px;
  }
  .tn {
    max-width: 260px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
    font-size: 12px;
    flex-wrap: wrap;
  }
  .bar .muted {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .grow {
    flex: 1;
  }
  .sel {
    height: 26px;
    font-size: 12px;
    padding: 0 6px;
    margin-left: 4px;
  }
  .chans {
    display: flex;
    border: 1px solid var(--line-2);
    border-radius: 5px;
    overflow: hidden;
  }
  .ch {
    border: 0;
    width: 24px;
    height: 24px;
    font-size: 11px;
    font-weight: 700;
    background: var(--bg-2);
    color: var(--fg-3);
  }
  .ch.on.r {
    color: #ff7a7a;
  }
  .ch.on.g {
    color: #6be3a1;
  }
  .ch.on.b {
    color: #7fb4ff;
  }
  .ch.on.a {
    color: var(--fg);
  }
  .zoom {
    width: 44px;
    text-align: center;
    color: var(--fg-1);
  }
  .stage {
    flex: 1;
    min-height: 0;
    overflow: auto;
    display: grid;
    place-items: center;
    padding: 16px;
    background: repeating-conic-gradient(#1b1824 0 25%, #15121d 0 50%) 0 0 / 20px 20px;
  }
  .stage canvas,
  .stage img {
    box-shadow: 0 10px 40px rgba(0, 0, 0, 0.5);
  }
  .pixel {
    image-rendering: pixelated;
  }
  .msg {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    text-align: center;
    max-width: 380px;
  }
  .msg p {
    margin: 0;
  }
  .note {
    padding: 6px 12px;
    font-size: 11.5px;
    border-top: 1px solid var(--line);
  }
</style>

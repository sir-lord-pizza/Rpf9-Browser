<script lang="ts">
  import { onDestroy, untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { download } from '../lib/format';
  import type { Session } from '../lib/gfx/session.svelte';
  import type { Rect, Timeline } from '../lib/gfx/swf';
  import Icon from './Icon.svelte';

  // id is null for the main screen
  let { session, id }: { session: Session; id: number | null } = $props();

  const BACKGROUNDS = ['grid', 'dark', 'light'] as const;
  let host = $state<HTMLDivElement>();
  let canvas = $state<HTMLCanvasElement>();
  let size = $state({ w: 0, h: 0 });
  let frame = $state(0);
  let playing = $state(false);
  let playInner = $state(false);
  let zoom = $state(0);
  let pan = $state({ x: 0, y: 0 });
  let back = $state<(typeof BACKGROUNDS)[number]>('grid');

  let item = $derived(id === null ? null : session.movie.characters.get(id)!);
  let timeline = $derived<Timeline | null>(id === null ? session.movie.timeline : item?.kind === 'sprite' ? item.timeline : null);
  let own = $derived(session.painter.frames(id));
  let longest = $derived(session.painter.longest(id));
  // a clip of one frame can only move by what is inside it
  let inner = $derived(longest > own ? own === 1 || playInner : playInner);
  let total = $derived(inner ? Math.max(own, longest) : own);
  let isMorph = $derived(item?.kind === 'morph');
  let bounds = $derived<Rect | null>(id === null ? session.movie.stage : session.painter.allBounds(id, inner));
  let fit = $derived(bounds && size.w ? Math.min((size.w - 40) / Math.max(bounds.w, 1), (size.h - 40) / Math.max(bounds.h, 1), 1) : 1);
  let scale = $derived(zoom || fit);
  let label = $derived(timeline?.labels.filter((l) => l.frame <= frame % own).at(-1)?.name ?? '');

  $effect(() => {
    void id;
    untrack(() => {
      frame = id === null ? 0 : session.painter.firstFrame(id);
      playing = false;
      zoom = 0;
      pan = { x: 0, y: 0 };
      stop();
      void session.loadPictures(session.painter.needs(id));
    });
  });

  $effect(() => {
    if (frame >= total) frame = 0;
  });

  $effect(() => {
    if (!host) return;
    const o = new ResizeObserver(() => (size = { w: host!.clientWidth, h: host!.clientHeight }));
    o.observe(host);
    return () => o.disconnect();
  });

  $effect(() => {
    void session.drawn;
    if (!canvas || !bounds || !size.w) return;
    const dpr = devicePixelRatio || 1;
    canvas.width = size.w * dpr;
    canvas.height = size.h * dpr;
    const ctx = canvas.getContext('2d')!;
    const s = scale * dpr;
    ctx.setTransform(s, 0, 0, s, (size.w / 2 + pan.x) * dpr - (bounds.x + bounds.w / 2) * s, (size.h / 2 + pan.y) * dpr - (bounds.y + bounds.h / 2) * s);
    session.painter.draw(ctx, id, isMorph ? frame : frame % own, inner ? frame : null);
  });

  $effect(() => {
    if (!playing) return;
    const timer = setInterval(() => (frame = (frame + 1) % total), 1000 / Math.max(1, session.movie.rate || 30));
    return () => clearInterval(timer);
  });

  function zoomBy(f: number) {
    const next = Math.max(0.02, Math.min(64, scale * f));
    pan = { x: (pan.x * next) / scale, y: (pan.y * next) / scale };
    zoom = next;
  }

  let spaceUsed = false;
  function keydown(e: KeyboardEvent) {
    const t = e.target as HTMLElement;
    if (e.key !== ' ' || total < 2 || t.closest('.ask, .cm-editor, select, input:not([type=range])')) return;
    e.preventDefault();
    spaceUsed = true;
    if (!e.repeat) playing = !playing;
  }
  // a button is pressed when the space bar goes up
  function keyup(e: KeyboardEvent) {
    if (e.key !== ' ' || !spaceUsed) return;
    e.preventDefault();
    spaceUsed = false;
  }

  const SIZES = [0.25, 0.5, 1, 2, 4];
  let exporting = $state(false);
  let format = $state<'gif' | 'mp4'>('gif');
  let factor = $state(1);
  // the last three are for video programs that can remove one color
  const COLORS = { Black: '#000000', White: '#ffffff', Green: '#00ff00', Blue: '#0000ff', Red: '#ff0000' };
  let behind = $state<'none' | keyof typeof COLORS>('none');
  let job = $state<{ done: number; stop: boolean } | null>(null);
  let sizes = $derived(
    exporting && bounds
      ? SIZES.map((k) => ({ k, w: even(bounds!.w * k), h: even(bounds!.h * k) })).filter((x) => x.k === 1 || (Math.min(x.w, x.h) >= 16 && Math.max(x.w, x.h) <= (format === 'gif' ? 2048 : 4096)))
      : [],
  );
  // video files need sizes that can be divided by two
  function even(v: number) {
    return Math.max(2, Math.ceil(v / 2) * 2);
  }
  function stop() {
    if (job) job.stop = true;
  }
  onDestroy(stop);

  async function saveMoving() {
    const chosen = sizes.find((x) => x.k === factor) ?? sizes.find((x) => x.k === 1)!;
    const [what, frames, one, moving, morphs, file] = [id, total, own, inner, isMorph, `${session.stem}_${id ?? 'screen'}.${format}`];
    const color = behind === 'none' ? (format === 'mp4' ? COLORS.Black : '') : COLORS[behind];
    job = { done: 0, stop: false };
    const mine = job;
    playing = false;
    try {
      const { painter, movie } = session;
      await session.loadPictures(painter.needs(what));
      const b = what === null ? movie.stage : painter.allBounds(what, moving, true)!;
      const out = document.createElement('canvas');
      out.width = even(b.w * chosen.k);
      out.height = even(b.h * chosen.k);
      const ctx = out.getContext('2d', { willReadFrequently: format === 'gif' })!;
      const draw = (f: number) => {
        ctx.setTransform(1, 0, 0, 1, 0, 0);
        ctx.clearRect(0, 0, out.width, out.height);
        if (color) {
          ctx.fillStyle = color;
          ctx.fillRect(0, 0, out.width, out.height);
        }
        ctx.setTransform(chosen.k, 0, 0, chosen.k, -b.x * chosen.k, -b.y * chosen.k);
        painter.draw(ctx, what, morphs ? f : f % one, moving ? f : null);
      };
      const { saveGif, saveMp4 } = await import('../lib/gfx/clipexport');
      const save = format === 'gif' ? saveGif : saveMp4;
      const blob = await save({ frames, rate: Math.max(1, movie.rate || 30), canvas: out, draw, progress: (n) => (mine.done = n), cancelled: () => mine.stop });
      if (!blob) return;
      download(file, blob, blob.type);
      app.toast('success', `Saved ${file}.`);
    } catch (e) {
      app.toast('error', `${file} could not be made: ${(e as Error).message}`);
    } finally {
      if (job === mine) job = null;
    }
  }

  function wheel(e: WheelEvent) {
    e.preventDefault();
    const next = Math.max(0.02, Math.min(64, scale * Math.exp(-e.deltaY * 0.0015)));
    const r = host!.getBoundingClientRect();
    const [x, y] = [e.clientX - r.left - size.w / 2, e.clientY - r.top - size.h / 2];
    pan = { x: x - ((x - pan.x) * next) / scale, y: y - ((y - pan.y) * next) / scale };
    zoom = next;
  }

  function drag(e: PointerEvent) {
    const [x, y, from] = [e.clientX, e.clientY, pan];
    const move = (m: PointerEvent) => (pan = { x: from.x + m.clientX - x, y: from.y + m.clientY - y });
    const up = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
  }

  const name = () => `${session.stem}_${id === null ? 'screen' : id}${total > 1 ? `_${frame + 1}` : ''}`;

  async function savePng() {
    try {
      download(`${name()}.png`, await session.png(id, frame), 'image/png');
    } catch (e) {
      app.toast('error', (e as Error).message);
    }
  }

  function saveSvg() {
    download(`${name()}.svg`, session.painter.svg(id!, isMorph ? frame / 100 : 0), 'image/svg+xml');
  }
</script>

<svelte:window onkeydown={keydown} onkeyup={keyup} />

<div class="stage">
  <div class="bar">
    <span class="muted">{bounds ? `${Math.round(bounds.w)} × ${Math.round(bounds.h)}` : ''}</span>
    <div class="backs">
      {#each BACKGROUNDS as b (b)}<button class={['back', b, { on: back === b }]} onclick={() => (back = b)} title="Background: {b}" aria-label="Background: {b}"></button>{/each}
    </div>
    <span class="grow"></span>
    {#if bounds}
      <button class="btn ghost small icon" onclick={() => zoomBy(0.8)} title="Zoom out" aria-label="Zoom out"><Icon name="zoomout" size={14} /></button>
      <span class="zoom mono">{Math.round(scale * 100)}%</span>
      <button class="btn ghost small icon" onclick={() => zoomBy(1.25)} title="Zoom in" aria-label="Zoom in"><Icon name="zoomin" size={14} /></button>
      <button class="btn ghost small icon" onclick={() => ((zoom = 0), (pan = { x: 0, y: 0 }))} title="Fit" aria-label="Fit"><Icon name="fit" size={14} /></button>
      <button class="btn ghost small" onclick={() => ((zoom = 1), (pan = { x: 0, y: 0 }))}>1:1</button>
    {/if}
    {#if item?.kind === 'shape' || isMorph}<button class="btn small" onclick={saveSvg}><Icon name="download" size={13} />SVG</button>{/if}
    {#if bounds}<button class="btn small" onclick={savePng}><Icon name="download" size={13} />PNG</button>{/if}
    {#if bounds && total > 1}<button class={['btn', 'small', { primary: exporting }]} onclick={() => (exporting = !exporting)} title="Save the whole animation"><Icon name="download" size={13} />GIF or MP4</button>{/if}
  </div>
  {#if exporting && bounds && total > 1}
    <div class="bar">
      {#if job}
        <Icon name="spinner" size={13} /><span>Saving frame {job.done} of {total}</span>
        <progress max={total} value={job.done}></progress>
        <button class="btn small" onclick={stop}>Stop</button>
      {:else}
        <label>Format <select class="input" bind:value={format} onchange={() => format === 'mp4' && behind === 'Black' && (behind = 'none')}><option value="gif">GIF</option><option value="mp4">MP4</option></select></label>
        <label>Size <select class="input" bind:value={factor}>{#each sizes as s (s.k)}<option value={s.k}>{s.k * 100}%: {s.w}×{s.h}</option>{/each}</select></label>
        <label>Background <select class="input" bind:value={behind}><option value="none">{format === 'gif' ? 'See through' : 'Black'}</option>{#each Object.keys(COLORS) as c (c)}{#if c !== 'Black' || format === 'gif'}<option value={c}>{c}</option>{/if}{/each}</select></label>
        <span class="muted">{(total / Math.max(1, session.movie.rate || 30)).toFixed(1)} seconds</span>
        <span class="grow"></span>
        <button class="btn small primary" onclick={saveMoving}><Icon name="download" size={13} />Save</button>
      {/if}
    </div>
    {#if !job && format === 'gif' && behind === 'none'}<div class="hint muted">A GIF cannot store soft edges on a see through background. For glows and shadows, pick a background color or MP4.</div>{/if}
  {/if}
  <div class={['view', back]} bind:this={host} onwheel={wheel} onpointerdown={drag} role="presentation">
    {#if bounds}<canvas bind:this={canvas} style="width:{size.w}px;height:{size.h}px"></canvas>
    {:else}<p class="muted">There is nothing to draw here. Scripts fill this while the game runs.</p>{/if}
  </div>
  {#if total > 1}
    <div class="bar">
      <button class="btn small" onclick={() => (playing = !playing)} title="Space">{playing ? 'Pause' : 'Play'}</button>
      <input type="range" min="0" max={total - 1} bind:value={frame} aria-label="Frame" />
      <span class="num">{isMorph ? `${frame}%` : `${frame + 1} / ${total}`}</span>
      {#if timeline?.labels.length}
        <select class="input" value={label} onchange={(e) => ((playing = false), (frame = timeline!.labels.find((l) => l.name === e.currentTarget.value)?.frame ?? 0))} aria-label="Go to a named frame">
          {#if !label}<option value="">Named frames</option>{/if}
          {#each timeline.labels as l, i (i)}<option value={l.name}>{l.name}</option>{/each}
        </select>
      {/if}
      {#if timeline && own > 1 && longest > 1}<label class="check" title="Clips inside this clip normally wait for a script. This plays them all"><input type="checkbox" bind:checked={playInner} />Play clips inside</label>{/if}
    </div>
  {/if}
</div>

<style>
  .stage {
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
    font-size: 12px;
    border-bottom: 1px solid var(--line);
  }
  .view + .bar {
    border-bottom: 0;
    border-top: 1px solid var(--line);
  }
  .bar input[type='range'] {
    flex: 1;
    accent-color: var(--accent);
  }
  .bar select {
    height: 26px;
    max-width: 200px;
  }
  .bar label:not(.check) {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--fg-2);
  }
  progress {
    flex: 1;
    accent-color: var(--accent);
  }
  .zoom {
    min-width: 42px;
    text-align: center;
  }
  .hint {
    padding: 5px 12px;
    font-size: 11.5px;
    border-bottom: 1px solid var(--line);
  }
  .grow {
    flex: 1;
  }
  .num {
    min-width: 60px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .backs {
    display: flex;
    gap: 4px;
  }
  .back {
    width: 18px;
    height: 18px;
    padding: 0;
    border-radius: 4px;
    border: 1px solid var(--line-2);
  }
  .back.on {
    outline: 2px solid var(--accent);
  }
  .grid {
    background: repeating-conic-gradient(#2a2635 0 25%, #1d1a26 0 50%) 0 0 / 20px 20px;
  }
  .back.grid {
    background-size: 8px 8px;
  }
  .dark {
    background: #000;
  }
  .light {
    background: #e8e6ee;
  }
  .view {
    flex: 1;
    min-height: 0;
    overflow: hidden;
    position: relative;
    cursor: grab;
    touch-action: none;
  }
  .view:active {
    cursor: grabbing;
  }
  canvas {
    position: absolute;
    inset: 0;
  }
  p {
    display: grid;
    place-items: center;
    height: 100%;
    margin: 0;
    padding: 20px;
    text-align: center;
  }
</style>

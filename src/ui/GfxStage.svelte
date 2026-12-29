<script lang="ts">
  import { untrack } from 'svelte';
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
  let inner = $state(false);
  let zoom = $state(0);
  let pan = $state({ x: 0, y: 0 });
  let back = $state<(typeof BACKGROUNDS)[number]>('grid');

  let item = $derived(id === null ? null : session.movie.characters.get(id)!);
  let timeline = $derived<Timeline | null>(id === null ? session.movie.timeline : item?.kind === 'sprite' ? item.timeline : null);
  let total = $derived(session.painter.frames(id));
  let isMorph = $derived(item?.kind === 'morph');
  let bounds = $derived<Rect | null>(id === null ? session.movie.stage : session.painter.allBounds(id));
  let fit = $derived(bounds && size.w ? Math.min((size.w - 40) / Math.max(bounds.w, 1), (size.h - 40) / Math.max(bounds.h, 1), 8) : 1);
  let scale = $derived(zoom || fit);
  let label = $derived(timeline?.labels.filter((l) => l.frame <= frame).at(-1)?.name ?? '');

  $effect(() => {
    void id;
    untrack(() => {
      frame = id === null ? 0 : session.painter.firstFrame(id);
      playing = false;
      zoom = 0;
      pan = { x: 0, y: 0 };
      void session.loadPictures(session.painter.needs(id));
    });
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
    session.painter.draw(ctx, id, frame, inner ? frame : null);
  });

  $effect(() => {
    if (!playing) return;
    const timer = setInterval(() => (frame = (frame + 1) % total), 1000 / Math.max(1, session.movie.rate || 30));
    return () => clearInterval(timer);
  });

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

<div class="stage">
  <div class="bar">
    <span class="muted">{bounds ? `${Math.round(bounds.w)} × ${Math.round(bounds.h)}` : ''}</span>
    <button class="btn ghost small" onclick={() => ((zoom = 0), (pan = { x: 0, y: 0 }))} title="Show all of it again"><Icon name="fit" size={13} />{Math.round(scale * 100)}%</button>
    <div class="backs">
      {#each BACKGROUNDS as b (b)}<button class={['back', b, { on: back === b }]} onclick={() => (back = b)} title="Background: {b}" aria-label="Background: {b}"></button>{/each}
    </div>
    <span class="grow"></span>
    {#if item?.kind === 'shape' || isMorph}<button class="btn small" onclick={saveSvg}><Icon name="download" size={13} />SVG</button>{/if}
    {#if bounds}<button class="btn small" onclick={savePng}><Icon name="download" size={13} />PNG</button>{/if}
  </div>
  <div class={['view', back]} bind:this={host} onwheel={wheel} onpointerdown={drag} role="presentation">
    {#if bounds}<canvas bind:this={canvas} style="width:{size.w}px;height:{size.h}px"></canvas>
    {:else}<p class="muted">There is nothing to draw here. Scripts fill this while the game runs.</p>{/if}
  </div>
  {#if total > 1}
    <div class="bar">
      <button class="btn small" onclick={() => (playing = !playing)}>{playing ? 'Pause' : 'Play'}</button>
      <input type="range" min="0" max={total - 1} bind:value={frame} aria-label="Frame" />
      <span class="num">{isMorph ? `${frame}%` : `${frame + 1} / ${total}`}</span>
      {#if timeline?.labels.length}
        <select class="input" value={label} onchange={(e) => ((playing = false), (frame = timeline!.labels.find((l) => l.name === e.currentTarget.value)?.frame ?? 0))} aria-label="Go to a named frame">
          {#if !label}<option value="">Named frames</option>{/if}
          {#each timeline.labels as l, i (i)}<option value={l.name}>{l.name}</option>{/each}
        </select>
      {/if}
      {#if timeline}<label class="check" title="Clips inside this clip normally wait for a script. This plays them all"><input type="checkbox" bind:checked={inner} />Play clips inside</label>{/if}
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

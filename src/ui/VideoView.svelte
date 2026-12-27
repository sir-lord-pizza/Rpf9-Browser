<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { app } from '../lib/app.svelte';
  import type { VideoInfo } from '../lib/engine';
  import { download } from '../lib/format';
  import type { TreeNode } from '../lib/tree';
  import Icon from './Icon.svelte';

  let { node }: { node: TreeNode } = $props();

  let info = $state.raw<VideoInfo | null>(null);
  let error = $state('');
  let frame = $state(-1);
  let playing = $state(false);
  let loop = $state(localStorage.getItem('videoLoop') !== '0');
  let audioUrl = $state('');
  let audioNote = $state('');
  let silent = $state(false);
  let volume = $state(savedVolume());
  let muted = $state(localStorage.getItem('videoMuted') === '1');
  let canvas = $state<HTMLCanvasElement>();
  let audio = $state<HTMLAudioElement>();
  let closed = false;
  let busy: Promise<void> | null = null;
  let wanted = -1;
  let startedAt = 0;
  let startFrame = 0;

  function savedVolume() {
    const v = Number(localStorage.getItem('videoVolume') ?? '1');
    return Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 1;
  }

  $effect(() => {
    const v = volume;
    const m = muted;
    if (!audio) return;
    audio.volume = v;
    audio.muted = m;
  });

  function setVolume(e: Event) {
    volume = Number((e.target as HTMLInputElement).value);
    localStorage.setItem('videoVolume', String(volume));
    if (muted && volume > 0) toggleMute();
  }

  function toggleMute() {
    muted = !muted;
    localStorage.setItem('videoMuted', muted ? '1' : '0');
  }

  let fps = $derived(info ? info.fpsNum / info.fpsDen : 30);
  let total = $derived(info ? info.frames / fps : 0);

  onMount(async () => {
    try {
      const v = await app.videoOpen(node);
      if (closed) return void app.videoClose(v.id);
      info = v;
      await show(0);
      void loadAudio(v);
    } catch (e) {
      error = (e as Error).message;
    }
  });

  onDestroy(() => {
    closed = true;
    playing = false;
    if (info) void app.videoClose(info.id);
    if (audioUrl) URL.revokeObjectURL(audioUrl);
  });

  async function loadAudio(v: VideoInfo) {
    const track = v.audio.findIndex((a) => a.supported);
    if (track < 0) {
      if (v.audio.length) audioNote = 'The sound of this video uses a format that is not supported yet.';
      return;
    }
    try {
      const wav = await app.videoAudio(v.id, track);
      if (closed) return;
      if (!new Int16Array(wav, 44).some((x) => x !== 0)) {
        silent = true;
        return;
      }
      audioUrl = URL.createObjectURL(new Blob([wav], { type: 'audio/wav' }));
    } catch (e) {
      audioNote = `The sound could not be decoded: ${(e as Error).message}`;
    }
  }

  async function draw(n: number) {
    const img = await app.videoFrame(info!.id, n);
    if (closed || !canvas) return;
    if (canvas.width !== img.width || canvas.height !== img.height) {
      canvas.width = img.width;
      canvas.height = img.height;
    }
    canvas.getContext('2d')!.putImageData(new ImageData(new Uint8ClampedArray(img.data), img.width, img.height), 0, 0);
    frame = n;
  }

  async function show(n: number) {
    wanted = n;
    while (busy) await busy;
    if (wanted !== n || n === frame) return;
    busy = draw(n).catch((e) => {
      error = (e as Error).message;
      playing = false;
    });
    await busy;
    busy = null;
  }

  function clock(): number {
    if (audio && audioUrl && !audio.paused) return audio.currentTime;
    return startFrame / fps + (performance.now() - startedAt) / 1000;
  }

  async function run() {
    while (playing && !closed && info) {
      const target = Math.floor(clock() * fps);
      if (target >= info.frames) {
        if (loop) {
          await seek(0, true);
          continue;
        }
        playing = false;
        audio?.pause();
        break;
      }
      if (target > frame) await show(target);
      else await new Promise(requestAnimationFrame);
    }
  }

  async function seek(n: number, keepPlaying = playing) {
    startFrame = n;
    startedAt = performance.now();
    if (audio && audioUrl) {
      audio.currentTime = n / fps;
      if (keepPlaying) void audio.play().catch(() => undefined);
    }
    await show(n);
    startedAt = performance.now();
  }

  function play() {
    if (!info) return;
    if (playing) {
      playing = false;
      audio?.pause();
      return;
    }
    const from = frame >= info.frames - 1 ? 0 : frame;
    playing = true;
    void seek(from, true).then(run);
  }

  function scrub(e: Event) {
    playing = false;
    audio?.pause();
    void seek(Number((e.target as HTMLInputElement).value), false);
  }

  function step(d: number) {
    if (!info) return;
    playing = false;
    audio?.pause();
    void seek(Math.min(info.frames - 1, Math.max(0, (wanted >= 0 ? wanted : frame) + d)), false);
  }

  function jump(seconds: number) {
    if (!info) return;
    const n = Math.min(info.frames - 1, Math.max(0, (wanted >= 0 ? wanted : frame) + Math.round(seconds * fps)));
    void seek(n, playing);
  }

  function toggleLoop() {
    loop = !loop;
    localStorage.setItem('videoLoop', loop ? '1' : '0');
  }

  function time(s: number) {
    const m = Math.floor(s / 60);
    return `${m}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
  }

  function savePng() {
    const base = node.name.replace(/\.[^.]+$/, '');
    canvas?.toBlob((b) => b && download(`${base}_frame${frame}.png`, b, 'image/png'), 'image/png');
  }

  function key(e: KeyboardEvent) {
    if (!info || app.dialog || e.ctrlKey || e.metaKey || e.altKey) return;
    const t = e.target as HTMLElement;
    if (t.closest?.('input, textarea, select, [contenteditable], .cm-editor')) return;
    const k = e.key.toLowerCase();
    if (k === ' ') play();
    else if (k === ',') step(-1);
    else if (k === '.') step(1);
    else if (k === 'arrowleft') jump(-1);
    else if (k === 'arrowright') jump(1);
    else if (k === 'l') toggleLoop();
    else if (k === 'm') toggleMute();
    else return;
    e.preventDefault();
    if (t.tagName === 'BUTTON') t.blur();
  }
</script>

<svelte:window onkeydown={key} />

<div class="vv">
  {#if info}
    <div class="bar">
      <span class="badge teal">Bink 2{info.revision}</span>
      <span class="muted">{info.width}×{info.height}</span>
      <span class="muted">{+fps.toFixed(2)} fps</span>
      <span class="muted">{info.frames} frames</span>
      {#if info.alpha}<span class="muted">alpha</span>{/if}
      <span class="muted">{info.audio.length ? `${info.audio.length} sound track${info.audio.length > 1 ? 's' : ''}${silent ? ' (silent)' : ''}` : 'no sound'}</span>
      <span class="grow"></span>
      <button class="btn small" onclick={savePng} disabled={frame < 0}>PNG</button>
    </div>
  {/if}
  <div class="stage">
    {#if error}
      <div class="msg"><Icon name="alert" size={20} /><p>{error}</p></div>
    {:else if !info}
      <div class="msg muted"><Icon name="spinner" size={20} />Reading the video</div>
    {/if}
    <canvas bind:this={canvas} class={{ hidden: !info || !!error }} onclick={play}></canvas>
  </div>
  {#if info}
    <div class="controls">
      <button class="btn small icon" onclick={play} title={playing ? 'Pause (Space)' : 'Play (Space)'} aria-label={playing ? 'Pause' : 'Play'}>
        <svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor">
          {#if playing}<path d="M6 5h4v14H6zM14 5h4v14h-4z" />{:else}<path d="M7 4.5v15L19.5 12z" />{/if}
        </svg>
      </button>
      <button class="btn ghost small icon" onclick={() => step(-1)} title="Previous frame (,)" aria-label="Previous frame">‹</button>
      <button class="btn ghost small icon" onclick={() => step(1)} title="Next frame (.)" aria-label="Next frame">›</button>
      <input class="seek" type="range" min="0" max={info.frames - 1} value={Math.max(0, frame)} oninput={scrub} aria-label="Frame" />
      <span class="mono t">{time(Math.max(0, frame) / fps)} / {time(total)}</span>
      <span class="mono f muted">{frame + 1}/{info.frames}</span>
      {#if audioUrl}
        <button class="btn ghost small icon" onclick={toggleMute} title={muted ? 'Sound on (M)' : 'Mute (M)'} aria-label={muted ? 'Sound on' : 'Mute'}>
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 9h4l5-4v14l-5-4H4z" />
            {#if muted || volume === 0}<path d="M16.5 9.5l5 5M21.5 9.5l-5 5" />{:else}<path d="M16 9a4 4 0 0 1 0 6" />{#if volume > 0.5}<path d="M18.5 6.5a8 8 0 0 1 0 11" />{/if}{/if}
          </svg>
        </button>
        <input class="vol" type="range" min="0" max="1" step="0.05" value={muted ? 0 : volume} oninput={setVolume} aria-label="Volume" title="Volume {Math.round((muted ? 0 : volume) * 100)}%" />
      {/if}
      <button class={['btn ghost small', { on: loop }]} onclick={toggleLoop} title="Play again from the start at the end (L)">Loop</button>
    </div>
    <div class="keys muted">
      <span><kbd>Space</kbd> play or pause</span>
      <span><kbd>,</kbd> <kbd>.</kbd> previous or next frame</span>
      <span><kbd>←</kbd> <kbd>→</kbd> 1 second back or forward</span>
      <span><kbd>L</kbd> loop</span>
      {#if audioUrl}<span><kbd>M</kbd> mute</span>{/if}
    </div>
    {#if silent}<div class="note muted">The sound track of this video is silent. It is there, but it holds no sound.</div>{/if}
    {#if audioNote}<div class="note muted">{audioNote}</div>{/if}
    {#if info.keyframes <= 1 && info.frames > 300}
      <div class="note muted">This video has no jump points, so jumping back means decoding again from the start. That can take a moment.</div>
    {/if}
  {/if}
  {#if audioUrl}<audio bind:this={audio} src={audioUrl} preload="auto"></audio>{/if}
</div>

<style>
  .vv {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .bar,
  .controls {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    font-size: 12px;
  }
  .bar {
    border-bottom: 1px solid var(--line);
    flex-wrap: wrap;
  }
  .controls {
    border-top: 1px solid var(--line);
  }
  .grow {
    flex: 1;
  }
  .stage {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template: minmax(0, 1fr) / minmax(0, 1fr);
    place-items: center;
    padding: 12px;
    overflow: hidden;
    background: repeating-conic-gradient(#1b1824 0 25%, #15121d 0 50%) 0 0 / 20px 20px;
  }
  canvas {
    max-width: 100%;
    max-height: 100%;
    cursor: pointer;
    grid-area: 1 / 1;
  }
  .hidden {
    display: none;
  }
  .msg {
    grid-area: 1 / 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    text-align: center;
  }
  .msg p {
    margin: 0;
    max-width: 360px;
  }
  .seek {
    flex: 1;
    min-width: 60px;
    accent-color: var(--accent);
  }
  .vol {
    width: 70px;
    accent-color: var(--accent);
  }
  .t {
    font-size: 11.5px;
  }
  .f {
    font-size: 11px;
    min-width: 60px;
    text-align: right;
  }
  .on {
    color: var(--accent);
  }
  .keys {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 16px;
    padding: 0 10px 8px;
    font-size: 11.5px;
  }
  .note {
    padding: 0 10px 8px;
    font-size: 11.5px;
  }
</style>

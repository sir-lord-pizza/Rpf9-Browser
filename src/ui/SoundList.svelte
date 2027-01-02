<script lang="ts">
  import { onDestroy, tick, untrack } from 'svelte';
  import { app } from '../lib/app.svelte';
  import type { ViewPart } from '../lib/parts';
  import { count, download, fileName } from '../lib/format';
  import type { TreeNode } from '../lib/tree';
  import Icon from './Icon.svelte';

  interface Sound {
    at: number;
    label: string;
    seconds: number | null;
  }

  let { list, node }: { list: Uint8Array; node: TreeNode } = $props();

  const ROW = 34;
  const EXT: Record<string, string> = { 'audio/ogg': 'opus', 'audio/wav': 'wav' };
  const sounds = untrack(() => JSON.parse(new TextDecoder().decode(list)) as Sound[]);

  let height = $state(400);
  let scrollTop = $state(0);
  let current = $state.raw<Sound | null>(null);
  let busy = $state.raw<Sound | null>(null);
  let playing = $state(false);
  let error = $state('');
  let url = $state('');
  let player = $state<HTMLAudioElement>();
  let loaded: ViewPart | null = null;
  let token = 0;

  let start = $derived(Math.max(0, Math.floor(scrollTop / ROW) - 5));
  let visible = $derived(sounds.slice(start, start + Math.ceil(height / ROW) + 10));

  onDestroy(() => {
    token++;
    if (url) URL.revokeObjectURL(url);
  });

  function time(s: number | null): string {
    if (s === null) return '';
    if (s < 60) return `${s.toFixed(1)} s`;
    const whole = Math.round(s);
    return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, '0')}`;
  }

  async function play(s: Sound) {
    if (s === current && url && player) return player.paused ? void player.play() : player.pause();
    const my = ++token;
    player?.pause();
    current = s;
    busy = s;
    error = '';
    loaded = null;
    if (url) URL.revokeObjectURL(url);
    url = '';
    try {
      const p = await app.sound(node, s.at);
      if (my !== token) return;
      loaded = p;
      if (p.kind !== 'audio') {
        error = 'This sound could not be converted, so it cannot play here. You can still save it.';
        return;
      }
      url = URL.createObjectURL(new Blob([p.data as BlobPart], { type: p.mime }));
      await tick();
      await player?.play();
    } catch (e) {
      if (my === token) error = (e as Error).message;
    } finally {
      if (my === token) busy = null;
    }
  }

  async function save(s: Sound) {
    try {
      const p = s === current && loaded ? loaded : await app.sound(node, s.at);
      const name = fileName(node.name);
      download(`${name}${sounds.length > 1 ? `_${String(s.at + 1).padStart(3, '0')}` : ''}.${EXT[p.mime] ?? 'xma'}`, p.data as BlobPart, p.mime);
    } catch (e) {
      app.toast('error', (e as Error).message);
    }
  }
</script>

<div class="top">
  <div class="now">
    <span class="label">{current ? current.label : 'Press play on a sound to hear it'}</span>
    <span class="muted">{count(sounds.length)} {sounds.length === 1 ? 'sound' : 'sounds'}</span>
  </div>
  <audio controls src={url || undefined} bind:this={player} onplay={() => (playing = true)} onpause={() => (playing = false)} onemptied={() => (playing = false)}></audio>
  {#if error}<div class="error">{error}</div>{/if}
</div>
<div class="rows" bind:clientHeight={height} onscroll={(e) => (scrollTop = e.currentTarget.scrollTop)}>
  <div style="height:{sounds.length * ROW}px; position:relative">
    {#each visible as s, k (s.at)}
      <div class={['row', { on: s === current }]} style="top:{(start + k) * ROW}px; height:{ROW}px">
        <button class="btn ghost small icon" onclick={() => play(s)} title={s === current && playing ? 'Pause' : 'Play'} aria-label="{s === current && playing ? 'Pause' : 'Play'} {s.label}">
          <Icon name={s === busy ? 'spinner' : s === current && playing ? 'pause' : 'play'} size={14} />
        </button>
        <span class="label">{s.label}</span>
        <span class="muted">{time(s.seconds)}</span>
        <button class="btn ghost small icon" onclick={() => save(s)} title="Save this sound" aria-label="Save {s.label}"><Icon name="download" size={14} /></button>
      </div>
    {/each}
  </div>
</div>
<div class="note muted">Sounds are converted when you play or save them. Opus sounds stay as they are stored. Xbox XMA2 sounds become WAV, because browsers cannot play XMA2.</div>

<style>
  .top {
    padding: 10px 12px;
    border-bottom: 1px solid var(--line);
  }
  .now {
    display: flex;
    gap: 10px;
    margin-bottom: 6px;
    font-size: 12px;
  }
  .label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--mono);
  }
  audio {
    display: block;
    width: 100%;
    height: 32px;
  }
  .error {
    margin-top: 6px;
    font-size: 12px;
    color: var(--red);
  }
  .rows {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .row {
    position: absolute;
    left: 0;
    right: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 12px;
    font-size: 12px;
  }
  .row:hover {
    background: var(--hover);
  }
  .row.on {
    background: var(--sel);
  }
  .note {
    padding: 6px 12px;
    font-size: 11.5px;
    border-top: 1px solid var(--line);
  }
</style>

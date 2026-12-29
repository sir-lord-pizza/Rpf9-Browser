<script lang="ts">
  import { count } from '../lib/format';
  import { pieces } from '../lib/gfx/draw';
  import type { Font } from '../lib/gfx/swf';

  let { font }: { font: Font } = $props();
  const PAGE = 300;
  let shown = $state(PAGE);
  let find = $state('');
  let glyphs = $derived.by(() => {
    const want = new Set([...find].map((c) => c.codePointAt(0)));
    return font.codes.map((code, i) => ({ code, i })).filter((g) => !want.size || want.has(g.code));
  });

  $effect(() => {
    void font;
    void find;
    shown = PAGE;
  });

  const path = (i: number) => pieces(font.glyph(i)).map((p) => p.path).join('');

  function scroll(e: Event) {
    const t = e.currentTarget as HTMLElement;
    if (t.scrollTop + t.clientHeight > t.scrollHeight - 300 && shown < glyphs.length) shown += PAGE;
  }
</script>

<div class="bar">
  <span class="muted">{font.codes.length ? `${count(font.codes.length)} characters` : 'No characters. The game takes this font from its shared font file.'}</span>
  <input class="input" placeholder="Type characters to find them" bind:value={find} />
</div>
<div class="glyphs" onscroll={scroll}>
  {#each glyphs.slice(0, shown) as g (g.i)}
    <div class="glyph" title="U+{g.code.toString(16).toUpperCase().padStart(4, '0')}">
      <svg viewBox="-100 -1000 1224 1350"><path d={path(g.i)} fill="currentColor" fill-rule="evenodd" /></svg>
      <span>{String.fromCodePoint(g.code)}</span>
    </div>
  {/each}
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--line);
    font-size: 12px;
  }
  .input {
    height: 26px;
    width: 220px;
  }
  .glyphs {
    flex: 1;
    min-height: 0;
    overflow: auto;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(64px, 1fr));
    align-content: start;
    gap: 6px;
    padding: 12px;
  }
  .glyph {
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 4px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--bg-2);
  }
  .glyph span {
    font-size: 11px;
    color: var(--fg-3);
    min-height: 16px;
  }
  svg {
    width: 44px;
    height: 48px;
  }
</style>

<script lang="ts">
  let { data }: { data: Uint8Array } = $props();

  const ROW = 20;
  const PER = 16;
  // browsers do not go much higher
  const HIGHEST = 15_000_000;
  let scroller = $state<HTMLDivElement>();
  let scrollTop = $state(0);
  let height = $state(400);
  let goto = $state('');
  let mark = $state(-1);

  let rows = $derived(Math.ceil(data.length / PER));
  let whole = $derived(rows * ROW + 8);
  let shown = $derived(Math.min(whole, HIGHEST));
  // in a large file, each step of the scroll bar is more than one pixel
  let stretch = $derived(shown < whole ? (whole - height) / (shown - height) : 1);
  let top = $derived(scrollTop * stretch);
  let start = $derived(Math.max(0, Math.floor(top / ROW) - 10));
  let lines = $derived.by(() => {
    const out: { off: number; hex: string[]; ascii: string }[] = [];
    const end = Math.min(rows, start + Math.ceil(height / ROW) + 20);
    for (let r = start; r < end; r++) {
      const off = r * PER;
      const hex: string[] = [];
      let ascii = '';
      for (let i = 0; i < PER; i++) {
        const b = data[off + i];
        if (off + i >= data.length) {
          hex.push('  ');
          ascii += ' ';
        } else {
          hex.push(b.toString(16).padStart(2, '0'));
          ascii += b >= 32 && b < 127 ? String.fromCharCode(b) : '·';
        }
      }
      out.push({ off, hex, ascii });
    }
    return out;
  });

  $effect(() => {
    void data;
    mark = -1;
    if (scroller) scroller.scrollTop = 0;
  });

  function jump(e: Event) {
    e.preventDefault();
    const v = goto.trim();
    const off = v.toLowerCase().startsWith('0x') ? parseInt(v, 16) : /[a-f]/i.test(v) ? parseInt(v, 16) : parseInt(v, 10);
    if (!Number.isFinite(off) || off < 0 || off >= data.length || !scroller) return;
    mark = off;
    scroller.scrollTop = (Math.floor(off / PER) * ROW - scroller.clientHeight / 3) / stretch;
  }
</script>

<div class="hex">
  <form class="bar" onsubmit={jump}>
    <input class="input" placeholder="Go to offset (0x1A0 or 416)" bind:value={goto} />
    <span class="muted">{rows.toLocaleString('en-US')} rows</span>
  </form>
  <div class="body mono" bind:this={scroller} bind:clientHeight={height} onscroll={() => (scrollTop = scroller!.scrollTop)}>
    <div style="height:{shown}px; position:relative; overflow:hidden">
      {#each lines as l (l.off)}
        <div class="line" style="top:{(l.off / PER) * ROW + 4 - top + scrollTop}px">
          <span class="off">{l.off.toString(16).toUpperCase().padStart(8, '0')}</span>
          <span class="bytes">
            {#each l.hex as h, i}<span class:gap={i === 8} class:mark={l.off + i === mark} class:zero={h === '00'}>{h}</span>{/each}
          </span>
          <span class="ascii">{l.ascii}</span>
        </div>
      {/each}
    </div>
  </div>
</div>

<style>
  .hex {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--line);
    font-size: 12px;
  }
  .bar .input {
    height: 26px;
    width: 220px;
    font-size: 12px;
  }
  .body {
    flex: 1;
    overflow: auto;
    font-size: 12px;
  }
  .line {
    position: absolute;
    left: 0;
    height: 20px;
    display: flex;
    gap: 18px;
    padding: 0 14px;
    align-items: center;
    white-space: pre;
  }
  .off {
    color: var(--fg-3);
  }
  .bytes {
    display: flex;
    gap: 6px;
    color: var(--fg-1);
  }
  .bytes .gap {
    margin-left: 8px;
  }
  .bytes .zero {
    color: var(--fg-3);
  }
  .bytes .mark {
    background: var(--accent);
    color: #1a0b13;
    border-radius: 2px;
  }
  .ascii {
    color: var(--teal);
    opacity: 0.85;
  }
</style>

<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { bytes, count } from '../lib/format';
  import { extOf } from '../lib/kinds';
  import { search } from '../lib/search.svelte';
  import { ancestors, isContainer, type TreeNode } from '../lib/tree';
  import Icon from './Icon.svelte';
  import { iconFor } from './icons';

  const ROW = 28;
  const HEAD = 30;
  let scroller = $state<HTMLDivElement>();
  let scrollTop = $state(0);
  let height = $state(400);
  let filter = $state('');
  let sortKey = $state<'name' | 'type' | 'size' | 'stored'>('name');
  let sortDir = $state(1);
  let verifying = $state(false);
  let verified = $state<{ id: number; ok: boolean; text: string } | null>(null);

  let dir = $derived(app.dir);
  let st = $derived.by(() => {
    void app.version;
    return { loading: !!dir?.loading, error: dir?.error ?? '', info: dir?.info, filled: !!dir?.children?.length };
  });
  let crumbs = $derived(dir ? ancestors(dir) : []);

  function typeOf(n: TreeNode): string {
    if (n.kind === 'dir') return 'Folder';
    if (n.kind === 'archive') return 'Archive';
    if (n.kind === 'store') return 'Texture store';
    if (n.kind === 'texture') return n.storeTexture?.format ?? 'Texture';
    return extOf(n.name).toUpperCase() || 'File';
  }

  let items = $derived.by(() => {
    void app.version;
    const list = dir?.children ?? [];
    const f = filter.trim().toLowerCase();
    const filtered = f ? list.filter((n) => n.name.toLowerCase().includes(f) || n.row?.[2].includes(f)) : list.slice();
    const key = sortKey;
    const dirSign = sortDir;
    filtered.sort((a, b) => {
      const ca = isContainer(a) ? 0 : 1;
      const cb = isContainer(b) ? 0 : 1;
      if (ca !== cb) return ca - cb;
      if (key === 'name' && !!a.unnamed !== !!b.unnamed) return a.unnamed ? 1 : -1;
      let r = 0;
      if (key === 'name') r = a.name.localeCompare(b.name, undefined, { numeric: true });
      else if (key === 'type') r = typeOf(a).localeCompare(typeOf(b)) || a.name.localeCompare(b.name);
      else if (key === 'size') r = a.size - b.size;
      else r = (a.row?.[7] ?? a.size) - (b.row?.[7] ?? b.size);
      return r * dirSign;
    });
    return filtered;
  });

  const FIXED = 110 + 90 + 90 + 150 + 16;
  let measure: CanvasRenderingContext2D | null = null;
  let nameWidth = $derived.by(() => {
    measure ??= document.createElement('canvas').getContext('2d');
    if (!measure || !scroller) return 240;
    const st = getComputedStyle(scroller);
    let max = 0;
    for (const n of items) max = Math.max(max, n.name.length);
    const longest = [];
    for (const n of items) if (n.name.length >= max * 0.8 && longest.length < 60) longest.push(n);
    let w = 0;
    for (const n of longest) {
      measure.font = n.unnamed ? `12px ${st.getPropertyValue('--mono')}` : `${st.fontSize} ${st.fontFamily}`;
      w = Math.max(w, measure.measureText(n.name).width);
    }
    return Math.ceil(w) + 23 + 12 + 8;
  });
  let tableWidth = $derived(Math.max(nameWidth, 160) + FIXED);

  let start = $derived(Math.max(0, Math.floor((scrollTop - HEAD) / ROW) - 10));
  let visible = $derived(items.slice(start, start + Math.ceil(height / ROW) + 20));

  $effect(() => {
    void dir;
    filter = '';
    verified = null;
    if (scroller) scroller.scrollTop = 0;
  });

  $effect(() => {
    const f = app.file;
    const i = f ? items.indexOf(f) : -1;
    if (i < 0 || !scroller) return;
    const top = i * ROW;
    if (top < scroller.scrollTop || top + ROW + HEAD > scroller.scrollTop + scroller.clientHeight) scroller.scrollTop = top - scroller.clientHeight / 2;
  });

  function sortBy(k: typeof sortKey) {
    if (sortKey === k) sortDir = -sortDir;
    else {
      sortKey = k;
      sortDir = k === 'name' || k === 'type' ? 1 : -1;
    }
  }

  function open(n: TreeNode) {
    if (isContainer(n)) void app.navigate(n);
    else app.select(n);
  }

  function keydown(e: KeyboardEvent) {
    if ((e.target as HTMLElement).tagName === 'INPUT') return;
    const i = app.file ? items.indexOf(app.file) : -1;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const j = Math.max(0, Math.min(items.length - 1, i + (e.key === 'ArrowDown' ? 1 : -1)));
      const n = items[j];
      if (!n) return;
      app.select(n);
      const top = j * ROW;
      if (scroller && (top < scroller.scrollTop || top + ROW + HEAD > scroller.scrollTop + scroller.clientHeight - ROW)) scroller.scrollTop = top - scroller.clientHeight / 2;
    } else if (e.key === 'Enter' && app.file) {
      open(app.file);
    } else if (e.key === 'Backspace' && dir?.parent) {
      void app.navigate(dir.parent);
    }
  }

  async function verify() {
    if (!dir || dir.kind !== 'archive') return;
    verifying = true;
    try {
      const r = await app.verify(dir);
      verified = { id: dir.id, ok: r.ok, text: r.ok ? 'Signature is valid. This archive is unchanged.' : r.problems.slice(0, 3).join(' ') };
    } catch (e) {
      verified = { id: dir.id, ok: false, text: (e as Error).message };
    } finally {
      verifying = false;
    }
  }

  function searchHere() {
    search.start = dir;
    app.mode = 'search';
  }

  function extractHere() {
    app.extractTarget = dir;
    app.dialog = 'extract';
  }

  let needsKey = $derived(/key|encrypt|IV/i.test(st.error));
</script>

<svelte:window onkeydown={keydown} />

<div class="list">
  <div class="bar">
    <div class="crumbs">
      <button class="btn ghost small icon" disabled={!dir?.parent} onclick={() => dir?.parent && app.navigate(dir.parent)} title="Up (Backspace)" aria-label="Up">
        <Icon name="up" size={14} />
      </button>
      {#each crumbs as c, i (c.id)}
        {#if i > 0}<span class="sep">/</span>{/if}
        <button class="crumb" class:last={i === crumbs.length - 1} onclick={() => app.navigate(c)}>{c.name}</button>
      {/each}
    </div>
    <div class="tools">
      <input class="input small" placeholder="Filter this folder" bind:value={filter} />
      <button class="btn small" onclick={searchHere} title="Search inside this folder"><Icon name="search" size={13} />Search here</button>
      <button class="btn small" onclick={extractHere} disabled={!st.filled}><Icon name="download" size={13} />Extract</button>
    </div>
  </div>

  {#if dir?.kind === 'archive' && st.info}
    <div class="summary">
      <span class="badge accent">RPF9</span>
      {#if st.info.encrypted}<span class="badge amber"><Icon name="lock" size={10} />&nbsp;Encrypted TOC</span>{:else}<span class="badge">Not encrypted</span>{/if}
      <span class="muted">{count(st.info.entries)} entries</span>
      <span class="muted">{bytes(st.info.size)}</span>
      <span class="muted mono">id {st.info.id}</span>
      <span class="grow"></span>
      {#if verified && verified.id === dir.id}
        <span class="badge {verified.ok ? 'green' : 'red'}" title={verified.text}>{verified.ok ? 'Signature valid' : 'Signature problem'}</span>
      {/if}
      {#if st.info.signed}
        <button class="btn ghost small" onclick={verify} disabled={verifying}>
          <Icon name={verifying ? 'spinner' : 'shield'} size={13} />Check signature
        </button>
      {/if}
    </div>
  {/if}

  {#if !dir}
    <div class="empty muted">Pick a folder or archive on the left.</div>
  {:else if st.loading}
    <div class="empty muted"><Icon name="spinner" size={18} />Reading the table of contents</div>
  {:else if st.error}
    <div class="empty">
      <div class="err">
        <Icon name="alert" size={18} />
        <div>
          <b>This archive could not be opened.</b>
          <p>{st.error}</p>
          {#if needsKey}
            <button class="btn primary small" onclick={() => (app.dialog = 'keys')}><Icon name="key" size={13} />Load keys</button>
          {/if}
        </div>
      </div>
    </div>
  {:else}
    <div class="body" bind:this={scroller} bind:clientHeight={height} onscroll={() => (scrollTop = scroller!.scrollTop)} role="grid" tabindex="0">
      <div class="table" style="min-width:{tableWidth}px">
      <div class="head" role="row">
      <button class="c name" onclick={() => sortBy('name')}>Name {sortKey === 'name' ? (sortDir > 0 ? '↑' : '↓') : ''}</button>
      <button class="c type" onclick={() => sortBy('type')}>Type {sortKey === 'type' ? (sortDir > 0 ? '↑' : '↓') : ''}</button>
      <button class="c num" onclick={() => sortBy('size')}>Size {sortKey === 'size' ? (sortDir > 0 ? '↑' : '↓') : ''}</button>
      <button class="c num" onclick={() => sortBy('stored')}>Stored {sortKey === 'stored' ? (sortDir > 0 ? '↑' : '↓') : ''}</button>
      <span class="c flags">Storage</span>
    </div>
      <div style="height:{items.length * ROW}px; position:relative">
        {#each visible as n, k (n.id)}
          <div
            class="r"
            class:sel={app.file === n}
            style="top:{(start + k) * ROW}px"
            role="row"
            tabindex="-1"
            onclick={() => app.select(n)}
            ondblclick={() => open(n)}
            onkeydown={() => {}}
          >
            <span class="c name">
              <span class="ico {n.kind}"><Icon name={iconFor(n)} size={15} /></span>
              <span class="nm" class:hash={n.unnamed} title={n.unnamed ? "The name of this file is not known, so it shows as its name hash" : undefined}>{n.name}</span>
            </span>
            <span class="c type muted">{typeOf(n)}</span>
            <span class="c num">{n.kind === 'dir' || n.kind === 'store' ? (n.children ? bytes(n.size) : '') : n.kind === 'texture' ? `${n.storeTexture?.width}×${n.storeTexture?.height}` : bytes(n.size)}</span>
            <span class="c num muted">{n.row ? bytes(n.row[7]) : ''}</span>
            <span class="c flags">
              {#if n.row}
                {#if n.row[12] !== 'none'}<span class="badge">{n.row[12]}</span>{/if}
                {#if n.row[13]}<span class="badge amber" title="Encrypted"><Icon name="lock" size={10} /></span>{/if}
                {#if n.row[9] > 0}<span class="badge teal" title="Resource: virtual and physical memory blocks">rsc</span>{/if}
              {/if}
            </span>
          </div>
        {/each}
      </div>
      </div>
      {#if !items.length}
        <div class="empty muted">{filter ? 'Nothing matches this filter.' : 'This folder is empty.'}</div>
      {/if}
    </div>
    <div class="foot muted">{count(items.length)} items{filter ? ` match "${filter}"` : ''}</div>
  {/if}
</div>

<style>
  .list {
    height: 100%;
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--line);
    min-height: 46px;
  }
  .crumbs {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 2px;
    min-width: 0;
    overflow: hidden;
  }
  .crumb {
    border: 0;
    background: none;
    padding: 3px 5px;
    border-radius: 4px;
    color: var(--fg-2);
    white-space: nowrap;
    max-width: 260px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .crumb:hover {
    background: var(--hover);
    color: var(--fg);
  }
  .crumb.last {
    color: var(--fg);
    font-weight: 600;
  }
  .sep {
    color: var(--fg-3);
  }
  .tools {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .input.small {
    height: 26px;
    width: 170px;
    font-size: 12px;
  }
  .summary {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--line);
    background: var(--bg-1);
    font-size: 12px;
  }
  .grow {
    flex: 1;
  }
  .table {
    min-height: 100%;
  }
  .head {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--bg);
    display: flex;
    height: 30px;
    align-items: center;
    border-bottom: 1px solid var(--line);
    padding: 0 8px;
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }
  .head .c {
    border: 0;
    background: none;
    color: var(--fg-3);
    text-align: left;
    font-weight: 600;
    padding: 0 6px;
    height: 100%;
    font-size: inherit;
    letter-spacing: inherit;
    text-transform: inherit;
  }
  .head span.c {
    display: flex;
    align-items: center;
    height: 100%;
    color: var(--fg-3);
    font-weight: 600;
  }
  .head button.c:hover {
    color: var(--fg-1);
  }
  .body {
    flex: 1;
    overflow: auto;
    outline: none;
    position: relative;
  }
  .r {
    position: absolute;
    left: 0;
    right: 0;
    height: 28px;
    display: flex;
    align-items: center;
    padding: 0 8px;
    cursor: default;
  }
  .r:hover {
    background: var(--hover);
  }
  .r.sel {
    background: var(--sel);
  }
  .c {
    padding: 0 6px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .c.name {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .c.type {
    width: 110px;
    flex: none;
  }
  .c.num {
    width: 90px;
    flex: none;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .head .c.num {
    text-align: right;
  }
  .c.flags {
    width: 150px;
    flex: none;
    display: flex;
    gap: 4px;
    padding-left: 14px;
  }
  .nm {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .nm.hash {
    font-family: var(--mono);
    font-size: 12px;
    color: var(--fg-1);
  }
  .ico {
    color: var(--fg-2);
    display: flex;
  }
  .ico.archive {
    color: var(--accent);
  }
  .ico.store,
  .ico.texture {
    color: var(--teal);
  }
  .ico.dir {
    color: #b9a7e8;
  }
  .foot {
    height: 26px;
    display: flex;
    align-items: center;
    padding: 0 14px;
    border-top: 1px solid var(--line);
    font-size: 11.5px;
  }
  .empty {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    padding: 40px 20px;
  }
  .err {
    display: flex;
    gap: 12px;
    max-width: 520px;
    padding: 16px 18px;
    border-radius: var(--radius);
    border: 1px solid rgba(255, 107, 107, 0.3);
    background: var(--red-bg);
    color: var(--fg);
  }
  .err :global(svg) {
    color: var(--red);
    margin-top: 2px;
  }
  .err p {
    margin: 4px 0 10px;
    color: var(--fg-1);
    word-break: break-word;
  }
</style>

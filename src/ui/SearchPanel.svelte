<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { extract } from '../lib/extract.svelte';
  import { bytes, count, duration } from '../lib/format';
  import { search, type ResultRow } from '../lib/search.svelte';
  import { isContainer, pathOf } from '../lib/tree';
  import ContextMenu from './ContextMenu.svelte';
  import Icon from './Icon.svelte';
  import { iconFor } from './icons';

  const o = search.options;
  let input = $state<HTMLInputElement>();
  let expanded = $state(new Set<number>());

  $effect(() => {
    input?.focus();
  });

  function submit(e: Event) {
    e.preventDefault();
    expanded = new Set();
    void search.run();
  }

  let menu = $state.raw<{ x: number; y: number; row: ResultRow; nth: number } | null>(null);

  async function openRow(r: ResultRow, nth = -1) {
    const m = r.hit?.matches[nth];
    if (m?.line) await app.openSearchResult(r.node, m.line, m.column, m.end - m.start, m.find, nth, m.code);
    else if (isContainer(r.node)) await app.navigate(r.node);
    else await app.openSearchResult(r.node, 0, 0, 0);
  }

  async function browseRow(r: ResultRow, nth: number) {
    await openRow(r, nth);
    app.mode = 'browse';
  }

  function ask(e: MouseEvent, row: ResultRow, nth = -1) {
    e.preventDefault();
    // the menu key of a keyboard has no place on the screen
    const at = (e.currentTarget as HTMLElement).getBoundingClientRect();
    menu = { x: e.clientX || at.left + 40, y: e.clientY || at.bottom, row, nth };
  }

  let choices = $derived.by(() => {
    if (!menu) return [];
    const { row, nth } = menu;
    const browse = { label: 'Open in Browse', run: () => browseRow(row, nth) };
    return isContainer(row.node) ? [browse] : [{ label: 'Open', run: () => openRow(row, nth) }, browse];
  });

  function toggle(i: number) {
    const s = new Set(expanded);
    if (s.has(i)) s.delete(i);
    else s.add(i);
    expanded = s;
  }

  // thousands of results at once make the page slow, so the next ones come when you get near the end
  const PAGE = 300;
  let shown = $state(PAGE);
  $effect(() => {
    void search.started;
    shown = PAGE;
  });
  function scroll(e: Event) {
    const t = e.currentTarget as HTMLElement;
    if (t.scrollTop + t.clientHeight > t.scrollHeight - 1000 && shown < search.results.length) shown += PAGE;
  }

  let progress = $derived(search.total ? Math.round((search.done / search.total) * 100) : 0);
</script>

<div class="search">
  <form class="form" onsubmit={submit}>
    <div class="line">
      <div class="modes">
        <button class={{ on: o.mode === 'names' }} type="button" onclick={() => (o.mode = 'names')}>In file names</button>
        <button class={{ on: o.mode === 'contents' }} type="button" onclick={() => (o.mode = 'contents')}>In file contents</button>
      </div>
      <div class="where">
        <span class="muted">Search in</span>
        <span class="badge accent" title={search.start ? pathOf(search.start) : ''}>{search.start ? pathOf(search.start) : 'Everything that is open'}</span>
        {#if search.start}<button type="button" class="btn ghost small" onclick={() => (search.start = null)}>Use everything</button>{/if}
        {#if app.dir && app.dir !== search.start}<button type="button" class="btn ghost small" onclick={() => (search.start = app.dir)}>Use current folder</button>{/if}
      </div>
    </div>
    <div class="query">
      <Icon name="search" size={16} />
      <input bind:this={input} bind:value={o.text} placeholder={o.mode === 'contents' ? 'Text, hash or native to find inside files, for example 0x0EE2DFB2' : 'Part of a name or path, for example vehicles.meta'} spellcheck="false" />
      <label class="check" title="Match upper and lower case exactly"><input type="checkbox" bind:checked={o.matchCase} />Aa</label>
      <label class="check" title="Regular expression"><input type="checkbox" bind:checked={o.regex} />.*</label>
      {#if search.running}
        <button type="button" class="btn" onclick={() => search.cancel()}><Icon name="x" size={14} />Stop</button>
      {:else}
        <button class="btn primary" type="submit">Search</button>
      {/if}
    </div>
    <div class="filters">
      <label>
        <span>Files to include</span>
        <input class="input" bind:value={o.include} placeholder="*.xml, *.meta, data/**" spellcheck="false" />
      </label>
      <label>
        <span>Files or folders to leave out</span>
        <input class="input" bind:value={o.exclude} placeholder="*.zbn, audio/**" spellcheck="false" />
      </label>
      {#if o.mode === 'contents'}
        <label class="small">
          <span>Max file size (MB)</span>
          <input class="input" type="number" min="0" bind:value={o.maxSizeMB} />
        </label>
      {/if}
      <div class="checks">
        <label class="check"><input type="checkbox" bind:checked={o.recursive} />Include subfolders</label>
        <label class="check"><input type="checkbox" bind:checked={o.nested} />Look inside nested archives</label>
      </div>
    </div>
  </form>

  {#if search.error}
    <div class="error"><Icon name="alert" size={14} />{search.error}</div>
  {/if}

  {#if search.running || search.phase}
    <div class="status">
      {#if search.running}<Icon name="spinner" size={13} />{/if}
      <span>{search.phase}</span>
      {#if search.total}<span class="muted">{count(search.done)} of {count(search.total)} files</span>{/if}
      {#if search.bytes}<span class="muted">{bytes(search.bytes)} read</span>{/if}
      <span class="muted">{duration(search.elapsed)}</span>
      <span class="grow"></span>
      <span><b>{count(search.found)}</b> {o.mode === 'contents' ? 'files' : 'results'}{#if o.mode === 'contents'}, <b>{count(search.matches)}</b> matches{/if}</span>
      {#if search.failed}<span class="badge red" title="These files could not be read">{search.failed} unreadable</span>{/if}
      {#if search.found > search.results.length}<span class="badge amber" title="Extract saves all of them">The list shows the first {count(search.results.length)}</span>{/if}
      {#if !search.running && search.found}
        <button class="btn small" onclick={() => extract.ask(search.target())} title="Save everything that was found"><Icon name="download" size={13} />Extract results</button>
      {/if}
    </div>
    {#if search.running && search.total}
      <div class="progress"><div style="width:{progress}%"></div></div>
    {/if}
  {/if}

  {#if search.raw.length}
    <div class="raw muted">
      <span>{count(search.raw.length)} {search.found ? 'more ' : ''}{search.raw.length === 1 ? 'file has' : 'files have'} the same bytes somewhere, but the page cannot show the hash in there. That is often a coincidence.</span>
      <button class="btn small" onclick={() => search.showRaw()}>Show them</button>
    </div>
  {/if}

  <div class="results" onscroll={scroll}>
    {#each search.results.slice(0, shown) as r, i (i)}
      <div class="res">
        <div class="file" role="button" tabindex="0" onclick={() => (r.hit ? toggle(i) : openRow(r))} onkeydown={(e) => e.key === 'Enter' && (r.hit ? toggle(i) : openRow(r))} oncontextmenu={(e) => ask(e, r)}>
          {#if r.hit}<span class={['tw', { open: !expanded.has(i) }]}><Icon name="chevron" size={11} /></span>{/if}
          <span class="ico {r.node.kind}"><Icon name={iconFor(r.node)} size={14} /></span>
          <span class="nm">{r.node.name}</span>
          <span class="pth muted">{r.path}</span>
          {#if r.hit}<span class="badge">{r.hit.matches.length}{r.hit.more ? '+' : ''}</span>{/if}
          <button class="btn ghost small" onclick={(e) => (e.stopPropagation(), openRow(r))}>Open</button>
        </div>
        {#if r.hit && !expanded.has(i)}
          {#each r.hit.matches.slice(0, 20) as m, j (j)}
            <button class="match" onclick={() => openRow(r, j)} oncontextmenu={(e) => ask(e, r, j)}>
              <span class="ln mono">{m.code ? '' : m.line || ''}</span>
              <span class="pv mono">{m.preview.slice(0, m.start)}<mark>{m.preview.slice(m.start, m.end)}</mark>{m.preview.slice(m.end)}</span>
            </button>
          {/each}
          {#if r.hit.matches.length > 20}<div class="more muted">{r.hit.matches.length - 20}{r.hit.more ? '+' : ''} more matches. Open the file to see them all.</div>{/if}
        {/if}
      </div>
    {:else}
      {#if !search.running && search.phase === 'Done'}
        <div class="none muted">Nothing found.</div>
      {:else if !search.running && !search.phase}
        <div class="none muted">
          <p>Search the names or the contents of every file in the open archives, nested archives included.</p>
          <p>To list files by the include and leave out patterns alone, choose <b>In file names</b> and keep the search text empty. Everything that is found can be extracted at once.</p>
          <p>Patterns: <kbd>*</kbd> is any text within one folder, <kbd>**</kbd> is any number of folders, <kbd>?</kbd> is one character. A pattern without <kbd>/</kbd> checks only the file name.</p>
        </div>
      {/if}
    {/each}
  </div>
</div>

{#if menu}
  <ContextMenu x={menu.x} y={menu.y} items={choices} onclose={() => (menu = null)} />
{/if}

<style>
  .search {
    height: 100%;
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .form {
    padding: 12px 14px;
    border-bottom: 1px solid var(--line);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }
  .modes {
    display: flex;
    background: var(--bg-2);
    border: 1px solid var(--line);
    border-radius: 6px;
    padding: 2px;
  }
  .modes button {
    border: 0;
    background: none;
    color: var(--fg-2);
    padding: 4px 10px;
    border-radius: 4px;
    font-size: 12px;
    font-weight: 500;
  }
  .modes button.on {
    background: var(--bg-4);
    color: var(--fg);
  }
  .where {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    min-width: 0;
  }
  .where .badge {
    max-width: 340px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .query {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 6px 0 12px;
    height: 40px;
    border-radius: var(--radius);
    border: 1px solid var(--line-2);
    background: var(--bg-1);
  }
  .query:focus-within {
    border-color: var(--accent-line);
  }
  .query :global(svg) {
    color: var(--fg-2);
  }
  .query input:not([type]) {
    flex: 1;
    border: 0;
    background: none;
    outline: none;
    font-size: 14px;
    min-width: 0;
  }
  .query .check {
    font-family: var(--mono);
    font-size: 12px;
  }
  .filters {
    display: flex;
    gap: 10px;
    flex-wrap: wrap;
    align-items: flex-end;
  }
  .filters label:not(.check) {
    display: flex;
    flex-direction: column;
    gap: 4px;
    flex: 1;
    min-width: 180px;
    font-size: 11.5px;
    color: var(--fg-2);
  }
  .filters label.small {
    flex: 0 0 120px;
    min-width: 0;
  }
  .filters .input {
    height: 28px;
    font-size: 12px;
  }
  .checks {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
  }
  .error {
    display: flex;
    gap: 8px;
    align-items: center;
    padding: 8px 14px;
    color: var(--red);
    background: var(--red-bg);
    border-bottom: 1px solid var(--line);
  }
  .status {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 7px 14px;
    font-size: 12px;
    border-bottom: 1px solid var(--line);
    background: var(--bg-1);
  }
  .grow {
    flex: 1;
  }
  .progress {
    height: 2px;
    background: var(--bg-3);
  }
  .progress div {
    height: 100%;
    background: var(--accent);
    transition: width 0.2s;
  }
  .raw {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 14px;
    border-bottom: 1px solid var(--line);
    font-size: 12px;
  }
  .results {
    flex: 1;
    overflow: auto;
    padding: 4px 0 20px;
  }
  .file {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 4px 14px;
    cursor: pointer;
    min-height: 30px;
  }
  .file:hover {
    background: var(--hover);
  }
  .tw {
    color: var(--fg-3);
    transition: transform 0.12s;
  }
  .tw.open {
    transform: rotate(90deg);
  }
  .ico {
    color: var(--fg-2);
  }
  .ico.archive {
    color: var(--accent);
  }
  .nm {
    font-weight: 600;
    white-space: nowrap;
  }
  .pth {
    flex: 1;
    font-size: 11.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .file .btn {
    visibility: hidden;
  }
  .file:hover .btn {
    visibility: visible;
  }
  .match {
    display: flex;
    gap: 12px;
    width: 100%;
    border: 0;
    background: none;
    text-align: left;
    padding: 3px 14px 3px 46px;
    color: var(--fg-1);
  }
  .match:hover {
    background: var(--hover);
  }
  .ln {
    color: var(--fg-3);
    width: 44px;
    text-align: right;
    flex: none;
  }
  .pv {
    white-space: pre;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  mark {
    background: rgba(255, 192, 105, 0.3);
    color: var(--fg);
    border-radius: 2px;
    outline: 1px solid rgba(255, 192, 105, 0.5);
  }
  .more {
    padding: 3px 14px 6px 46px;
    font-size: 11.5px;
  }
  .none {
    padding: 30px 20px;
    max-width: 620px;
    margin: 0 auto;
    text-align: center;
  }
</style>

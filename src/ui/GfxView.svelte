<script lang="ts">
  import { tick } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { bytes, count, download } from '../lib/format';
  import type { ScriptFile } from '../lib/gfx/decompile';
  import { plainText, uses } from '../lib/gfx/draw';
  import { ITEM_NAMES, sessionOf, titleOf, type Pick } from '../lib/gfx/session.svelte';
  import { tagName, type Character } from '../lib/gfx/swf';
  import { pathOf, type TreeNode } from '../lib/tree';
  import GfxFont from './GfxFont.svelte';
  import GfxStage from './GfxStage.svelte';
  import Icon from './Icon.svelte';
  import TextView from './TextView.svelte';

  let { node }: { node: TreeNode } = $props();
  let session = $derived(sessionOf(node));
  let asking = $state(false);
  let saving = $state(false);
  let panel = $state<HTMLDivElement>();
  let stay = $state<HTMLButtonElement>();

  interface Row {
    key: string;
    label: string;
    icon: string;
    level: number;
    note?: string;
    folder?: boolean;
    pick?: Pick;
  }

  const KINDS: { kind: Character['kind']; label: string; icon: string }[] = [
    { kind: 'picture', label: 'Pictures', icon: 'image' },
    { kind: 'sprite', label: 'Clips', icon: 'store' },
    { kind: 'shape', label: 'Shapes', icon: 'texture' },
    { kind: 'morph', label: 'Morphs', icon: 'texture' },
    { kind: 'text', label: 'Text fields', icon: 'file' },
    { kind: 'font', label: 'Fonts', icon: 'tag' },
  ];
  const ICONS = Object.fromEntries(KINDS.map((k) => [k.kind, k.icon]));

  let rows = $derived.by(() => {
    if (!session.ready) return [];
    const { movie, scripts } = session;
    const find = session.filter.trim().toLowerCase();
    const isOpen = (key: string) => !!find || session.open.has(key);
    const out: Row[] = [];
    if (!find) out.push({ key: 'info', label: 'About this menu', icon: 'info', level: 0, pick: { kind: 'info' } }, { key: 'stage', label: 'Main screen', icon: 'eye', level: 0, pick: { kind: 'stage' } });

    const found = scripts.filter((s) => s.full.toLowerCase().includes(find));
    if (found.length) {
      out.push({ key: 'scripts', label: 'Scripts', icon: 'code', level: 0, note: count(found.length), folder: true });
      if (isOpen('scripts')) {
        let last = '';
        for (const s of [...found].sort((a, b) => a.folder.localeCompare(b.folder) || a.name.localeCompare(b.name))) {
          const key = `package:${s.folder}`;
          if (s.folder !== last || out[out.length - 1].key === 'scripts') out.push({ key, label: s.folder || 'No package', icon: 'folder', level: 1, folder: true, note: count(found.filter((x) => x.folder === s.folder).length) });
          last = s.folder;
          if (isOpen(key)) out.push({ key: `script:${s.full}`, label: s.name, icon: 'code', level: 2, note: s.full === movie.mainClass ? 'main' : undefined, pick: { kind: 'script', script: s } });
        }
      }
    }
    for (const k of KINDS) {
      const list = [...movie.characters.values()].filter((c) => c.kind === k.kind && (!find || titleOf(c).toLowerCase().includes(find) || String(c.id) === find));
      if (!list.length) continue;
      out.push({ key: k.kind, label: k.label, icon: k.icon, level: 0, note: count(list.length), folder: true });
      if (!isOpen(k.kind)) continue;
      list.sort((a, b) => Number(!a.name) - Number(!b.name) || titleOf(a).localeCompare(titleOf(b), undefined, { numeric: true }));
      for (const item of list) out.push({ key: `item:${item.id}`, label: titleOf(item).split('.').pop()!, icon: k.icon, level: 1, note: `#${item.id}`, pick: { kind: 'item', item } });
    }
    return out;
  });

  let current = $derived.by(() => {
    const p = session.picked;
    if (session.folder) return session.folder;
    return p.kind === 'script' ? `script:${p.script.full}` : p.kind === 'item' ? `item:${p.item.id}` : p.kind;
  });

  const ROW = 26;
  let list = $state<HTMLDivElement>();
  let scrollTop = $state(0);
  let height = $state(600);
  let start = $derived(Math.max(0, Math.floor(scrollTop / ROW) - 8));

  let navWidth = $state(Number(localStorage.getItem('menuNavW')) || 290);
  function resize(e: PointerEvent) {
    e.preventDefault();
    const [x, from] = [e.clientX, navWidth];
    const move = (m: PointerEvent) => (navWidth = Math.max(180, Math.min((panel?.clientWidth ?? 1000) - 400, from + m.clientX - x)));
    const up = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      localStorage.setItem('menuNavW', String(navWidth));
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
  }

  function reveal() {
    const i = rows.findIndex((r) => r.key === current);
    if (!list || i < 0) return;
    if (i * ROW < list.scrollTop) list.scrollTop = i * ROW;
    else if ((i + 1) * ROW > list.scrollTop + list.clientHeight) list.scrollTop = (i + 1) * ROW - list.clientHeight;
  }

  function step(by: 1 | -1) {
    const at = rows.findIndex((r) => r.key === current);
    goTo(at < 0 ? rows[0] : rows[at + by]);
  }

  function goTo(r: Row | undefined) {
    if (!r) return;
    if (r.pick) session.pick(r.pick);
    else session.folder = r.key;
    reveal();
  }

  function fold(open: boolean) {
    const at = rows.findIndex((r) => r.key === current);
    const r = rows[at];
    if (r?.folder && session.open.has(r.key) !== open) clickRow(r);
    else if (open) step(1);
    else if (r?.level) goTo(rows.slice(0, at).filter((x) => x.level < r.level).pop());
  }

  function clickRow(r: Row) {
    if (r.pick) return session.pick(r.pick);
    session.folder = r.key;
    const open = new Set(session.open);
    if (!open.delete(r.key)) open.add(r.key);
    session.open = open;
  }

  // opens the folders around a thing that is picked from somewhere else
  async function show(p: Pick) {
    session.pick(p);
    const open = new Set(session.open);
    if (p.kind === 'script') open.add('scripts').add(`package:${p.script.folder}`);
    if (p.kind === 'item') open.add(p.item.kind);
    session.open = open;
    await tick();
    const i = rows.findIndex((r) => r.key === current);
    if (list && i >= 0 && (i * ROW < list.scrollTop || (i + 1) * ROW > list.scrollTop + list.clientHeight)) list.scrollTop = i * ROW - list.clientHeight / 2;
  }
  const showId = (id: number) => {
    const item = session.movie.characters.get(id);
    if (item) void show({ kind: 'item', item });
  };

  const encoder = new TextEncoder();
  let code = $derived.by(() => {
    const p = session.picked;
    return p.kind === 'script' ? encoder.encode(session.asInstructions ? p.script.instructions : p.script.text) : new Uint8Array();
  });

  let hits = $derived.by(() => {
    const q = session.query.toLowerCase();
    if (!session.ready || q.length < 2) return [];
    const out: { script: ScriptFile; line: number; column: number; text: string }[] = [];
    for (const script of session.scripts) {
      const lines = script.text.split('\n');
      for (let i = 0; i < lines.length && out.length < 1000; i++) {
        const at = lines[i].toLowerCase().indexOf(q);
        if (at >= 0) out.push({ script, line: i + 1, column: at + 1, text: lines[i].trim() });
      }
    }
    return out;
  });

  function openHit(h: (typeof hits)[number]) {
    session.asInstructions = false;
    void show({ kind: 'script', script: h.script });
    app.jumpTo = { node, line: h.line, column: h.column, length: session.query.length };
  }

  function close() {
    app.menu = null;
  }

  async function keydown(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      session.pick({ kind: 'search' });
      return;
    }
    if (/^(Arrow(Down|Up|Left|Right)|Enter)$/.test(e.key) && session.ready && !asking && !e.ctrlKey && !e.metaKey && !e.altKey) {
      const t = e.target as HTMLElement;
      const isFilter = !!t.closest('nav');
      if (t.closest('.cm-editor, select, textarea') || (t.closest('input:not([type=range], [type=checkbox])') && !isFilter)) return;
      const sideways = e.key === 'ArrowLeft' || e.key === 'ArrowRight';
      if (sideways && t.closest('input')) return;
      if (e.key === 'Enter' && (t !== panel || !session.folder)) return;
      e.preventDefault();
      if (!t.closest('input')) panel?.focus();
      if (e.key === 'Enter') fold(!session.open.has(session.folder));
      else if (sideways) fold(e.key === 'ArrowRight');
      else step(e.key === 'ArrowDown' ? 1 : -1);
      return;
    }
    // the search bar of the code closes first
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    e.preventDefault();
    asking = !asking;
    await tick();
    if (asking) stay?.focus();
    else panel?.focus();
  }

  function keepFocus(e: KeyboardEvent) {
    if (e.key !== 'Tab' || !panel) return;
    const all = [...(asking ? panel.querySelector('.ask')! : panel).querySelectorAll<HTMLElement>('button, input, select, a[href], [tabindex="0"]')].filter((x) => !x.hasAttribute('disabled') && x.offsetParent);
    const [first, last] = [all[0], all[all.length - 1]];
    const at = document.activeElement;
    if (e.shiftKey && (at === first || at === panel)) {
      e.preventDefault();
      last?.focus();
    } else if (!e.shiftKey && at === last) {
      e.preventDefault();
      first?.focus();
    }
  }

  $effect(() => {
    panel?.focus();
  });

  async function saveAll() {
    saving = true;
    await session.saveAll();
    saving = false;
  }

  const focus = (el: HTMLElement) => el.focus();
  const fontOf = (name: string) => (name[0] === '#' ? Number(name.slice(1)) : null);
</script>

<svelte:window onkeydown={keydown} />

{#snippet links(title: string, ids: number[])}
  {#if ids.length}
    <span class="muted">{title}</span>
    {#each ids.slice(0, 12) as id (id)}
      {@const c = session.movie.characters.get(id)}
      {#if c}<button class="chip" onclick={() => showId(id)}><Icon name={ICONS[c.kind]} size={11} />{titleOf(c).split('.').pop()}</button>{/if}
    {/each}
    {#if ids.length > 12}<span class="muted">and {count(ids.length - 12)} more</span>{/if}
  {/if}
{/snippet}

<div class="scrim">
  <div class="panel" role="dialog" aria-modal="true" aria-label={node.name} tabindex="-1" bind:this={panel} onkeydown={keepFocus}>
    <header>
      <Icon name="store" size={18} />
      <div class="title"><b>{node.name}</b><span class="muted">{pathOf(node)}</span></div>
      {#if session.ready}
        <button class="btn small" onclick={() => session.pick({ kind: 'search' })} title="Search in all scripts (Ctrl+Shift+F)"><Icon name="search" size={13} />Search scripts</button>
        <button class="btn small" onclick={() => session.saveScripts()} disabled={!session.scripts.length}><Icon name="download" size={13} />Scripts</button>
        <button class="btn small" onclick={saveAll} disabled={saving} title="Scripts, pictures, shapes and one picture of each clip, in one zip"><Icon name={saving ? 'spinner' : 'download'} size={13} />Everything</button>
        <button class="btn small" onclick={() => session.saveSwf()} title="The menu as a file that Flash tools can open"><Icon name="download" size={13} />SWF</button>
      {/if}
      <button class="btn ghost small icon" onclick={close} title="Close" aria-label="Close"><Icon name="x" size={15} /></button>
    </header>

    {#if session.error}
      <div class="blank"><Icon name="alert" size={24} /><p><b>This menu could not be opened.</b></p><p>{session.error}</p></div>
    {:else if !session.ready}
      <div class="blank"><Icon name="spinner" size={24} /><p>{session.step}</p></div>
    {:else}
      <div class="body" style="grid-template-columns:{navWidth}px 5px minmax(0,1fr)">
        <nav>
          <input class="input" placeholder="Filter by name or number" bind:value={session.filter} />
          <div class="rows" bind:this={list} bind:clientHeight={height} onscroll={() => (scrollTop = list!.scrollTop)}>
            <div style="height:{rows.length * ROW}px; position:relative">
              {#each rows.slice(start, start + Math.ceil(height / ROW) + 16) as r, i (r.key)}
                <button class={['row', { on: r.key === current }]} style="top:{(start + i) * ROW}px; padding-left:{10 + r.level * 14}px" onclick={() => clickRow(r)} title={r.label}>
                  <span class={['chev', { open: r.folder && (!!session.filter || session.open.has(r.key)) }]}>{#if r.folder}<Icon name="chevron" size={11} />{/if}</span>
                  <Icon name={r.icon} size={14} /><span class="name">{r.label}</span>{#if r.note}<span class="note">{r.note}</span>{/if}
                </button>
              {/each}
            </div>
            {#if !rows.length}<p class="muted none">Nothing has this name.</p>{/if}
          </div>
        </nav>
        <div class="split" role="separator" aria-orientation="vertical" onpointerdown={resize}></div>

        <section>
          {#if session.picked.kind === 'search'}
            <div class="bar"><input class="input wide" placeholder="Search in the code of all scripts" bind:value={session.query} use:focus /><span class="muted">{session.query.length > 1 ? `${count(hits.length)}${hits.length >= 1000 ? ' or more' : ''} found` : ''}</span></div>
            <div class="hits">
              {#each hits as h, i (i)}
                <button class="hit" onclick={() => openHit(h)}><span class="where">{h.script.full}:{h.line}</span><code>{h.text}</code></button>
              {/each}
            </div>
          {:else if session.picked.kind === 'script'}
            {@const s = session.picked.script}
            {@const item = session.itemOf(s)}
            {@const base = session.scripts.find((x) => x.full === s.base)}
            <div class="bar">
              <b>{s.full}</b>
              {#if s.listed}<span class="badge amber" title="These functions could not be turned into code, so they show as instructions">{s.listed} not decompiled</span>{/if}
              {#if base}<span class="muted">builds on</span><button class="chip" onclick={() => show({ kind: 'script', script: base })}><Icon name="code" size={11} />{base.name}</button>{/if}
              {#if item}<span class="muted">belongs to</span><button class="chip" onclick={() => showId(item.id)}><Icon name={ICONS[item.kind]} size={11} />{ITEM_NAMES[item.kind]} {item.id}</button>{/if}
              <span class="grow"></span>
              <div class="modes">
                <button class={{ on: !session.asInstructions }} onclick={() => (session.asInstructions = false)}>Code</button>
                <button class={{ on: session.asInstructions }} onclick={() => (session.asInstructions = true)}>Instructions</button>
              </div>
              <button class="btn small" onclick={() => download(`${s.name}.as`, s.text, 'text/plain')}><Icon name="download" size={13} />Save</button>
            </div>
            <TextView data={code} {node} part={`${s.full}${session.asInstructions ? ' instructions' : ''}`} lang={session.asInstructions ? 'plain' : 'actionscript'} />
          {:else if session.picked.kind === 'stage'}
            <div class="bar"><b>Main screen</b><span class="muted">What the menu holds before its scripts run. Most menus are built by their scripts, so this is often empty.</span></div>
            <GfxStage {session} id={null} />
          {:else if session.picked.kind === 'item'}
            {@const c = session.picked.item}
            {@const script = session.scriptOf(c)}
            <div class="bar wrap">
              <b>{titleOf(c)}</b><span class="badge">{ITEM_NAMES[c.kind]} {c.id}</span>
              {#if script}<button class="chip" onclick={() => show({ kind: 'script', script })}><Icon name="code" size={11} />Script</button>{/if}
              {@render links('Uses', [...uses(c)])}
              {@render links('Used in', session.usedBy.get(c.id) ?? [])}
            </div>
            {#if c.kind === 'font'}
              <GfxFont font={c} />
            {:else}
              {#if c.kind === 'text'}
                <div class="facts"><span>Text</span><pre>{plainText(c) || 'Empty. A script fills it.'}</pre>
                  <span>Font</span><div>{(fontOf(c.font) !== null ? session.movie.characters.get(fontOf(c.font)!)?.name : c.font) || 'None'}, size {c.height}</div></div>
              {:else if c.kind === 'picture' && !session.hasPicture(c.id)}
                <div class="facts"><span>File</span><div>{c.file}</div><span>Note</span><div>{session.problems.find((p) => p.startsWith(`Picture ${c.id}:`)) ?? 'Loading the texture'}</div></div>
              {/if}
              <GfxStage {session} id={c.id} />
            {/if}
          {:else}
            {@const m = session.movie}
            <div class="about">
              <h3>About this menu</h3>
              <div class="facts">
                <span>Screen</span><div>{Math.round(m.stage.w)} × {Math.round(m.stage.h)}, {Math.round(m.rate * 100) / 100} frames a second</div>
                <span>File size</span><div>{bytes(node.size)}</div>
                <span>Main script</span><div>{m.mainClass || 'None'}</div>
                <span>Scripts</span><div>{count(session.scripts.length)}</div>
                {#each KINDS as k (k.kind)}<span>{k.label}</span><div>{count([...m.characters.values()].filter((c) => c.kind === k.kind).length)}</div>{/each}
              </div>
              {#if session.problems.length}
                <h3>Problems</h3>
                <ul>{#each session.problems as p, i (i)}<li>{p}</li>{/each}</ul>
              {/if}
              {#if m.others.length}
                <h3>Other data</h3>
                <p class="muted">Parts of the file that this page does not show. You can save them as they are.</p>
                {#each m.others as o, i (i)}
                  <div class="other"><span>{tagName(o.kind)}{o.id !== undefined ? ` ${o.id}` : ''}</span><span class="muted">{bytes(o.data.length)}</span><button class="btn ghost small" onclick={() => download(`${session.stem}_tag${o.kind}_${o.index}.bin`, o.data as BlobPart)}>Save</button></div>
                {/each}
              {/if}
            </div>
          {/if}
        </section>
      </div>
    {/if}

    {#if asking}
      <div class="ask">
        <div role="alertdialog" aria-label="Close this menu?">
          <b>Close this menu?</b>
          <p>Press Escape again to stay here.</p>
          <div class="buttons">
            <button class="btn" onclick={close}>Close the menu</button>
            <button class="btn primary" bind:this={stay} onclick={() => ((asking = false), panel?.focus())}>Stay here</button>
          </div>
        </div>
      </div>
    {/if}
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 45;
    padding: 20px;
    background: rgba(6, 4, 10, 0.7);
    display: grid;
  }
  .panel {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    background: var(--bg);
    border: 1px solid var(--line-2);
    border-radius: 12px;
    outline: none;
    box-shadow: 0 30px 80px rgba(0, 0, 0, 0.6);
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 14px;
    background: var(--bg-1);
    border-bottom: 1px solid var(--line);
  }
  header > :global(svg) {
    color: var(--accent);
  }
  .title {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    font-size: 13px;
  }
  .title .muted {
    font-size: 11.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .body {
    flex: 1;
    display: grid;
    min-height: 0;
  }
  nav {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    background: var(--bg-1);
  }
  .split {
    cursor: col-resize;
    background: linear-gradient(var(--line), var(--line)) center / 1px 100% no-repeat;
  }
  .split:hover {
    background-image: linear-gradient(var(--accent-line), var(--accent-line));
  }
  nav .input {
    margin: 8px;
  }
  .rows {
    flex: 1;
    overflow: auto;
  }
  .row {
    position: absolute;
    left: 0;
    right: 0;
    height: 26px;
    display: flex;
    align-items: center;
    gap: 7px;
    padding-right: 10px;
    border: 0;
    background: none;
    color: var(--fg-1);
    text-align: left;
  }
  .row:hover {
    background: var(--hover);
  }
  .row.on {
    background: var(--sel);
    color: var(--fg);
  }
  .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note {
    font-size: 11px;
    color: var(--fg-3);
  }
  .chev {
    width: 11px;
    flex: none;
    display: flex;
    color: var(--fg-3);
  }
  .chev.open {
    transform: rotate(90deg);
  }
  .none {
    padding: 0 14px;
  }
  section {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 12px;
    border-bottom: 1px solid var(--line);
    font-size: 12px;
  }
  .bar.wrap {
    flex-wrap: wrap;
  }
  .grow {
    flex: 1;
  }
  .wide {
    flex: 1;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 2px 8px;
    border-radius: 10px;
    border: 1px solid var(--line-2);
    background: var(--bg-2);
    color: var(--fg-1);
    font-size: 11.5px;
  }
  .chip:hover {
    border-color: var(--accent-line);
    color: var(--fg);
  }
  .modes {
    display: flex;
    padding: 2px;
    border: 1px solid var(--line);
    border-radius: 6px;
    background: var(--bg-2);
  }
  .modes button {
    border: 0;
    background: none;
    color: var(--fg-2);
    padding: 2px 9px;
    border-radius: 4px;
  }
  .modes button.on {
    background: var(--bg-4);
    color: var(--fg);
  }
  .hits {
    flex: 1;
    overflow: auto;
    padding: 6px;
  }
  .hit {
    display: block;
    width: 100%;
    padding: 5px 8px;
    border: 0;
    border-radius: 6px;
    background: none;
    text-align: left;
  }
  .hit:hover {
    background: var(--hover);
  }
  .where {
    display: block;
    font-size: 11px;
    color: var(--fg-2);
  }
  .hit code {
    font-family: var(--mono);
    font-size: 12px;
    word-break: break-word;
  }
  .about {
    overflow: auto;
    padding: 6px 20px 20px;
  }
  .about h3 {
    font-size: 14px;
    margin: 16px 0 8px;
  }
  .facts {
    display: grid;
    grid-template-columns: 110px minmax(0, 1fr);
    gap: 5px 12px;
    padding: 8px 12px;
    font-size: 12.5px;
  }
  .about .facts {
    padding: 0;
  }
  .facts > span {
    color: var(--fg-2);
  }
  .facts pre {
    margin: 0;
    white-space: pre-wrap;
    font: inherit;
  }
  .other {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .blank {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
  }
  .blank p {
    margin: 0;
  }
  .ask {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    background: rgba(6, 4, 10, 0.6);
  }
  .ask > div {
    padding: 20px 24px;
    border-radius: 12px;
    border: 1px solid var(--line-2);
    background: var(--bg-2);
  }
  .ask p {
    color: var(--fg-1);
    margin: 6px 0 16px;
  }
  .buttons {
    display: flex;
    gap: 8px;
    justify-content: flex-end;
  }
</style>

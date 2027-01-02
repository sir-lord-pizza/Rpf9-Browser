<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { version } from '../package.json';
  import icons from '../shared/icons.json';
  import { app } from './lib/app.svelte';
  import { RELEASES } from './lib/desktop';
  import { closeDialog } from './lib/dialogs';
  import { count } from './lib/format';
  import { trail } from './lib/trail';
  import DesktopHint from './ui/DesktopHint.svelte';
  import Dialogs from './ui/Dialogs.svelte';
  import GfxView from './ui/GfxView.svelte';
  import FileList from './ui/FileList.svelte';
  import Icon from './ui/Icon.svelte';
  import Preview from './ui/Preview.svelte';
  import SearchPanel from './ui/SearchPanel.svelte';
  import Tree from './ui/Tree.svelte';

  let fileInput = $state<HTMLInputElement>();
  let folderInput = $state<HTMLInputElement>();
  let dragging = $state(false);
  let failed = $state('');
  let treeW = $state(Number(localStorage.getItem('treeW')) || 270);
  let previewW = $state(Number(localStorage.getItem('previewW')) || 520);

  onMount(() => {
    app.init().catch((e) => (failed = (e as Error).message));
    window.addEventListener('vite:preloadError', updated);
    const stop = trail.start();
    return () => {
      stop();
      window.removeEventListener('vite:preloadError', updated);
    };
  });

  $effect(() => {
    const place = { dir: app.dir, file: app.file, menu: app.menu, mode: app.mode };
    untrack(() => trail.note(place));
  });

  function picked(e: Event) {
    const input = e.target as HTMLInputElement;
    void app.openFiles([...(input.files ?? [])]);
    input.value = '';
  }

  async function filesFromDrop(dt: DataTransfer): Promise<File[]> {
    const out: File[] = [];
    const entries = [...dt.items].map((i) => i.webkitGetAsEntry?.()).filter((x): x is FileSystemEntry => !!x);
    if (!entries.length) return [...dt.files];
    const readAll = (d: FileSystemDirectoryEntry) =>
      new Promise<FileSystemEntry[]>((resolve) => {
        const r = d.createReader();
        const all: FileSystemEntry[] = [];
        const next = () => r.readEntries((batch) => (batch.length ? (all.push(...batch), next()) : resolve(all)), () => resolve(all));
        next();
      });
    const visit = async (en: FileSystemEntry, path: string) => {
      if (en.isFile) {
        const f = await new Promise<File>((res, rej) => (en as FileSystemFileEntry).file(res, rej));
        if (path) Object.defineProperty(f, 'webkitRelativePath', { value: `${path}/${f.name}` });
        out.push(f);
      } else if (en.isDirectory) {
        for (const c of await readAll(en as FileSystemDirectoryEntry)) await visit(c, path ? `${path}/${en.name}` : en.name);
      }
    };
    for (const en of entries) await visit(en, '');
    return out;
  }

  async function drop(e: DragEvent) {
    e.preventDefault();
    dragging = false;
    if (!app.ready) return app.toast('info', 'The page is still loading. Drop the files again in a moment.');
    try {
      if (e.dataTransfer) await app.openFiles(await filesFromDrop(e.dataTransfer));
    } catch (why) {
      app.toast('error', `These files could not be opened: ${(why as Error).message}`);
    }
  }

  function drag(side: 'tree' | 'preview') {
    return (e: PointerEvent) => {
      e.preventDefault();
      const x0 = e.clientX;
      const w0 = side === 'tree' ? treeW : previewW;
      const move = (m: PointerEvent) => {
        const d = m.clientX - x0;
        if (side === 'tree') treeW = Math.max(180, Math.min(600, w0 + d));
        else previewW = Math.max(300, Math.min(window.innerWidth - 500, w0 - d));
      };
      const up = () => {
        window.removeEventListener('pointermove', move);
        window.removeEventListener('pointerup', up);
        localStorage.setItem('treeW', String(treeW));
        localStorage.setItem('previewW', String(previewW));
      };
      window.addEventListener('pointermove', move);
      window.addEventListener('pointerup', up);
    };
  }

  function updated() {
    app.toast('error', 'The website was updated while this page was open, so a part of it is gone. Reload the page to use this.');
  }

  function keydown(e: KeyboardEvent) {
    if (app.menu) return;
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      app.mode = 'search';
    }
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === 'g' && app.roots.length) {
      e.preventDefault();
      // another window can still wait for an answer
      if (app.dialog) return;
      app.dialog = 'goto';
      return;
    }
    if (e.key !== 'Escape') return;
    if (app.dialog) closeDialog();
    else if (app.file && !(e.target as HTMLElement).closest?.('.cm-editor, input, textarea')) app.select(null);
  }
</script>

<svelte:window onkeydown={keydown} />

<div
  class="shell"
  role="application"
  ondragover={(e) => (e.preventDefault(), (dragging = true))}
  ondragleave={(e) => e.relatedTarget === null && (dragging = false)}
  ondrop={drop}
>
  <header inert={!!app.menu}>
    <div class="brand">
      <span class="logo">R9</span>
      <span class="title">RPF9 Browser</span>
    </div>
    <div class="actions">
      <button class="btn primary" onclick={() => fileInput?.click()} disabled={!app.ready}><Icon name="filePlus" size={15} />Open files</button>
      <button class="btn" onclick={() => folderInput?.click()} disabled={!app.ready}><Icon name="folderPlus" size={15} />Open folder</button>
      <button class="btn" onclick={() => (app.dialog = 'goto')} disabled={!app.roots.length} title="Go to a path (Ctrl+G)"><Icon name="open" size={15} />Go to</button>
      <button class="btn" onclick={() => (app.dialog = 'models')} disabled={!app.roots.length} title="Save lists of vehicles, peds, weapons and objects"><Icon name="download" size={15} />Model lists</button>
      <div class="modes">
        <button class={{ on: app.mode === 'browse' }} onclick={() => (app.mode = 'browse')}>Browse</button>
        <button class={{ on: app.mode === 'search' }} onclick={() => (app.mode = 'search')} title="Ctrl+Shift+F"><Icon name="search" size={13} />Search</button>
      </div>
    </div>
    <div class="status">
      <button class={['pill', { good: !!app.keys }]} onclick={() => (app.dialog = 'keys')}>
        <Icon name="key" size={13} />{app.keys ? 'Keys loaded' : 'No keys'}
      </button>
      <button class={['pill', { good: app.names.status === 'ready', bad: app.names.status === 'error' }]} onclick={() => (app.dialog = 'names')}>
        {#if app.names.status === 'loading'}<Icon name="spinner" size={13} />{:else}<Icon name="tag" size={13} />{/if}
        {app.names.status === 'ready' ? `${count(app.names.count)} names` : app.names.status === 'loading' ? `Loading names ${app.names.progress}` : app.names.status === 'off' ? 'Names off' : app.names.status === 'error' ? 'Names failed' : 'Names'}
      </button>
      <button class="btn ghost small icon" onclick={() => (app.dialog = 'about')} aria-label="About" title="About"><Icon name="help" size={16} /></button>
      <a class="btn ghost small icon" href="https://github.com/sir-lord-pizza/Rpf9-Browser" target="_blank" rel="noreferrer" aria-label="Source code on GitHub" title="Source code on GitHub">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d={icons.github} /></svg>
      </a>
    </div>
    <input type="file" hidden multiple bind:this={fileInput} onchange={picked} />
    <input type="file" hidden multiple bind:this={folderInput} onchange={picked} {...{ webkitdirectory: true }} />
  </header>

  {#if failed}
    <div class="fatal">
      <Icon name="alert" size={22} />
      <div><b>The page could not start.</b><p>{failed}</p><p class="muted">This browser may not support WebAssembly in workers. Try a recent Chrome, Edge or Firefox.</p></div>
    </div>
  {:else if !app.roots.length}
    <main class="welcome">
      <div class="hero">
        <span class="badge accent">Runs fully in your browser</span>
        <h1>Open GTA VI archives without installing anything.</h1>
        <p>Browse RPF9 archives and nested archives, read text files with syntax colors, view textures, search names and contents, and extract what you need. Your files never leave your computer.</p>
        <div class="steps">
          <button class={['step', { done: !!app.keys }]} onclick={() => (app.dialog = 'keys')}>
            <span class="num">{#if app.keys}<Icon name="check" size={14} />{:else}1{/if}</span>
            <div><b>Load the keys</b><span class="muted">{app.keys ? 'Done. They are saved in this browser.' : 'Pick game_scarlett_master.exe once.'}</span></div>
          </button>
          <button class="step" onclick={() => fileInput?.click()} disabled={!app.ready}>
            <span class="num">2</span>
            <div><b>Open archives</b><span class="muted">Pick .rpf or .ttpf files, or drop them here.</span></div>
          </button>
          <button class="step" onclick={() => folderInput?.click()} disabled={!app.ready}>
            <span class="num"><Icon name="folder" size={14} /></span>
            <div><b>Or open the game folder</b><span class="muted">Every archive shows in one tree. The keys load by themselves.</span></div>
          </button>
        </div>
      </div>
    </main>
  {:else}
    <main class="panes" inert={!!app.menu} style="grid-template-columns:{treeW}px 5px minmax(0,1fr){app.file ? ` 5px ${previewW}px` : ''}">
      <aside class="pane tree"><Tree /></aside>
      <div class="split" role="separator" aria-orientation="vertical" onpointerdown={drag('tree')}></div>
      <section class="pane mid">
        {#if app.mode === 'search'}<SearchPanel />{:else}<FileList />{/if}
      </section>
      {#if app.file}
        <div class="split" role="separator" aria-orientation="vertical" onpointerdown={drag('preview')}></div>
        <section class="pane"><Preview /></section>
      {/if}
    </main>
  {/if}

  <footer inert={!!app.menu}><a href="{RELEASES}/latest" target="_blank" rel="noopener">Get the desktop app</a>Version {version}</footer>

  {#if dragging}
    <div class="drop"><div><Icon name="upload" size={32} /><b>Drop archives or folders to open them</b><span class="muted">Nothing is uploaded</span></div></div>
  {/if}

  <div class="toasts">
    {#each app.toasts as t (t.id)}
      <div class="toast {t.kind}">{t.text}</div>
    {/each}
    {#if !app.menu}<DesktopHint />{/if}
  </div>
  {#if app.menu}{#key app.menu}<GfxView node={app.menu} />{/key}{/if}
  <Dialogs />
</div>

<style>
  .shell {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  header {
    height: 52px;
    flex: none;
    display: flex;
    align-items: center;
    gap: 18px;
    padding: 0 14px;
    border-bottom: 1px solid var(--line);
    background: var(--bg-1);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .logo {
    width: 28px;
    height: 28px;
    border-radius: 7px;
    display: grid;
    place-items: center;
    background: linear-gradient(135deg, var(--accent), #b25cff);
    color: #160a12;
    font-weight: 800;
    font-size: 12px;
    letter-spacing: -0.02em;
  }
  .title {
    font-weight: 700;
    letter-spacing: -0.01em;
    font-size: 14px;
  }
  .actions {
    display: flex;
    gap: 8px;
    align-items: center;
    flex: 1;
  }
  .modes {
    display: flex;
    margin-left: 8px;
    background: var(--bg-2);
    border: 1px solid var(--line);
    border-radius: 7px;
    padding: 2px;
  }
  .modes button {
    display: flex;
    align-items: center;
    gap: 6px;
    border: 0;
    background: none;
    color: var(--fg-2);
    padding: 4px 12px;
    border-radius: 5px;
    font-weight: 500;
  }
  .modes button.on {
    background: var(--bg-4);
    color: var(--fg);
  }
  .status {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .pill {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 11px;
    border-radius: 20px;
    border: 1px solid var(--line-2);
    background: var(--bg-2);
    color: var(--fg-2);
    font-size: 12px;
    font-weight: 500;
  }
  .pill:hover {
    color: var(--fg);
  }
  .pill.good {
    color: var(--green);
    border-color: rgba(107, 227, 161, 0.3);
  }
  .pill.bad {
    color: var(--red);
    border-color: rgba(255, 107, 107, 0.3);
  }
  .panes {
    flex: 1;
    min-height: 0;
    display: grid;
  }
  .pane {
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }
  .pane.tree {
    background: var(--bg-1);
  }
  .split {
    cursor: col-resize;
    background: var(--line);
    width: 1px;
    margin: 0 2px;
    position: relative;
  }
  .split::after {
    content: '';
    position: absolute;
    inset: 0 -3px;
  }
  .split:hover {
    background: var(--accent-line);
  }
  .welcome {
    flex: 1;
    display: grid;
    place-items: center;
    padding: 30px;
    background: radial-gradient(1200px 500px at 70% -10%, rgba(255, 95, 162, 0.1), transparent 60%), radial-gradient(800px 400px at 0% 110%, rgba(78, 230, 207, 0.06), transparent 60%);
    overflow: auto;
  }
  .hero {
    max-width: 720px;
  }
  h1 {
    font-size: 34px;
    line-height: 1.15;
    letter-spacing: -0.025em;
    margin: 14px 0 12px;
    max-width: 620px;
  }
  .hero > p {
    font-size: 15px;
    color: var(--fg-1);
    max-width: 600px;
    margin: 0 0 26px;
  }
  .steps {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 10px;
  }
  .step {
    display: flex;
    gap: 12px;
    align-items: flex-start;
    text-align: left;
    padding: 14px;
    border-radius: 10px;
    border: 1px solid var(--line-2);
    background: var(--bg-2);
    transition: border-color 0.12s, transform 0.12s;
  }
  .step:hover:not(:disabled) {
    border-color: var(--accent-line);
    transform: translateY(-1px);
  }
  .step div {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .step span.muted {
    font-size: 12px;
  }
  .num {
    flex: none;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--accent-bg);
    color: var(--accent-2);
    font-weight: 700;
    font-size: 12px;
  }
  .step.done .num {
    background: var(--green-bg);
    color: var(--green);
  }
  footer {
    flex: none;
    margin-top: auto;
    padding: 3px 14px;
    border-top: 1px solid var(--line);
    background: var(--bg-1);
    color: var(--fg-2);
    font-size: 11px;
    text-align: right;
  }
  footer a {
    margin-right: 16px;
    color: inherit;
  }
  footer a:hover {
    color: var(--fg);
  }
  .fatal {
    margin: 40px auto;
    display: flex;
    gap: 14px;
    max-width: 560px;
    padding: 18px;
    border-radius: 10px;
    background: var(--red-bg);
    border: 1px solid rgba(255, 107, 107, 0.3);
  }
  .fatal p {
    margin: 6px 0 0;
  }
  .drop {
    position: fixed;
    inset: 0;
    z-index: 40;
    background: rgba(10, 6, 16, 0.75);
    display: grid;
    place-items: center;
    pointer-events: none;
  }
  .drop div {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    padding: 40px 60px;
    border: 2px dashed var(--accent-line);
    border-radius: 16px;
    color: var(--fg);
  }
  .drop :global(svg) {
    color: var(--accent);
  }
  .toasts {
    position: fixed;
    right: 16px;
    bottom: 38px;
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 8px;
    z-index: 60;
    max-width: 420px;
  }
  .toast {
    padding: 10px 14px;
    border-radius: 8px;
    background: var(--bg-3);
    border: 1px solid var(--line-2);
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.4);
    font-size: 12.5px;
  }
  .toast.error {
    border-color: rgba(255, 107, 107, 0.4);
  }
  .toast.success {
    border-color: rgba(107, 227, 161, 0.4);
  }
  @media (max-width: 900px) {
    .steps {
      grid-template-columns: 1fr;
    }
  }
</style>

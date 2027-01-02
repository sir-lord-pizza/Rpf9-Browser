<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { closeDialog } from '../lib/dialogs';
  import { AUTO_WORKERS, canPickFolder, extract, MAX_WORKERS, memoryGb, WORKER_GB, type ExtractWhat } from '../lib/extract.svelte';
  import { savedWork } from '../lib/csshared';
  import { bytes, count } from '../lib/format';
  import { sources, type NameSource } from '../lib/namesources';
  import { stopScripts } from '../lib/csharp.svelte';
  import Icon from './Icon.svelte';
  import ModelLists from './ModelLists.svelte';

  let exeInput = $state<HTMLInputElement>();
  let keyInput = $state<HTMLInputElement>();
  let namesInput = $state<HTMLInputElement>();
  let list = $state<(NameSource & { on: boolean })[]>([]);
  let newUrl = $state('');
  let changed = $state(false);
  let savedSize = $state(0);

  $effect(() => {
    if (app.dialog === 'names') {
      list = sources.all().map((x) => ({ ...x, on: sources.enabled(x.id) }));
      changed = false;
      void savedWork.size().then((n) => (savedSize = n));
    }
  });

  async function clearSaved() {
    await savedWork.clear();
    savedSize = await savedWork.size();
  }

  function toggle(x: NameSource & { on: boolean }) {
    x.on = !x.on;
    sources.setEnabled(x.id, x.on);
    if (x.kind) stopScripts();
    else changed = true;
  }

  function addUrl(e: Event) {
    e.preventDefault();
    const wrong = sources.addUrl(newUrl.trim());
    if (wrong) return app.toast('error', wrong);
    newUrl = '';
    list = sources.all().map((x) => ({ ...x, on: sources.enabled(x.id) }));
    changed = true;
  }

  function removeSource(id: string) {
    sources.remove(id);
    list = list.filter((x) => x.id !== id);
    changed = true;
  }
  let unpack = $state(true);
  let what = $state<ExtractWhat>('all');
  let better = $state(localStorage.getItem('extractBetter') === '1');
  let notes = $state(localStorage.getItem('extractNotes') === '1');
  let workers = $state(Math.min(Number(localStorage.getItem('extractWorkers')) || 0, MAX_WORKERS));
  const used = $derived(workers || AUTO_WORKERS);
  const mostGb = $derived(Math.ceil(used * WORKER_GB.most));
  // measured on a fast computer: 80 minutes for one worker, and a bit more than a minute for the shared scripts
  const minutes = $derived(Math.ceil(78 / used + 1.5));

  let forAll = $state(false);
  let gotoPath = $state('');
  let gotoError = $state('');
  let gotoBusy = $state(false);
  let gotoInput = $state<HTMLInputElement>();

  $effect(() => {
    if (app.dialog === 'goto') {
      gotoError = '';
      queueMicrotask(() => gotoInput?.select());
    }
  });

  async function goTo(e: Event) {
    e.preventDefault();
    gotoBusy = true;
    gotoError = (await app.goTo(gotoPath)) ?? '';
    gotoBusy = false;
    if (!gotoError) app.dialog = null;
  }

  $effect(() => {
    if (app.dialog === 'duplicate') forAll = false;
  });

  // without this, picking the same file again does nothing
  function filesOf(e: Event): File[] {
    const input = e.target as HTMLInputElement;
    const files = [...(input.files ?? [])];
    input.value = '';
    return files;
  }

  async function pickExe(e: Event) {
    const [f] = filesOf(e);
    if (f) {
      await app.loadExe(f);
      if (app.keys) app.dialog = null;
    }
  }

  async function pickKey(e: Event) {
    const [f] = filesOf(e);
    if (f) {
      await app.importKey(f);
      if (app.keys) app.dialog = null;
    }
  }

  // the keys in a dialog are not for what is behind it
  function keydown(e: KeyboardEvent) {
    e.stopPropagation();
    if (e.key === 'Escape') closeDialog();
  }

  async function saveNames() {
    app.dialog = null;
    await app.reloadNames();
  }

  async function addNames(e: Event) {
    const files = filesOf(e);
    if (!files.length) return;
    const all = await sources.files();
    for (const f of files) all.push({ name: f.name, text: new Uint8Array(await f.arrayBuffer()) });
    await sources.setFiles(all);
    app.names.custom = all.map((c) => c.name);
    changed = true;
  }

  async function removeNames(name: string) {
    const all = (await sources.files()).filter((c) => c.name !== name);
    await sources.setFiles(all);
    app.names.custom = all.map((c) => c.name);
    changed = true;
  }

  function startExtract(target: 'folder' | 'zip') {
    const t = app.extractTarget;
    localStorage.setItem('extractBetter', better ? '1' : '0');
    localStorage.setItem('extractNotes', notes ? '1' : '0');
    localStorage.setItem('extractWorkers', String(workers));
    if (t) void extract.run(t, target, unpack, what, { better, notes, workers });
  }
</script>

{#if app.dialog}
  <div class="scrim" role="presentation" onclick={closeDialog} >
    <div class="dlg" role="dialog" aria-modal="true" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={keydown}>
      <button class="x btn ghost small icon" onclick={closeDialog} aria-label="Close"><Icon name="x" size={14} /></button>

      {#if app.dialog === 'keys'}
        <h2><Icon name="key" size={18} />Encryption keys</h2>
        <p>Most RPF9 archives have an encrypted table of contents (the list of files inside). To read it, this page needs the keys from your own copy of the game.</p>
        <p class="muted">The keys never leave your computer. The page reads only the part of the file that holds them, and saves a small key file in this browser so you do this once.</p>
        {#if app.keys}
          <div class="ok"><Icon name="check" size={15} />Keys are loaded ({app.keys.platform}).</div>
        {/if}
        <div class="choices">
          <button class="choice" onclick={() => exeInput?.click()}>
            <Icon name="upload" size={20} />
            <b>Load from the game executable</b>
            <span class="muted">Pick <code>game_scarlett_master.exe</code> from the game folder.</span>
          </button>
          <button class="choice" onclick={() => keyInput?.click()}>
            <Icon name="key" size={20} />
            <b>Load a key file</b>
            <span class="muted">A <code>.vrpfkey</code> file that you exported here before.</span>
          </button>
        </div>
        <input type="file" hidden bind:this={exeInput} accept=".exe" onchange={pickExe} />
        <input type="file" hidden bind:this={keyInput} accept=".vrpfkey" onchange={pickKey} />
        {#if app.keys}
          <div class="row">
            <button class="btn" onclick={() => app.exportKey()}><Icon name="download" size={14} />Export key file</button>
            <span class="grow"></span>
            <button class="btn ghost" onclick={() => app.clearKeys()}><Icon name="trash" size={14} />Forget keys</button>
          </div>
          <p class="muted small">The key file is made from your game files. Do not share it publicly.</p>
        {/if}
        <p class="muted small">Archives that are not encrypted open without keys.</p>
      {:else if app.dialog === 'names'}
        <h2><Icon name="tag" size={18} />Names</h2>
        <p>Archives and game data do not store names. They store a hash of each name: a number calculated from the name. The page turns these numbers back into names with lists that other people made. The more lists, the more files and fields get a readable name.</p>
        <p class="muted small">Each list is downloaded from its project on GitHub, in your browser, and kept for an hour. After that the browser only downloads it again when it changed.</p>
        <div class="status-line muted small">
          {#if app.names.status === 'loading'}<Icon name="spinner" size={12} />Loading {app.names.progress}{:else if app.names.status === 'ready'}{count(app.names.count)} file names and {count(app.names.hashes)} hash names loaded{:else if app.names.status === 'off'}No lists are used{:else if app.names.status === 'error'}Error: {app.names.error}{:else}Not loaded yet. Lists load when you open an archive.{/if}
        </div>
        <div class="sources">
          {#each list as x (x.id)}
            <label class="source" class:off={!x.on} class:unconfirmed={x.unconfirmed}>
              <input type="checkbox" checked={x.on} onchange={() => toggle(x)} />
              <div class="src-main">
                <div class="src-top">
                  <b>{x.label}</b>
                  {#if x.unconfirmed}<span class="badge amber"><Icon name="alert" size={10} />&nbsp;Not confirmed</span>{/if}
                  {#if x.size}<span class="badge">{x.size}</span>{/if}
                  {#if x.urls.length > 1}<span class="badge">{x.urls.length} files</span>{/if}
                </div>
                <span class="muted small">{x.description}</span>
              </div>
              <a class="btn ghost small" href={x.homepage} target="_blank" rel="noreferrer" onclick={(e) => e.stopPropagation()}>Source</a>
              {#if x.custom}<button class="btn ghost small icon" onclick={(e) => (e.preventDefault(), removeSource(x.id))} aria-label="Remove" title="Remove"><Icon name="trash" size={13} /></button>{/if}
            </label>
          {/each}
          {#each app.names.custom as c, i (c + i)}
            <div class="source">
              <Icon name="file" size={14} />
              <div class="src-main"><b>{c}</b><span class="muted small">Your own file, kept in this browser</span></div>
              <button class="btn ghost small icon" onclick={() => removeNames(c)} aria-label="Remove" title="Remove"><Icon name="trash" size={13} /></button>
            </div>
          {/each}
        </div>
        <form class="add" onsubmit={addUrl}>
          <input class="input" placeholder="Add a list by address (https://...)" bind:value={newUrl} spellcheck="false" />
          <button class="btn" type="submit" disabled={!newUrl.trim()}><Icon name="plus" size={14} />Add</button>
          <button class="btn" type="button" onclick={() => namesInput?.click()}><Icon name="upload" size={14} />Add a file</button>
        </form>
        <p class="muted small">A list can be file paths (one a line), names (one a line), a table of hash and name, or JSON of hash to names. The page finds out which one it is. Gzip files are fine too.</p>
        {#if savedSize}
          <p class="muted small">The browser keeps the work on the scripts that many other scripts use ({bytes(savedSize)}), so that C# code opens fast and with better names. <button class="btn ghost small" onclick={clearSaved}><Icon name="trash" size={13} />Remove it</button></p>
        {/if}
        <input type="file" hidden multiple bind:this={namesInput} accept=".txt,.tsv,.gz,.lst,.list,.json" onchange={addNames} />
        <div class="row">
          <span class="grow"></span>
          <button class="btn primary" onclick={saveNames} disabled={!changed && app.names.status === 'ready'}>Apply and reload names</button>
        </div>
      {:else if app.dialog === 'extract'}
        <h2><Icon name="download" size={18} />Extract</h2>
        {#if app.extractTarget}<p>Extract files from <b>{app.extractTarget.label}</b>.</p>{/if}
        <div class="what">
          <label class="check"><input type="radio" bind:group={what} value="all" disabled={extract.running} />Every file</label>
          <label class="check"><input type="radio" bind:group={what} value="sounds" disabled={extract.running} />Only sound files, as they are (<code>.awc</code>)</label>
          <label class="check"><input type="radio" bind:group={what} value="converted" disabled={extract.running} />Only sound files, converted so normal players can play them</label>
          <label class="check"><input type="radio" bind:group={what} value="scripts" disabled={extract.running} />Only scripts, as C# (<code>.cs</code>)</label>
        </div>
        {#if what === 'all'}
          <label class="check"><input type="checkbox" bind:checked={unpack} disabled={extract.running} />Unpack nested archives into folders</label>
          <p class="muted small">When this is off, nested archives are saved as <code>.rpf</code> files.</p>
        {:else if what === 'scripts'}
          <label class="check"><input type="checkbox" bind:checked={better} disabled={extract.running} />Better version of the C# code (slow)</label>
          <p class="muted small">{better ? 'The page first works on the scripts that many others use. That takes a minute or two and about 2 GB of memory, one time for each archive. After that, each script takes a few seconds.' : 'You get the quick version, the one that you see first when you open a script. All scripts of the story together take about 5 minutes.'}</p>
          {#if better}
            <label class="workers">Scripts to write at the same time
              <select class="input" bind:value={workers} disabled={extract.running}>
                <option value={0}>Automatic ({AUTO_WORKERS})</option>
                {#each { length: MAX_WORKERS }, i}<option value={i + 1}>{i + 1}</option>{/each}
              </select>
            </label>
            <p class="muted small">Each one is a worker, a part of the page that does its work next to the others. More workers are faster, but each one needs {WORKER_GB.start} to {WORKER_GB.most} GB of memory and keeps one processor thread busy. With {used === 1 ? '1 worker' : `${used} workers`} that is up to {mostGb} GB. All scripts of the story together then take about {minutes} minutes on a fast computer, and longer on others.{memoryGb === undefined ? ' This browser does not tell how much memory your computer has, so Automatic stays careful.' : ''}</p>
            {#if workers > AUTO_WORKERS}
              <div class="heavy"><Icon name="alert" size={14} /><span>This is more than Automatic picks for this computer. If the memory runs out, this tab crashes and the extraction stops. Your whole computer can also become slow. Close other programs first, or choose a lower number.</span></div>
            {/if}
          {/if}
          <label class="check"><input type="checkbox" bind:checked={notes} disabled={extract.running} />Explain words and natives in a comment at the top of each file</label>
          <p class="muted small">What you see when you hold the mouse on the code: what words mean, and other names for natives.</p>
          <p class="muted small">Every folder and nested archive inside is searched for scripts. Each script becomes one <code>.cs</code> file. All scripts of the story together are more than 500 MB of text, so save those to a folder if your browser can.</p>
        {:else}
          <p class="muted small">Every folder and nested archive inside is searched for sound files.{what === 'converted' ? ' A sound file can hold many sounds, so each one becomes a folder with one file for each sound. Most sounds become .opus files. Xbox XMA2 sounds and a few others become .wav files.' : ''}</p>
        {/if}
        {#if extract.running}
          <div class="prog">
            <div class="bar"><div style="width:{extract.total ? (extract.done / extract.total) * 100 : 0}%"></div></div>
            <div class="muted small cur">{count(extract.done)} of {count(extract.total)} {extract.current}{extract.step ? `: ${extract.step}` : ''}</div>
            {#if extract.left}<div class="muted small">{extract.left}</div>{/if}
          </div>
          <div class="row"><span class="grow"></span><button class="btn" onclick={() => extract.cancel()}>Stop</button></div>
        {:else}
          <div class="choices">
            <button class="choice" onclick={() => startExtract('folder')} disabled={!canPickFolder}>
              <Icon name="folder" size={20} />
              <b>Save to a folder</b>
              <span class="muted">{canPickFolder ? 'Best for large extractions. Writes the files straight to your disk.' : 'Only in Chrome and Edge.'}</span>
            </button>
            <button class="choice" onclick={() => startExtract('zip')}>
              <Icon name="archive" size={20} />
              <b>Download a zip</b>
              <span class="muted">Works in every browser. The whole zip is kept in memory first.</span>
            </button>
          </div>
          {#if extract.failed.length}
            <details><summary>{extract.failed.length} files failed</summary><pre>{extract.failed.slice(0, 50).join('\n')}</pre></details>
          {/if}
        {/if}
      {:else if app.dialog === 'duplicate' && app.duplicate}
        <h2><Icon name="copy" size={18} />Already open</h2>
        <p><b>{app.duplicate.name}</b> is already open. What do you want to do?</p>
        <div class="choices three">
          <button class="choice" onclick={() => app.answerDuplicate('replace', forAll)}>
            <Icon name="open" size={20} />
            <b>Replace</b>
            <span class="muted">Close the open one and open this one in its place.</span>
          </button>
          <button class="choice" onclick={() => app.answerDuplicate('skip', forAll)}>
            <Icon name="x" size={20} />
            <b>Skip</b>
            <span class="muted">Keep the open one and do not open this one.</span>
          </button>
          <button class="choice" onclick={() => app.answerDuplicate('copy', forAll)}>
            <Icon name="plus" size={20} />
            <b>Open as copy</b>
            <span class="muted">Open it next to the other one, with (2) after its name.</span>
          </button>
        </div>
        {#if app.duplicate.left > 0}
          <label class="check"><input type="checkbox" bind:checked={forAll} />Do this for the other {app.duplicate.left} {app.duplicate.left === 1 ? 'file' : 'files'} that are already open</label>
        {/if}
      {:else if app.dialog === 'goto'}
        <h2><Icon name="search" size={18} />Go to</h2>
        <p>Paste the path of a file, folder or archive. It must start with something that is open, like the name of an archive or the game folder.</p>
        <form class="add" onsubmit={goTo}>
          <input class="input" bind:this={gotoInput} bind:value={gotoPath} placeholder="levels.rpf/levels/americas/vehicles/vehicles_cars_pickup.rpf/kamacho.zft" spellcheck="false" />
          <button class="btn primary" type="submit" disabled={gotoBusy || !gotoPath.trim()}>
            {#if gotoBusy}<Icon name="spinner" size={14} />{/if}Go
          </button>
        </form>
        {#if gotoError}<div class="goto-error"><Icon name="alert" size={14} />{gotoError}</div>{/if}
        <p class="muted small">The Copy path button in the preview copies a path in this form. Upper and lower case do not matter.</p>
      {:else if app.dialog === 'models'}
        <h2><Icon name="download" size={18} />Model lists</h2>
        <ModelLists />
      {:else if app.dialog === 'about'}
        <h2><Icon name="help" size={18} />About this page</h2>
        <p>RPF9 Browser opens the RPF9 archives and texture stores of GTA VI in your browser. Everything happens on your computer. Your files are never uploaded. The only download is the public name list.</p>
        <h3>How to use it</h3>
        <ol>
          <li>Load the keys once (button at the top). Pick <code>game_scarlett_master.exe</code>.</li>
          <li>Open one or more <code>.rpf</code> or <code>.ttpf</code> files, or a whole game folder. You can also drop them on the page.</li>
          <li>Browse the folders. Click a file to see it. Use Search to look through names or contents.</li>
        </ol>
        <h3>Use it from an AI assistant</h3>
        <p class="muted small">Assistants such as Claude can look through your game files and scripts with this tool too. <a href="https://github.com/sir-lord-pizza/Rpf9-Browser#use-it-from-an-ai-assistant" target="_blank" rel="noreferrer">See how to set that up</a>.</p>
        <h3>Credits</h3>
        <p class="muted small">Archive reading, decryption and texture decoding come from <a href="https://github.com/0x000NULL/vicerpf" target="_blank" rel="noreferrer">vicerpf</a> (MIT) and <a href="https://github.com/Ahmet-Dedeler/bcpack-rs" target="_blank" rel="noreferrer">bcpack-rs</a> (MIT or Apache 2.0), compiled to WebAssembly. The C# decompiler comes from <a href="https://github.com/ragetools/openrage" target="_blank" rel="noreferrer">OpenRage</a> (<a href="licenses/openrage.txt" target="_blank">MIT license</a>). Not affiliated with Rockstar Games.</p>
      {/if}
    </div>
  </div>
{/if}

<style>
  .what {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-bottom: 10px;
  }
  .scrim {
    position: fixed;
    inset: 0;
    background: rgba(5, 3, 10, 0.65);
    backdrop-filter: blur(3px);
    display: grid;
    place-items: center;
    z-index: 50;
    padding: 20px;
  }
  .dlg {
    position: relative;
    width: min(620px, 100%);
    max-height: calc(100vh - 40px);
    overflow: auto;
    background: var(--bg-2);
    border: 1px solid var(--line-2);
    border-radius: 12px;
    padding: 22px 24px;
    box-shadow: 0 30px 80px rgba(0, 0, 0, 0.6);
  }
  .x {
    position: absolute;
    top: 12px;
    right: 12px;
  }
  h2 {
    display: flex;
    gap: 10px;
    align-items: center;
    margin: 0 0 12px;
    font-size: 17px;
  }
  h2 :global(svg) {
    color: var(--accent);
  }
  h3 {
    font-size: 13px;
    margin: 18px 0 6px;
  }
  p {
    margin: 0 0 10px;
    color: var(--fg-1);
  }
  .small {
    font-size: 12px;
  }
  code {
    font-family: var(--mono);
    font-size: 12px;
    background: var(--bg-3);
    padding: 1px 5px;
    border-radius: 4px;
  }
  .choices {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
    margin: 14px 0;
  }
  .choice {
    display: flex;
    flex-direction: column;
    gap: 6px;
    align-items: flex-start;
    text-align: left;
    padding: 14px;
    border-radius: var(--radius);
    border: 1px solid var(--line-2);
    background: var(--bg-1);
    transition: border-color 0.12s, background 0.12s;
  }
  .choices.three {
    grid-template-columns: 1fr 1fr 1fr;
  }
  .choice:hover:not(:disabled) {
    border-color: var(--accent-line);
    background: var(--accent-bg);
  }
  .choice:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .choice :global(svg) {
    color: var(--accent);
  }
  .choice span {
    font-size: 12px;
  }
  .ok {
    display: flex;
    gap: 8px;
    align-items: center;
    color: var(--green);
    background: var(--green-bg);
    padding: 8px 12px;
    border-radius: 6px;
    margin: 6px 0;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 12px 0 8px;
  }
  .grow {
    flex: 1;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin: 12px 0 6px;
  }
  .field span:first-child {
    font-size: 12px;
    color: var(--fg-2);
  }
  .goto-error {
    display: flex;
    gap: 8px;
    align-items: center;
    margin-top: 10px;
    padding: 8px 12px;
    border-radius: 6px;
    color: var(--red);
    background: var(--red-bg);
  }
  .workers {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 6px;
  }
  .heavy {
    display: flex;
    gap: 8px;
    margin-bottom: 10px;
    padding: 8px 12px;
    border-radius: 6px;
    font-size: 12px;
    color: var(--amber);
    background: var(--amber-bg);
  }
  .heavy :global(svg) {
    flex: none;
    margin-top: 2px;
  }
  .status-line {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 8px;
  }
  .sources {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 8px 0 12px;
  }
  .source {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 9px 11px;
    border: 1px solid var(--line-2);
    border-radius: var(--radius);
    background: var(--bg-1);
    cursor: pointer;
  }
  .source.off {
    opacity: 0.55;
  }
  .source.unconfirmed {
    border-color: rgba(255, 192, 105, 0.45);
    background: var(--amber-bg);
  }
  .source.unconfirmed b {
    color: var(--amber);
  }
  .source input {
    accent-color: var(--accent);
  }
  .src-main {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .src-top {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .add {
    display: flex;
    gap: 8px;
  }
  .add .input {
    flex: 1;
  }
  .prog {
    margin: 14px 0;
  }
  .bar {
    height: 6px;
    border-radius: 6px;
    background: var(--bg-4);
    overflow: hidden;
  }
  .bar div {
    height: 100%;
    background: var(--accent);
    transition: width 0.2s;
  }
  .cur {
    margin-top: 6px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  ol {
    padding-left: 20px;
    color: var(--fg-1);
  }
  li {
    margin-bottom: 4px;
  }
  a {
    color: var(--accent-2);
  }
  pre {
    font-size: 11px;
    max-height: 200px;
    overflow: auto;
    background: var(--bg-1);
    padding: 8px;
    border-radius: 6px;
  }
</style>

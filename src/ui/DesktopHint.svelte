<script lang="ts">
  import { appFile, RELEASES } from '../lib/desktop';
  import Icon from './Icon.svelte';

  const KEY = 'desktopHint';
  let open = $state(!!appFile && localStorage.getItem(KEY) !== '0');

  function close() {
    open = false;
    localStorage.setItem(KEY, '0');
  }
</script>

{#if open && appFile}
  <div class="hint" role="note">
    <div class="top">
      <b>Install the desktop app!</b>
      <button class="btn ghost small icon" onclick={close} title="Close, and do not show this again" aria-label="Close"><Icon name="x" size={14} /></button>
    </div>
    <p class="muted">Searching, extracting and decompiling large script files are much faster when using the desktop app compared to the browser version. Functionality is identical. Available for Windows, Linux and MacOS.</p>
    {#if appFile.note}<p class="muted">{appFile.note}</p>{/if}
    <div class="acts">
      <a class="btn primary small" href="{RELEASES}/latest/download/{appFile.file}" onclick={close}><Icon name="download" size={13} />Download for {appFile.system}</a>
      <a class="btn small" href="https://github.com/sir-lord-pizza/Rpf9-Browser#{appFile.note ? 'the-first-start-on-a-mac' : 'the-desktop-app'}" target="_blank" rel="noopener">More about it</a>
    </div>
  </div>
{/if}

<style>
  .hint {
    width: 340px;
    max-width: calc(100vw - 32px);
    padding: 12px 14px 14px;
    border: 1px solid var(--accent-line);
    border-radius: 10px;
    background: var(--bg-2);
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.5);
    font-size: 12.5px;
  }
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  p {
    margin: 4px 0 12px;
    line-height: 1.5;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  a {
    text-decoration: none;
  }
</style>

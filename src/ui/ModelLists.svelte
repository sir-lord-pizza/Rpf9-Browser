<script lang="ts">
  import { count } from '../lib/format';
  import { modelExport } from '../lib/modelexport.svelte';
  import type { ModelGroup } from '../lib/modellists';
  import Icon from './Icon.svelte';

  const GROUPS: { id: ModelGroup; label: string; about: string }[] = [
    { id: 'vehicles', label: 'Vehicles', about: 'Cars, boats, aircraft, bikes and trailers' },
    { id: 'peds', label: 'Peds', about: 'People and animals' },
    { id: 'weapons', label: 'Weapons', about: 'Also the versions of each weapon' },
    { id: 'attachments', label: 'Weapon attachments', about: 'Barrels, magazines, sights, grips and other parts' },
    { id: 'objects', label: 'Objects', about: 'Props. The game has no display names for these' },
  ];

  let picked = $state<ModelGroup[]>(['vehicles', 'peds', 'weapons', 'attachments']);
  let withFiles = $state(false);
  const groups = $derived(GROUPS.map((g) => g.id).filter((id) => picked.includes(id)));
  const missing = $derived(modelExport.missing(groups, withFiles));
</script>

<p>Save a list of all models of a kind, with the hash, the model name and the name that players see. You get one <code>.json</code> file for each kind.</p>
<div class="groups">
  {#each GROUPS as g (g.id)}
    <label class="check"><input type="checkbox" value={g.id} bind:group={picked} disabled={modelExport.running} /><span>{g.label} <span class="muted small">{g.about}</span></span></label>
  {/each}
</div>
<label class="check"><input type="checkbox" bind:checked={withFiles} disabled={modelExport.running} />Also list the model files of each one</label>
<p class="muted small">With model files, the lists are much bigger and peds take one or two minutes.</p>
{#if modelExport.running}
  <div class="bar"><div style="width:{modelExport.total ? (modelExport.done / modelExport.total) * 100 : 0}%"></div></div>
  <div class="muted small">{modelExport.what}{modelExport.total > 1 ? `: ${count(modelExport.done)} of ${count(modelExport.total)}` : ''}</div>
  <div class="row"><button class="btn" onclick={() => modelExport.cancel()}>Stop</button></div>
{:else}
  {#if groups.length && missing.length}
    <div class="note"><Icon name="alert" size={14} /><span>Open {missing.length === 1 ? 'this file' : 'these files'} first: <b>{missing.join(', ')}</b>. Or open the whole game folder.</span></div>
  {:else if modelExport.error}
    <div class="note" role="alert"><Icon name="alert" size={14} />{modelExport.error}</div>
  {/if}
  <div class="row"><button class="btn primary" onclick={() => modelExport.run(groups, withFiles)} disabled={!groups.length || !!missing.length}><Icon name="download" size={14} />Save</button></div>
{/if}

<style>
  p {
    margin: 0 0 10px;
    color: var(--fg-1);
  }
  p.muted {
    color: var(--fg-2);
  }
  .groups {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-bottom: 12px;
  }
  .small {
    font-size: 12px;
  }
  .bar {
    height: 6px;
    margin: 14px 0 6px;
    border-radius: 6px;
    background: var(--bg-4);
    overflow: hidden;
  }
  .bar div {
    height: 100%;
    background: var(--accent);
    transition: width 0.2s;
  }
  .row {
    display: flex;
    justify-content: flex-end;
    margin: 12px 0 8px;
  }
  .note {
    display: flex;
    gap: 8px;
    align-items: center;
    margin-top: 10px;
    padding: 8px 12px;
    border-radius: 6px;
    color: var(--red);
    background: var(--red-bg);
  }
</style>

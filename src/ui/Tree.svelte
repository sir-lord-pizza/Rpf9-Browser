<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { isContainer, type TreeNode } from '../lib/tree';
  import Icon from './Icon.svelte';
  import { iconFor } from './icons';

  const ROW = 26;
  let scroller: HTMLDivElement;
  let scrollTop = $state(0);
  let height = $state(400);

  interface Flat {
    node: TreeNode;
    depth: number;
    open: boolean;
    loading: boolean;
    error: string;
    expandable: boolean;
  }

  let flat = $derived.by(() => {
    void app.version;
    const out: Flat[] = [];
    const add = (n: TreeNode, depth: number) => {
      out.push({ node: n, depth, open: app.expanded.has(n.id), loading: !!n.loading, error: n.error ?? '', expandable: isContainer(n) && (!n.children || n.children.some(isContainer)) });
      if (!app.expanded.has(n.id) || !n.children) return;
      for (const c of n.children) if (isContainer(c)) add(c, depth + 1);
    };
    for (const r of app.roots) add(r, 0);
    return out;
  });

  let start = $derived(Math.max(0, Math.floor(scrollTop / ROW) - 8));
  let visible = $derived(flat.slice(start, start + Math.ceil(height / ROW) + 16));

  $effect(() => {
    const d = app.dir;
    if (!d || !scroller) return;
    const i = flat.findIndex((f) => f.node === d);
    if (i < 0) return;
    const top = i * ROW;
    if (top < scroller.scrollTop || top + ROW > scroller.scrollTop + scroller.clientHeight) scroller.scrollTop = top - scroller.clientHeight / 2;
  });

  function click(n: TreeNode) {
    if (isContainer(n)) void app.navigate(n);
    else app.select(n);
  }
</script>

<div class="tree" bind:this={scroller} bind:clientHeight={height} onscroll={() => (scrollTop = scroller.scrollTop)} role="tree">
  <div style="height:{flat.length * ROW}px; position:relative">
    {#each visible as { node: n, depth, open, loading, error, expandable }, k (n.id)}
      <div
        class="row"
        class:active={app.dir === n || app.file === n}
        style="top:{(start + k) * ROW}px; padding-left:{8 + depth * 14}px"
        role="treeitem"
        aria-selected={app.dir === n}
        aria-expanded={expandable ? open : undefined}
        tabindex="-1"
        onclick={() => click(n)}
        ondblclick={() => expandable && app.toggle(n)}
        onkeydown={(e) => e.key === 'Enter' && click(n)}
        title={error || n.name}
      >
        {#if expandable}
          <button class="twist" class:open onclick={(e) => (e.stopPropagation(), app.toggle(n))} aria-label="Expand">
            <Icon name="chevron" size={12} />
          </button>
        {:else}
          <span class="twist"></span>
        {/if}
        <span class="ico {n.kind}"><Icon name={iconFor(n)} size={15} /></span>
        <span class="name" class:virtual={n.virtual}>{n.name}</span>
        {#if loading}
          <span class="state"><Icon name="spinner" size={12} /></span>
        {:else if error}
          <span class="state err"><Icon name="alert" size={12} /></span>
        {/if}
        {#if !n.parent}
          <button class="close" onclick={(e) => (e.stopPropagation(), app.closeRoot(n))} aria-label="Close" title="Close">
            <Icon name="x" size={12} />
          </button>
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  .tree {
    height: 100%;
    overflow: auto;
    padding: 6px 0;
  }
  .row {
    position: absolute;
    left: 0;
    right: 0;
    height: 26px;
    display: flex;
    align-items: center;
    gap: 6px;
    padding-right: 8px;
    cursor: pointer;
    color: var(--fg-1);
    white-space: nowrap;
    border-radius: 0;
  }
  .row:hover {
    background: var(--hover);
  }
  .row.active {
    background: var(--sel);
    color: var(--fg);
  }
  .row.active::before {
    content: '';
    position: absolute;
    left: 0;
    top: 4px;
    bottom: 4px;
    width: 2px;
    border-radius: 2px;
    background: var(--accent);
  }
  .twist {
    width: 16px;
    height: 16px;
    display: grid;
    place-items: center;
    flex: none;
    border: 0;
    padding: 0;
    background: none;
    color: var(--fg-3);
    border-radius: 3px;
    transition: transform 0.12s;
  }
  button.twist:hover {
    color: var(--fg);
    background: var(--bg-4);
  }
  .twist.open {
    transform: rotate(90deg);
  }
  .ico {
    color: var(--fg-2);
  }
  .ico.archive {
    color: var(--accent);
  }
  .ico.store {
    color: var(--teal);
  }
  .ico.dir {
    color: #b9a7e8;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    flex: 1;
  }
  .name.virtual {
    color: var(--fg-2);
    font-style: italic;
  }
  .state {
    color: var(--fg-2);
  }
  .state.err {
    color: var(--red);
  }
  .close {
    display: none;
    border: 0;
    background: none;
    color: var(--fg-2);
    padding: 3px;
    border-radius: 4px;
  }
  .row:hover .close {
    display: block;
  }
  .close:hover {
    background: var(--bg-4);
    color: var(--fg);
  }
</style>

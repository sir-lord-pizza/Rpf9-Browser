<script lang="ts">
  import { onMount } from 'svelte';

  let { x, y, items, onclose }: { x: number; y: number; items: { label: string; run: () => unknown }[]; onclose: () => void } = $props();

  let box: HTMLDivElement;
  let width = $state(0);
  let height = $state(0);
  let left = $derived(Math.max(4, Math.min(x, window.innerWidth - width - 4)));
  let top = $derived(Math.max(4, Math.min(y, window.innerHeight - height - 4)));

  onMount(() => {
    const before = document.activeElement as HTMLElement | null;
    box.focus();
    const away = (e: Event) => !box.contains(e.target as Node) && onclose();
    window.addEventListener('pointerdown', away, true);
    window.addEventListener('wheel', away, true);
    window.addEventListener('blur', onclose);
    window.addEventListener('resize', onclose);
    return () => {
      window.removeEventListener('pointerdown', away, true);
      window.removeEventListener('wheel', away, true);
      window.removeEventListener('blur', onclose);
      window.removeEventListener('resize', onclose);
      if (box.contains(document.activeElement)) before?.focus();
    };
  });

  function keydown(e: KeyboardEvent) {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (e.key !== 'Escape' && e.key !== 'Tab' && !step) return;
    e.preventDefault();
    e.stopPropagation();
    if (!step) return onclose();
    const list = [...box.querySelectorAll('button')];
    const at = list.indexOf(document.activeElement as HTMLButtonElement);
    list[at < 0 ? (step > 0 ? 0 : list.length - 1) : (at + step + list.length) % list.length].focus();
  }
</script>

<div class="menu" role="menu" tabindex="-1" bind:this={box} bind:offsetWidth={width} bind:offsetHeight={height} style="left:{left}px; top:{top}px" onkeydown={keydown} oncontextmenu={(e) => e.preventDefault()}>
  {#each items as item (item.label)}
    <button role="menuitem" onclick={() => (onclose(), item.run())}>{item.label}</button>
  {/each}
</div>

<style>
  .menu {
    position: fixed;
    z-index: 50;
    min-width: 170px;
    padding: 4px;
    border: 1px solid var(--line-2);
    border-radius: 8px;
    background: var(--bg-2);
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.5);
    outline: none;
  }
  button {
    display: block;
    width: 100%;
    padding: 5px 10px;
    border: 0;
    border-radius: 5px;
    background: none;
    color: var(--fg);
    font-size: 12.5px;
    text-align: left;
  }
  button:hover,
  button:focus-visible {
    background: var(--hover);
    outline: none;
  }
</style>

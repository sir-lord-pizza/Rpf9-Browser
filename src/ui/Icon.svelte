<script lang="ts">
  import icons from '../../shared/icons.json';

  const paths: Record<string, string> = icons;
  let { name, size = 16, class: cls = '' }: { name: string; size?: number; class?: string } = $props();
</script>

<svg
  class={[`icon ${cls}`, { spin: name === 'spinner' }]}
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  stroke="currentColor"
  stroke-width="1.7"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"><path d={paths[name] ?? paths.file} /></svg>

<style>
  .icon {
    flex: none;
    display: block;
  }
  .spin {
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>

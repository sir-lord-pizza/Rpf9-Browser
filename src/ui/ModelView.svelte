<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { app, type ModelTexture } from '../lib/app.svelte';
  import { bytes, count, download } from '../lib/format';
  import type { TreeNode } from '../lib/tree';
  import Icon from './Icon.svelte';

  let { node, bounds }: { node: TreeNode; bounds?: Uint8Array } = $props();

  let host: HTMLDivElement;
  let loading = $state(true);
  let error = $state('');
  let wireframe = $state(localStorage.getItem('modelWireframe') === '1');
  let grid = $state(localStorage.getItem('modelGrid') !== '0');
  let axes = $state(localStorage.getItem('modelAxes') === '1');
  let textures = $state(localStorage.getItem('modelTextures') !== '0');
  let wanted = $state.raw<ModelTexture[]>([]);
  let storeCount = $state(0);
  let showMissing = $state(false);
  let storeInput = $state<HTMLInputElement>();
  let glb: ArrayBuffer | null = null;
  let note = $state('');
  let info = $state({ meshes: 0, lines: 0, triangles: 0, materials: 0, textured: 0, size: 0, dims: '' });
  let legend = $state.raw<{ id: string; color: string; triangles: number }[]>([]);
  let cleanup: (() => void) | null = null;
  let gone = false;
  let api = $state.raw<{ setWireframe(on: boolean): void; setGrid(on: boolean): void; setAxes(on: boolean): void; setTextures(on: boolean): void; fit(): void } | null>(null);

  onMount(() => {
    void start();
  });

  onDestroy(() => {
    gone = true;
    cleanup?.();
  });

  async function start() {
    try {
      const [THREE, { GLTFLoader }, { OrbitControls }] = await Promise.all([
        import('three'),
        import('three/examples/jsm/loaders/GLTFLoader.js'),
        import('three/examples/jsm/controls/OrbitControls.js'),
      ]);
      const result = bounds ? { glb: bounds.slice().buffer, textures: [], stores: 0 } : await app.model(node);
      glb = result.glb;
      wanted = result.textures;
      storeCount = result.stores;
      const gltf = await new GLTFLoader().parseAsync(glb.slice(0), '');
      // closed while it was loading, so nothing would clean it up
      if (gone) return;
      note = gltf.asset.extras?.note ?? '';
      const scene = new THREE.Scene();
      scene.background = new THREE.Color(0x13111a);
      const model = gltf.scene;
      scene.add(model);

      let meshes = 0;
      let triangles = 0;
      let lines = 0;
      const lineMats = new Set<InstanceType<typeof THREE.Material>>();
      const mats = new Set<InstanceType<typeof THREE.Material>>();
      const kinds = new Map<string, { id: string; color: string; triangles: number }>();
      model.traverse((o) => {
        const line = o as InstanceType<typeof THREE.LineSegments>;
        if (line.isLineSegments) {
          lines += (line.geometry.index ?? line.geometry.attributes.position).count / 2;
          for (const m of Array.isArray(line.material) ? line.material : [line.material]) lineMats.add(m);
          return;
        }
        const mesh = o as InstanceType<typeof THREE.Mesh>;
        if (!mesh.isMesh) return;
        meshes++;
        const g = mesh.geometry;
        const own = (g.index ? g.index.count : g.attributes.position.count) / 3;
        triangles += own;
        for (const m of Array.isArray(mesh.material) ? mesh.material : [mesh.material]) {
          m.side = THREE.DoubleSide;
          mats.add(m);
          // only collision shapes have materials with such a name
          const id = /^material_([0-9a-f]{4})$/.exec(m.name)?.[1].toUpperCase();
          if (!id) continue;
          const kind = kinds.get(id) ?? { id, color: `#${(m as InstanceType<typeof THREE.MeshStandardMaterial>).color.getHexString()}`, triangles: 0 };
          kind.triangles += own;
          kinds.set(id, kind);
        }
      });
      legend = [...kinds.values()].sort((a, b) => b.triangles - a.triangles);
      const textured = [...mats].filter((m) => (m as InstanceType<typeof THREE.MeshStandardMaterial>).map).length;

      const box = new THREE.Box3().setFromObject(model);
      const size = box.getSize(new THREE.Vector3());
      const center = box.getCenter(new THREE.Vector3());
      const radius = Math.max(size.length() / 2, 0.01);
      info = { meshes, lines, triangles: Math.round(triangles), materials: mats.size, textured, size: glb.byteLength, dims: `${size.x.toFixed(2)} × ${size.z.toFixed(2)} × ${size.y.toFixed(2)} m` };

      const renderer = new THREE.WebGLRenderer({ antialias: true });
      renderer.setPixelRatio(window.devicePixelRatio);
      renderer.outputColorSpace = THREE.SRGBColorSpace;
      host.appendChild(renderer.domElement);

      const camera = new THREE.PerspectiveCamera(45, 1, radius / 100, radius * 100);
      const controls = new OrbitControls(camera, renderer.domElement);
      controls.enableDamping = true;
      // a pinch on a touchpad also comes as a wheel with Ctrl, only the controls know if the key is really down
      const keys = controls as unknown as { _controlActive: boolean };
      renderer.domElement.addEventListener('wheel', (e) => (controls.zoomSpeed = e.ctrlKey && keys._controlActive ? 0.2 : 1), { capture: true, passive: true });

      scene.add(new THREE.HemisphereLight(0xffffff, 0x2a2536, 1.6));
      const sun = new THREE.DirectionalLight(0xffffff, 2.2);
      sun.position.set(1, 2, 1.5).multiplyScalar(radius * 4);
      scene.add(sun);
      const fill = new THREE.DirectionalLight(0xb9c8ff, 0.8);
      fill.position.set(-1.5, 1, -1).multiplyScalar(radius * 4);
      scene.add(fill);

      const helper = new THREE.GridHelper(radius * 4, 20, 0x3a3349, 0x2a2536);
      helper.position.set(center.x, box.min.y, center.z);
      scene.add(helper);

      // the axes of the game, where Z is up
      const ends: number[] = [];
      const shades: number[] = [];
      for (const [color, x, y, z] of [[0xff4d5e, 1, 0, 0], [0x5ee06a, 0, 0, -1], [0x4d8dff, 0, 1, 0]]) {
        for (const [side, light] of [[1, 1], [-1, 0.2]]) {
          const reach = radius * 2 * side;
          ends.push(center.x, center.y, center.z, center.x + x * reach, center.y + y * reach, center.z + z * reach);
          const shade = new THREE.Color(color).multiplyScalar(light).toArray();
          shades.push(...shade, ...shade);
        }
      }
      const axisLines = new THREE.BufferGeometry();
      axisLines.setAttribute('position', new THREE.Float32BufferAttribute(ends, 3));
      axisLines.setAttribute('color', new THREE.Float32BufferAttribute(shades, 3));
      const axisLook = new THREE.LineBasicMaterial({ vertexColors: true });
      lineMats.add(axisLook);
      const axisHelper = new THREE.LineSegments(axisLines, axisLook);
      scene.add(axisHelper);

      const fit = () => {
        controls.target.copy(center);
        camera.position.copy(center).add(new THREE.Vector3(1, 0.7, 1.2).normalize().multiplyScalar(radius * 2.6));
        camera.near = radius / 100;
        camera.far = radius * 100;
        camera.updateProjectionMatrix();
        controls.update();
      };
      fit();

      const resize = () => {
        const w = host.clientWidth;
        const h = host.clientHeight;
        if (!w || !h) return;
        renderer.setSize(w, h, false);
        renderer.domElement.style.width = `${w}px`;
        renderer.domElement.style.height = `${h}px`;
        camera.aspect = w / h;
        camera.updateProjectionMatrix();
      };
      const observer = new ResizeObserver(resize);
      observer.observe(host);
      resize();

      let frame = 0;
      const loop = () => {
        frame = requestAnimationFrame(loop);
        controls.update();
        renderer.render(scene, camera);
      };
      loop();

      const maps = new Map<InstanceType<typeof THREE.Material>, unknown>();
      for (const m of mats) maps.set(m, (m as InstanceType<typeof THREE.MeshStandardMaterial>).map);
      api = {
        setTextures(on) {
          for (const m of mats) {
            const sm = m as InstanceType<typeof THREE.MeshStandardMaterial>;
            sm.map = on ? (maps.get(m) as typeof sm.map) : null;
            sm.needsUpdate = true;
          }
        },
        setWireframe(on) {
          for (const m of mats) (m as InstanceType<typeof THREE.MeshStandardMaterial>).wireframe = on;
        },
        setGrid(on) {
          helper.visible = on;
        },
        setAxes(on) {
          axisHelper.visible = on;
        },
        fit,
      };
      cleanup = () => {
        cancelAnimationFrame(frame);
        observer.disconnect();
        controls.dispose();
        renderer.dispose();
        // else the browser keeps it for a while, and it only allows a few at once
        renderer.forceContextLoss();
        scene.traverse((o) => {
          const mesh = o as InstanceType<typeof THREE.Mesh>;
          if (mesh.isMesh || (o as InstanceType<typeof THREE.LineSegments>).isLineSegments) mesh.geometry.dispose();
        });
        for (const m of lineMats) m.dispose();
        for (const m of mats) {
          (m as InstanceType<typeof THREE.MeshStandardMaterial>).map?.dispose();
          m.dispose();
        }
        renderer.domElement.remove();
      };
    } catch (e) {
      error = (e as Error).message;
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    const on = wireframe;
    localStorage.setItem('modelWireframe', on ? '1' : '0');
    api?.setWireframe(on);
  });
  $effect(() => {
    const on = grid;
    localStorage.setItem('modelGrid', on ? '1' : '0');
    api?.setGrid(on);
  });
  $effect(() => {
    const on = axes;
    localStorage.setItem('modelAxes', on ? '1' : '0');
    api?.setAxes(on);
  });
  $effect(() => {
    const on = textures;
    localStorage.setItem('modelTextures', on ? '1' : '0');
    api?.setTextures(on);
  });

  let found = $derived(wanted.filter((t) => t.found).length);
  let missing = $derived(wanted.filter((t) => !t.found && !t.placeholder));
  let placeholders = $derived(wanted.filter((t) => t.placeholder).length);

  async function reload() {
    cleanup?.();
    cleanup = null;
    api = null;
    loading = true;
    error = '';
    await start();
  }

  async function addStores(e: Event) {
    const input = e.target as HTMLInputElement;
    const files = [...(input.files ?? [])];
    input.value = '';
    if (!files.length) return;
    await app.openFiles(files, true);
    await reload();
  }

  function save() {
    if (glb) download(`${node.name.replace(/\.[^.]+$/, '')}.glb`, glb, 'model/gltf-binary');
  }
</script>

<div class="mv">
  <div class="bar">
    {#if !loading && !error}
      {#if info.lines}<span class="badge teal">{count(info.lines)} lines</span>{/if}
      {#if info.meshes}
        <span class="badge teal">{count(info.meshes)} {info.meshes === 1 ? 'mesh' : 'meshes'}</span>
        <span class="muted">{count(info.triangles)} triangles</span>
        <span class="muted">{info.materials} {info.materials === 1 ? 'material' : 'materials'}{bounds ? '' : `, ${info.textured} with texture`}</span>
      {/if}
      <span class="muted">{info.dims}</span>
    {/if}
    <span class="grow"></span>
    {#if !bounds}<label class="check"><input type="checkbox" bind:checked={textures} disabled={loading || !!error || !found} />Textures</label>{/if}
    <label class="check"><input type="checkbox" bind:checked={wireframe} disabled={loading || !!error || !info.meshes} />Wireframe</label>
    <label class="check"><input type="checkbox" bind:checked={grid} disabled={loading || !!error} />Grid</label>
    <label class="check" title="Red is X, green is Y and blue is Z, which is up. The bright half is the positive direction."><input type="checkbox" bind:checked={axes} disabled={loading || !!error} />Axes</label>
    <button class="btn ghost small icon" onclick={() => api?.fit()} disabled={!api} title="Reset the view" aria-label="Reset the view"><Icon name="fit" size={14} /></button>
    <button class="btn small" onclick={save} disabled={!glb}><Icon name="download" size={13} />GLB{info.size ? ` (${bytes(info.size)})` : ''}</button>
  </div>
  <div class="stage" bind:this={host}>
    {#if loading}
      <div class="msg muted"><Icon name="spinner" size={20} />Building the 3D model</div>
    {:else if error}
      <div class="msg"><Icon name="alert" size={22} /><p>This model could not be shown: {error}</p></div>
    {:else if legend.length}
      <div class="legend" title="Each color is one material, such as stone or wood. The game has names for its materials, but it is not known which number belongs to which name.">
        <b>Materials</b>
        {#each legend as m (m.id)}
          <div><i style="background:{m.color}"></i><span class="mono">0x{m.id}</span><span class="muted">{count(m.triangles)} {m.triangles === 1 ? 'triangle' : 'triangles'}</span></div>
        {/each}
      </div>
    {/if}
  </div>
  {#if !loading && !error}
    {#if wanted.length}
      <div class={['tex', { all: !missing.length }]}>
        <Icon name={missing.length ? 'alert' : 'check'} size={14} />
        <span><b>Textures: {found} of {wanted.length - placeholders} found</b>{#if placeholders}{' '}and {placeholders} {placeholders === 1 ? 'placeholder' : 'placeholders'} (checkerboard){/if}{#if missing.length}{' '}in {storeCount} open texture {storeCount === 1 ? 'store' : 'stores'}{/if}</span>
        <span class="grow"></span>
        {#if missing.length}
          <button class="btn ghost small" onclick={() => (showMissing = !showMissing)}>{showMissing ? 'Hide' : 'Show'} missing</button>
          <button class="btn small" onclick={() => storeInput?.click()}><Icon name="upload" size={13} />Open texture stores</button>
        {/if}
      </div>
      {#if showMissing && missing.length}
        <div class="missing mono">
          {#each missing as t (t.hash)}<div>{t.name ?? t.hash}</div>{/each}
        </div>
      {/if}
      {#if missing.length}
        <div class="note muted">The game keeps textures in texture stores (.ttpf files) in <code>data/ttdb</code> and <code>pack/*/data/ttdb</code> of the game folder. Open them here, or open the whole game folder, and the model loads again with its textures. If you already did that, the missing ones are not in your game files.</div>
      {/if}
    {/if}
    <div class="note muted">Drag to turn, right drag to move, scroll to zoom, hold Ctrl to zoom slowly.{#if note}{' '}{note}{/if}</div>
  {/if}
  <input type="file" hidden multiple accept=".ttpf" bind:this={storeInput} onchange={addStores} />
</div>

<style>
  .mv {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--line);
    font-size: 12px;
    flex-wrap: wrap;
  }
  .grow {
    flex: 1;
  }
  .stage {
    flex: 1;
    min-height: 0;
    position: relative;
    overflow: hidden;
  }
  .stage :global(canvas) {
    display: block;
    outline: none;
  }
  .legend {
    position: absolute;
    top: 10px;
    left: 10px;
    max-height: calc(100% - 20px);
    overflow: auto;
    padding: 8px 10px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: rgba(19, 17, 26, 0.85);
    font-size: 11.5px;
  }
  .legend div {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 4px;
  }
  .legend i {
    width: 12px;
    height: 12px;
    border-radius: 3px;
  }
  .msg {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    text-align: center;
    padding: 20px;
  }
  .msg p {
    margin: 0;
    max-width: 380px;
  }
  .note {
    padding: 6px 12px;
    font-size: 11.5px;
    border-top: 1px solid var(--line);
  }
  .note code {
    font-family: var(--mono);
    font-size: 11px;
    background: var(--bg-3);
    padding: 1px 4px;
    border-radius: 4px;
  }
  .tex {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    font-size: 12px;
    border-top: 1px solid var(--line);
    background: var(--amber-bg);
    color: var(--amber);
  }
  .tex.all {
    background: var(--green-bg);
    color: var(--green);
  }
  .tex b {
    font-weight: 600;
  }
  .missing {
    max-height: 120px;
    overflow: auto;
    padding: 6px 12px;
    font-size: 11.5px;
    color: var(--fg-1);
    border-top: 1px solid var(--line);
  }
</style>

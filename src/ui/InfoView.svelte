<script lang="ts">
  import { app } from '../lib/app.svelte';
  import { bytes, count, hex } from '../lib/format';
  import { pathOf, walk, type TreeNode } from '../lib/tree';

  let { node }: { node: TreeNode } = $props();

  interface Row {
    k: string;
    v: string;
    mono?: boolean;
    hint?: string;
  }

  let rows = $derived.by(() => {
    void app.version;
    const n = node;
    const out: Row[] = [{ k: 'Path', v: pathOf(n) }];
    const r = n.row;
    if (r) {
      const [, name, hash, joaat, type, ext, offset, stored, size, virt, chunks, chunkFormat, codec, encrypted] = r;
      out.push(
        { k: 'Name', v: name ?? 'Not known (not in the name list)' },
        { k: 'Name hash', v: hash, mono: true, hint: 'MurmurHash3 based 64-bit hash of the name, which the archive stores instead of the name' },
        { k: 'JOAAT hash', v: joaat === null ? 'None' : `${hex(joaat >>> 0, 8)} (${joaat >>> 0})`, mono: true, hint: 'Jenkins one-at-a-time 32-bit hash of the name' },
        { k: 'Type', v: type === null ? 'Untyped file' : `${ext ?? '?'} (type ${type})` },
        { k: 'Size', v: `${bytes(size)} (${count(size)} bytes)` },
        { k: 'Stored size', v: `${bytes(stored)} (${count(stored)} bytes)` },
        { k: 'Ratio', v: size ? `${((stored / size) * 100).toFixed(1)}%` : '' },
        { k: 'Offset', v: `${hex(offset)} (${count(offset)})`, mono: true },
        { k: 'Compression', v: codec },
        { k: 'Chunks', v: chunks ? `${chunks} (format ${chunkFormat})` : 'None, stored in one piece' },
        { k: 'Encrypted', v: encrypted ? 'Yes, AES-256 CTR' : 'No' },
      );
      if (virt > 0) out.push({ k: 'Resource', v: `Virtual block ${bytes(virt)}, physical block ${bytes(Math.max(0, size - virt))}`, hint: 'Resources are loaded into memory as two blocks: CPU data and GPU data' });
    } else if (n.disk) {
      out.push({ k: 'Size', v: `${bytes(n.size)} (${count(n.size)} bytes)` }, { k: 'Source', v: 'A loose file on your disk' });
      if (n.disk.lastModified) out.push({ k: 'Modified', v: new Date(n.disk.lastModified).toLocaleString() });
    }
    const i = n.info;
    if (i) {
      out.push(
        { k: 'Archive id', v: i.id, mono: true },
        { k: 'Entries', v: count(i.entries) },
        { k: 'Archive size', v: bytes(i.size) },
        { k: 'TOC encrypted', v: i.encrypted ? `Yes (cipher byte ${hex(i.crypt, 2)})` : 'No' },
        { k: 'TOC size', v: `${hex(i.tocSize)} (${count(i.tocSize)} bytes)`, mono: true },
        { k: 'Columns', v: String(i.columns), hint: 'The table of contents is stored as columns of values, one column per kind of value' },
        { k: 'Signed', v: i.signed ? 'Yes, RSA-2048' : 'No' },
        { k: 'Platform', v: i.platform },
      );
    }
    if (n.kind === 'dir' || n.kind === 'archive' || n.kind === 'store') {
      if (n.children) {
        let files = 0;
        let folders = 0;
        let total = 0;
        walk(n, (c) => {
          if (c === n) return;
          if (c.kind === 'file' || c.kind === 'texture') {
            files++;
            total += c.size;
          } else folders++;
        });
        out.push({ k: 'Contents', v: `${count(files)} files, ${count(folders)} folders and archives (loaded so far)` }, { k: 'Total size', v: bytes(total) });
      } else if (n.size && !r) out.push({ k: 'Size', v: bytes(n.size) });
    }
    const t = n.storeTexture;
    if (t) {
      out.push(
        { k: 'Texture hash', v: t.hash, mono: true },
        { k: 'Format', v: `${t.format} (DXGI ${t.dxgi})` },
        { k: 'Size', v: `${t.width}×${t.height}` },
        { k: 'Mip levels', v: String(t.levels) },
        { k: 'Slices', v: t.cube ? `${t.arraySize} (cube faces)` : t.volume ? `${t.arraySize} (volume depth)` : String(t.arraySize) },
        { k: 'Tile mode', v: String(t.tileMode) },
      );
    }
    return out.filter((r) => r.v !== '');
  });
</script>

<div class="info">
  <table>
    <tbody>
      {#each rows as r, i (i)}
        <tr>
          <th title={r.hint}>{r.k}{#if r.hint}<span class="q">?</span>{/if}</th>
          <td class={{ mono: r.mono }}>{r.v}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .info {
    flex: 1;
    overflow: auto;
    padding: 10px 14px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th {
    width: 140px;
    text-align: left;
    font-weight: 500;
    color: var(--fg-2);
    padding: 7px 10px 7px 0;
    vertical-align: top;
    white-space: nowrap;
  }
  td {
    padding: 7px 0;
    word-break: break-all;
    user-select: text;
  }
  tr {
    border-bottom: 1px solid var(--line);
  }
  .q {
    display: inline-grid;
    place-items: center;
    width: 13px;
    height: 13px;
    margin-left: 5px;
    border-radius: 50%;
    background: var(--bg-3);
    color: var(--fg-2);
    font-size: 9px;
    cursor: help;
  }
</style>

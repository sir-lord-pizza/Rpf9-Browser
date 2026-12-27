import { downloadZip } from 'client-zip';
import { app } from './app.svelte';
import { download } from './format';
import { isContainer, type TreeNode } from './tree';

export const canPickFolder = typeof window !== 'undefined' && 'showDirectoryPicker' in window;

interface Item {
  node: TreeNode;
  path: string;
}

class Extract {
  running = $state(false);
  done = $state(0);
  total = $state(0);
  current = $state('');
  failed = $state<string[]>([]);
  private cancelled = false;

  private async collect(root: TreeNode, unpackNested: boolean): Promise<Item[]> {
    const out: Item[] = [];
    const visit = async (n: TreeNode, path: string) => {
      if (this.cancelled) return;
      const container = isContainer(n) && (n === root || n.kind === 'dir' || n.kind === 'store' || unpackNested || !n.row);
      if (container) {
        if (!n.children) {
          this.current = `Opening ${n.name}`;
          await app.load(n);
        }
        for (const c of n.children ?? []) await visit(c, path ? `${path}/${c.name}` : c.name);
        return;
      }
      out.push({ node: n, path });
    };
    await visit(root, '');
    return out;
  }

  async file(n: TreeNode) {
    try {
      download(n.name, (await app.read(n)) as BlobPart);
    } catch (e) {
      app.toast('error', `${n.name} could not be read: ${(e as Error).message}`);
    }
  }

  async run(root: TreeNode, target: 'folder' | 'zip', unpackNested: boolean) {
    if (!isContainer(root)) return this.file(root);
    this.cancelled = false;
    this.running = true;
    this.failed = [];
    this.done = 0;
    this.total = 0;
    try {
      let dir: FileSystemDirectoryHandle | null = null;
      if (target === 'folder') {
        dir = await (window as unknown as { showDirectoryPicker(o: object): Promise<FileSystemDirectoryHandle> }).showDirectoryPicker({ mode: 'readwrite' });
        dir = await dir.getDirectoryHandle(root.name.replace(/[<>:"\\|?*]/g, '_'), { create: true });
      }
      const items = await this.collect(root, unpackNested);
      this.total = items.length;
      if (dir) await this.toFolder(dir, items);
      else await this.toZip(root, items);
      if (!this.cancelled) app.toast('success', `Extracted ${this.done - this.failed.length} files${this.failed.length ? `, ${this.failed.length} failed` : ''}.`);
    } catch (e) {
      if ((e as Error).name !== 'AbortError') app.toast('error', `Extract stopped: ${(e as Error).message}`);
    } finally {
      this.running = false;
      this.current = '';
    }
  }

  private async read(item: Item): Promise<Uint8Array | null> {
    this.current = item.path;
    try {
      return await app.read(item.node);
    } catch (e) {
      this.failed.push(`${item.path}: ${(e as Error).message}`);
      return null;
    } finally {
      this.done++;
    }
  }

  private async toFolder(root: FileSystemDirectoryHandle, items: Item[]) {
    const dirs = new Map<string, FileSystemDirectoryHandle>([['', root]]);
    const dirOf = async (path: string): Promise<FileSystemDirectoryHandle> => {
      const known = dirs.get(path);
      if (known) return known;
      const cut = path.lastIndexOf('/');
      const parent = await dirOf(cut < 0 ? '' : path.slice(0, cut));
      const d = await parent.getDirectoryHandle(clean(path.slice(cut + 1)), { create: true });
      dirs.set(path, d);
      return d;
    };
    for (const item of items) {
      if (this.cancelled) return;
      const data = await this.read(item);
      if (!data) continue;
      const cut = item.path.lastIndexOf('/');
      const d = await dirOf(cut < 0 ? '' : item.path.slice(0, cut));
      const f = await d.getFileHandle(clean(item.path.slice(cut + 1)), { create: true });
      const w = await f.createWritable();
      await w.write(data as FileSystemWriteChunkType);
      await w.close();
    }
  }

  private async toZip(root: TreeNode, items: Item[]) {
    const self = this;
    async function* files() {
      for (const item of items) {
        if (self.cancelled) return;
        const data = await self.read(item);
        if (data) yield { name: item.path, input: data, lastModified: new Date() };
      }
    }
    const blob = await downloadZip(files()).blob();
    if (!this.cancelled) download(`${root.name}.zip`, blob, 'application/zip');
  }

  cancel() {
    this.cancelled = true;
  }
}

function clean(name: string): string {
  return name.replace(/[<>:"\\|?*\x00-\x1f]/g, '_') || '_';
}

export const extract = new Extract();

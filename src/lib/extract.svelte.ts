import { downloadZip } from 'client-zip';
import { app } from './app.svelte';
import { CSharp } from './csharp.svelte';
import { download } from './format';
import { isScript, Scripts } from './scripts.svelte';
import { isContainer, type ExtractItem, type ExtractTarget, type TreeNode } from './tree';
import { refKey } from './types';

export const canPickFolder = typeof window !== 'undefined' && 'showDirectoryPicker' in window;

interface Out {
  path: string;
  data: Uint8Array;
}

export type ExtractWhat = 'all' | 'sounds' | 'converted' | 'scripts' | 'csharp';

// from this number on, it is faster to connect all scripts of an archive once
const MANY = 12;
const isCode = (what: ExtractWhat) => what === 'scripts' || what === 'csharp';

const SOUND_EXT: Record<string, string> = { 'audio/ogg': 'opus', 'audio/wav': 'wav' };

function isAwc(b: Uint8Array): boolean {
  return b.length >= 4 && b[0] === 0x41 && b[1] === 0x44 && b[2] === 0x41 && b[3] === 0x54;
}

class Extract {
  running = $state(false);
  done = $state(0);
  total = $state(0);
  current = $state('');
  failed = $state<string[]>([]);
  saved = 0;
  private what: ExtractWhat = 'all';
  private notice = '';
  private cancelled = false;
  private scripts = $state.raw<Scripts | CSharp | null>(null);

  ask(target: ExtractTarget) {
    this.failed = [];
    app.extractTarget = target;
    app.dialog = 'extract';
  }

  askNode(n: TreeNode) {
    this.ask({ name: n.name, label: n.name, items: [{ node: n, path: isContainer(n) ? '' : n.name }] });
  }

  private async collect(target: ExtractTarget, unpackNested: boolean): Promise<ExtractItem[]> {
    const out: ExtractItem[] = [];
    const seen = new Set<TreeNode>();
    const visit = async (n: TreeNode, path: string) => {
      if (this.cancelled || seen.has(n)) return;
      seen.add(n);
      const container = isContainer(n) && (!path || n.kind === 'dir' || n.kind === 'store' || unpackNested || !n.row);
      if (container) {
        if (!n.children) {
          this.current = `Opening ${n.name}`;
          await app.load(n);
        }
        if (!n.children) this.failed.push(`${path || n.name}: ${n.error ?? 'still being opened, try again in a moment'}`);
        for (const c of n.children ?? []) {
          const p = path ? `${path}/${c.name}` : c.name;
          if (!target.skip?.(p)) await visit(c, p);
        }
        return;
      }
      out.push({ node: n, path });
    };
    for (const x of target.items) await visit(x.node, x.path);
    return out;
  }

  async file(n: TreeNode) {
    try {
      download(n.name, (await app.read(n)) as BlobPart);
    } catch (e) {
      app.toast('error', `${n.name} could not be read: ${(e as Error).message}`);
    }
  }

  async run(target: ExtractTarget, to: 'folder' | 'zip', unpackNested: boolean, what: ExtractWhat = 'all') {
    const only = target.items.length === 1 ? target.items[0].node : null;
    if (only && !isContainer(only) && what === 'all' && to === 'zip') return this.file(only);
    this.cancelled = false;
    this.running = true;
    this.failed = [];
    this.done = 0;
    this.total = 0;
    this.saved = 0;
    this.notice = '';
    this.what = what;
    this.scripts = null;
    const kind = isCode(what) ? 'script' : 'sound';
    try {
      let dir: FileSystemDirectoryHandle | null = null;
      if (to === 'folder') {
        dir = await (window as unknown as { showDirectoryPicker(o: object): Promise<FileSystemDirectoryHandle> }).showDirectoryPicker({ mode: 'readwrite' });
        dir = await dir.getDirectoryHandle(clean(target.name), { create: true });
      }
      let items = await this.collect(target, unpackNested || what !== 'all');
      if (isCode(what)) items = byArchive(items.filter((x) => isScript(x.node)));
      if (what === 'scripts') this.scripts = new Scripts();
      if (what === 'csharp') this.scripts = new CSharp(items.length > MANY);
      this.total = items.length;
      if (dir) await this.toFolder(dir, items);
      else await this.toZip(target.name, items);
      if (this.cancelled) return;
      const failed = this.failed.length ? `, ${this.failed.length} failed` : '';
      if (what === 'all') app.toast('success', `Extracted ${this.saved} files${failed}.`);
      else if (this.saved) app.toast('success', `Saved ${this.saved} ${kind} files${failed}.${this.notice ? ` ${this.notice}` : ''}`);
      else app.toast('info', `No ${kind} files were found in ${target.label}${failed}.`);
    } catch (e) {
      if ((e as Error).name !== 'AbortError') app.toast('error', `Extract stopped: ${(e as Error).message}`);
    } finally {
      this.scripts?.stop();
      this.scripts = null;
      this.running = false;
      this.current = '';
    }
  }

  private async read(item: ExtractItem): Promise<Out[]> {
    this.current = item.path;
    try {
      const out = this.scripts ? await this.code(item, this.scripts) : await this.outputs(item, await app.read(item.node));
      this.saved += out.length;
      return out;
    } catch (e) {
      this.failed.push(`${item.path}: ${(e as Error).message}`);
      return [];
    } finally {
      this.done++;
    }
  }

  private async code(item: ExtractItem, scripts: Scripts | CSharp): Promise<Out[]> {
    const { data, notice } = await scripts.export(item.node);
    this.notice ||= notice;
    return [{ path: item.path.replace(/\.zscript$/i, '') + (this.what === 'csharp' ? '.cs' : '.c'), data }];
  }

  private async outputs(item: ExtractItem, data: Uint8Array): Promise<Out[]> {
    if (this.what === 'all') return [{ path: item.path, data }];
    if (!isAwc(data)) return [];
    if (this.what === 'sounds') return [{ path: /\.[^/.]+$/.test(item.path) ? item.path : `${item.path}.awc`, data }];
    const sounds = (await app.viewBytes(data, item.node.name)).filter((p) => p.label.startsWith('Sound'));
    const stem = item.path.replace(/\.awc$/i, '');
    return sounds.map((p, i) => {
      const ext = SOUND_EXT[p.mime] ?? 'xma';
      const hash = /\(([0-9a-f]{8})/.exec(p.label)?.[1];
      const name = `${String(i + 1).padStart(3, '0')}${hash ? `_${hash}` : ''}.${ext}`;
      return { path: sounds.length === 1 ? `${stem}.${ext}` : `${stem}/${name}`, data: p.data };
    });
  }

  private async toFolder(root: FileSystemDirectoryHandle, items: ExtractItem[]) {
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
      for (const { path, data } of await this.read(item)) {
        const cut = path.lastIndexOf('/');
        const d = await dirOf(cut < 0 ? '' : path.slice(0, cut));
        const f = await d.getFileHandle(clean(path.slice(cut + 1)), { create: true });
        const w = await f.createWritable();
        await w.write(data as FileSystemWriteChunkType);
        await w.close();
      }
    }
  }

  private async toZip(name: string, items: ExtractItem[]) {
    const self = this;
    async function* files() {
      for (const item of items) {
        if (self.cancelled) return;
        for (const { path, data } of await self.read(item)) yield { name: path, input: data, lastModified: new Date() };
      }
    }
    const blob = await downloadZip(files()).blob();
    if (!this.cancelled && this.saved) download(`${name}${this.what === 'all' ? '' : isCode(this.what) ? '_scripts' : '_sounds'}.zip`, blob, 'application/zip');
  }

  get step(): string {
    return this.scripts?.status ?? '';
  }

  cancel() {
    this.cancelled = true;
    this.scripts?.stop();
  }
}

function clean(name: string): string {
  return name.replace(/[<>:"\\|?*\x00-\x1f]/g, '_') || '_';
}

// scripts of one archive need each other, so going back and forth between archives would read them again
function byArchive(items: ExtractItem[]): ExtractItem[] {
  const groups = new Map<string, ExtractItem[]>();
  for (const x of items) {
    const key = x.node.disk ? 'disk' : refKey(x.node.ref!);
    const group = groups.get(key);
    if (group) group.push(x);
    else groups.set(key, [x]);
  }
  return [...groups.values()].flat();
}

export const extract = new Extract();

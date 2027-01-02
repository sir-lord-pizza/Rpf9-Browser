import { downloadZip } from 'client-zip';
import { app } from './app.svelte';
import { CSharp, type Libraries } from './csharp.svelte';
import { download, fileName } from './format';
import { nativeNames } from './nativelists';
import { isScript } from './scripts';
import { isContainer, type ExtractItem, type ExtractTarget, type TreeNode } from './tree';
import { refKey } from './types';
import { viewer } from './viewer';

export const canPickFolder = typeof window !== 'undefined' && 'showDirectoryPicker' in window;

interface Out {
  path: string;
  data: Uint8Array;
}

export type ExtractWhat = 'all' | 'sounds' | 'converted' | 'scripts';

export interface CodeOptions {
  // the slow and better version of C# code
  better: boolean;
  // a comment at the top that explains words and natives
  notes: boolean;
  // how many scripts to write next to each other, or 0 to choose by itself
  workers: number;
}

// from this number on, it is faster to connect all scripts of an archive once
const MANY = 12;

// measured: a worker for the better version starts with the first, and is replaced when it reaches the second
export const WORKER_GB = { start: 1.2, most: 2 };
export const MAX_WORKERS = navigator.hardwareConcurrency || 2;
// Firefox and Safari do not tell this
export const memoryGb = (navigator as { deviceMemory?: number }).deviceMemory;
export const AUTO_WORKERS = autoWorkers();

function autoWorkers(): number {
  const unknown = MAX_WORKERS >= 8 ? 2 : 1;
  const most = memoryGb === undefined ? unknown : memoryGb >= 32 ? 6 : memoryGb >= 16 ? 3 : memoryGb >= 8 ? 2 : 1;
  return Math.min(most, Math.max(1, MAX_WORKERS - 1));
}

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
  private notes = false;
  // scripts that only have the quick version, when the better one was asked for
  private quick = 0;
  private began = 0;
  private cancelled = false;
  private writers = $state.raw<CSharp[]>([]);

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

  async run(target: ExtractTarget, to: 'folder' | 'zip', unpackNested: boolean, what: ExtractWhat = 'all', { better, notes, workers }: CodeOptions = { better: false, notes: false, workers: 0 }) {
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
    this.notes = notes;
    this.quick = 0;
    this.began = 0;
    this.writers = [];
    const kind = what === 'scripts' ? 'script' : 'sound';
    try {
      let dir: FileSystemDirectoryHandle | null = null;
      if (to === 'folder') {
        dir = await (window as unknown as { showDirectoryPicker(o: object): Promise<FileSystemDirectoryHandle> }).showDirectoryPicker({ mode: 'readwrite' });
        dir = await dir.getDirectoryHandle(fileName(target.name), { create: true });
      }
      let items = await this.collect(target, unpackNested || what !== 'all');
      if (what === 'scripts') items = byArchive(items.filter((x) => isScript(x.node)));
      if (what === 'scripts' && !better) this.writers = [new CSharp(items.length > MANY ? 'all' : 'quick')];
      if (what === 'scripts' && better) {
        const libraries: Libraries = new Map();
        this.writers = Array.from({ length: Math.min(workers || AUTO_WORKERS, items.length) }, () => new CSharp(libraries));
      }
      this.total = items.length;
      if (dir) await this.toFolder(dir, items);
      else await this.toZip(target.name, items);
      if (this.cancelled) return;
      const failed = this.failed.length ? `, ${this.failed.length} failed` : '';
      if (what === 'all') app.toast('success', `Extracted ${this.saved} files${failed}.`);
      else if (this.saved) app.toast('success', `Saved ${this.saved} ${kind} files${failed}.${better && this.quick ? ` ${this.quick === 1 ? 'One of them is' : `${this.quick} of them are`} the quick version, because the better one could not be made.` : ''}${this.notice ? ` ${this.notice}` : ''}`);
      else app.toast('info', `No ${kind} files were found in ${target.label}${failed}.`);
    } catch (e) {
      if ((e as Error).name !== 'AbortError') app.toast('error', `Extract stopped: ${(e as Error).message}`);
    } finally {
      for (const w of this.writers) w.stop();
      this.writers = [];
      this.running = false;
      this.current = '';
    }
  }

  // one file for each writer at the same time, in the order in which they are ready
  private async *results(items: ExtractItem[]): AsyncGenerator<Out> {
    const lanes: (CSharp | null)[] = this.writers.length ? [...this.writers] : [null];
    const busy = new Map<CSharp | null, Promise<{ lane: CSharp | null; out: Out[] }>>();
    let next = 0;
    const start = (lane: CSharp | null) => {
      if (this.cancelled || next >= items.length) return;
      busy.set(lane, this.read(items[next++], lane).then((out) => ({ lane, out })));
    };
    lanes.forEach(start);
    while (busy.size) {
      const { lane, out } = await Promise.race(busy.values());
      busy.delete(lane);
      if (this.cancelled) return;
      start(lane);
      yield* out;
    }
  }

  private async read(item: ExtractItem, writer: CSharp | null): Promise<Out[]> {
    this.current = item.path;
    try {
      const out = writer ? await this.code(item, writer) : await this.outputs(item, await app.read(item.node));
      this.saved += out.length;
      return out;
    } catch (e) {
      this.failed.push(`${item.path}: ${(e as Error).message}`);
      return [];
    } finally {
      this.done++;
      this.began ||= Date.now();
    }
  }

  private async code(item: ExtractItem, writer: CSharp): Promise<Out[]> {
    const made = await writer.export(item.node);
    this.notice ||= made.notice;
    if (!made.better) this.quick++;
    let { data } = made;
    if (this.notes) {
      // the notes have the other names of natives
      await nativeNames();
      const notes = new TextEncoder().encode(viewer().notes(new TextDecoder().decode(data)));
      const both = new Uint8Array(notes.length + data.length);
      both.set(notes);
      both.set(data, notes.length);
      data = both;
    }
    return [{ path: item.path.replace(/\.zscript$/i, '') + '.cs', data }];
  }

  private async outputs(item: ExtractItem, data: Uint8Array): Promise<Out[]> {
    if (this.what === 'all') return [{ path: item.path, data }];
    if (!isAwc(data)) return [];
    if (this.what === 'sounds') return [{ path: /\.[^/.]+$/.test(item.path) ? item.path : `${item.path}.awc`, data }];
    const parts = await app.viewBytes(data, item.node.name);
    const sounds = parts.filter((p) => p.kind === 'audio');
    const broken = parts.find((p) => p.label === 'Broken sounds');
    if (broken) for (const line of new TextDecoder().decode(broken.data).split('\n')) this.failed.push(`${item.path}: ${line}`);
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
      const d = await parent.getDirectoryHandle(fileName(path.slice(cut + 1)), { create: true });
      dirs.set(path, d);
      return d;
    };
    for await (const { path, data } of this.results(items)) {
      const cut = path.lastIndexOf('/');
      try {
        const d = await dirOf(cut < 0 ? '' : path.slice(0, cut));
        const f = await d.getFileHandle(fileName(path.slice(cut + 1)), { create: true });
        const w = await f.createWritable();
        await w.write(data as FileSystemWriteChunkType);
        await w.close();
      } catch (e) {
        // the browser refuses some names, and the other files can still be saved
        this.saved--;
        this.failed.push(`${path}: ${(e as Error).message}`);
      }
    }
  }

  private async toZip(name: string, items: ExtractItem[]) {
    const self = this;
    async function* files() {
      for await (const { path, data } of self.results(items)) yield { name: path, input: data, lastModified: new Date() };
    }
    const blob = await downloadZip(files()).blob();
    if (!this.cancelled && this.saved) download(`${name}${this.what === 'all' ? '' : this.what === 'scripts' ? '_scripts' : '_sounds'}.zip`, blob, 'application/zip');
  }

  get step(): string {
    return this.writers.find((w) => w.status)?.status ?? '';
  }

  // about how long it still takes, once a few files show how fast it goes
  get left(): string {
    if (!this.writers.length || this.done < 10) return '';
    const minutes = Math.ceil((((Date.now() - this.began) / (this.done - 1)) * (this.total - this.done)) / 60_000);
    return minutes > 1 ? `About ${minutes} minutes left` : 'About a minute left';
  }

  cancel() {
    this.cancelled = true;
    for (const w of this.writers) w.stop();
  }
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

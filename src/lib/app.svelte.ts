import wasmUrl from '../wasm/rpfweb.wasm?url';
import { download } from './format';
import { Client } from './rpc';
import { gunzipIfNeeded, storage } from './storage';
import { fillArchive, fillStore, isContainer, node, walk, type TreeNode } from './tree';
import type { ArchiveInfo, EntryRow, KeyInfo, StoreTexture, TextureInfo } from './types';

export const WASM_URL = new URL(wasmUrl, import.meta.url).href;

const EXE_NAMES = ['game_scarlett_master.exe'];

export interface Toast {
  id: number;
  kind: 'info' | 'error' | 'success';
  text: string;
}

export interface NamesState {
  status: 'off' | 'idle' | 'loading' | 'ready' | 'error';
  count: number;
  error?: string;
  custom: string[];
}

export interface RgbaImage {
  width: number;
  height: number;
  png: boolean;
  data: ArrayBuffer;
}

class App {
  roots = $state.raw<TreeNode[]>([]);
  version = $state(0);
  dir = $state.raw<TreeNode | null>(null);
  file = $state.raw<TreeNode | null>(null);
  expanded = $state.raw(new Set<number>());
  keys = $state.raw<KeyInfo | null>(null);
  names = $state<NamesState>({ status: 'idle', count: 0, custom: [] });
  toasts = $state<Toast[]>([]);
  ready = $state(false);
  mode = $state<'browse' | 'search'>('browse');
  dialog = $state<null | 'keys' | 'names' | 'about' | 'extract'>(null);
  extractTarget = $state.raw<TreeNode | null>(null);
  jumpTo = $state.raw<{ node: TreeNode; line: number; column: number; length: number } | null>(null);

  readonly files = new Map<number, { blob: Blob; name: string }>();
  private client!: Client;
  private nextFile = 1;
  private namesPromise: Promise<void> | null = null;
  private toastId = 1;

  async init() {
    const worker = new Worker(new URL('../workers/archive.worker.ts', import.meta.url), { type: 'module' });
    this.client = new Client(worker);
    await this.client.call('init', { wasm: WASM_URL });
    const saved = await storage.getKey().catch(() => undefined);
    if (saved) {
      try {
        this.keys = await this.client.call<KeyInfo>('importKey', { bytes: saved });
      } catch (e) {
        this.toast('error', `The saved key file could not be read: ${(e as Error).message}`);
      }
    }
    const fields = await storage.getFieldNames().catch(() => undefined);
    if (fields) await this.call('importFieldNames', { bytes: fields }).catch(() => undefined);
    if (!storage.namesEnabled) this.names.status = 'off';
    this.names.custom = (await storage.getCustomNames().catch(() => [])).map((c) => c.name);
    this.ready = true;
  }

  toast(kind: Toast['kind'], text: string, ms = kind === 'error' ? 9000 : 4500) {
    const id = this.toastId++;
    this.toasts.push({ id, kind, text });
    setTimeout(() => (this.toasts = this.toasts.filter((t) => t.id !== id)), ms);
  }

  touch() {
    this.version++;
  }

  call<T>(cmd: string, args: unknown = {}): Promise<T> {
    return this.client.call<T>(cmd, args);
  }

  async loadExe(file: File) {
    try {
      this.keys = await this.call<KeyInfo>('loadExe', { blob: file });
      await this.saveKey();
      await storage.setFieldNames(new Uint8Array(await this.call<ArrayBuffer>('exportFieldNames'))).catch(() => undefined);
      this.toast('success', 'Keys loaded from the game executable. They are saved in this browser.');
      await this.retryFailed();
    } catch (e) {
      this.toast('error', `This file has no keys: ${(e as Error).message}`);
    }
  }

  async importKey(file: File) {
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      this.keys = await this.call<KeyInfo>('importKey', { bytes });
      await storage.setKey(bytes);
      this.toast('success', 'Key file loaded. It is saved in this browser.');
      await this.retryFailed();
    } catch (e) {
      this.toast('error', `This is not a valid key file: ${(e as Error).message}`);
    }
  }

  async exportKeyBytes(): Promise<Uint8Array | null> {
    const b = await this.call<Uint8Array | null>('exportKey');
    return b ? new Uint8Array(b) : null;
  }

  async exportKey() {
    const b = await this.exportKeyBytes();
    if (b) download('rpf9-keys.vrpfkey', b as BlobPart);
  }

  async clearKeys() {
    await storage.clearKey();
    location.reload();
  }

  private async saveKey() {
    const b = await this.exportKeyBytes();
    if (b) await storage.setKey(b);
  }

  private async retryFailed() {
    for (const r of this.roots)
      walk(r, (n) => {
        if (n.error && n.kind === 'archive') {
          n.error = undefined;
          n.children = null;
          if (this.expanded.has(n.id) || this.dir === n) void this.load(n);
        }
      });
    this.touch();
  }

  ensureNames(): Promise<void> {
    if (this.names.status === 'off') return Promise.resolve();
    this.namesPromise ??= this.loadNames().catch((e) => {
      this.names.status = 'error';
      this.names.error = (e as Error).message;
      this.toast('error', `The name list could not be loaded, files show as hashes: ${(e as Error).message}`);
    });
    return this.namesPromise;
  }

  private async loadNames() {
    this.names.status = 'loading';
    const url = storage.namesUrl;
    let data: Uint8Array | undefined;
    const cached = await storage.getNamesCache().catch(() => undefined);
    if (cached && cached.url === url) data = cached.data;
    if (!data) {
      const res = await fetch(url, { credentials: 'omit', referrerPolicy: 'no-referrer' });
      if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
      data = new Uint8Array(await res.arrayBuffer());
      await storage.setNamesCache(url, data).catch(() => undefined);
    }
    let count = await this.call<number>('loadNames', { text: await gunzipIfNeeded(data), append: false });
    for (const c of await storage.getCustomNames()) count = await this.call<number>('loadNames', { text: await gunzipIfNeeded(c.text), append: true });
    this.names.count = count;
    this.names.status = 'ready';
  }

  async reloadNames() {
    this.namesPromise = null;
    if (!storage.namesEnabled) {
      await this.call('loadNames', { text: new Uint8Array(), append: false });
      this.names.status = 'off';
      this.names.count = 0;
    } else {
      this.names.status = 'idle';
      await this.ensureNames();
    }
    this.names.custom = (await storage.getCustomNames()).map((c) => c.name);
    await this.relistAll();
  }

  private async relistAll() {
    const tops: TreeNode[] = [];
    for (const r of this.roots)
      walk(r, (n) => {
        if (n.kind !== 'archive' || n.row) return;
        if (n.children) tops.push(n);
        return false;
      });
    for (const n of tops) {
      n.children = null;
      n.info = undefined;
    }
    this.file = null;
    const top = tops.find((t) => this.isInside(this.dir, t));
    if (top) this.dir = top;
    for (const n of tops) await this.load(n);
    this.touch();
  }

  isInside(x: TreeNode | null, n: TreeNode): boolean {
    for (let c = x; c; c = c.parent) if (c === n) return true;
    return false;
  }

  private register(blob: Blob, name: string): number {
    const id = this.nextFile++;
    this.files.set(id, { blob, name });
    void this.call('addFile', { id, blob, name });
    return id;
  }

  async openFiles(list: File[]) {
    if (!list.length) return;
    const exe = list.find((f) => EXE_NAMES.includes(f.name.toLowerCase()));
    if (exe && !this.keys) await this.loadExe(exe);
    const folders = new Map<string, TreeNode>();
    const added: TreeNode[] = [];
    const roots = [...this.roots];
    for (const f of list) {
      if (f === exe && !(f as File & { webkitRelativePath?: string }).webkitRelativePath) continue;
      const rel = (f as File & { webkitRelativePath?: string }).webkitRelativePath || f.name;
      const parts = rel.split('/').filter(Boolean);
      const name = parts.pop()!;
      let parent: TreeNode | null = null;
      let path = '';
      for (const p of parts) {
        path += '/' + p;
        let d = folders.get(path);
        if (!d) {
          d = node({ name: p, kind: 'dir', parent, children: [] });
          folders.set(path, d);
          if (parent) parent.children!.push(d);
          else roots.push(d), added.push(d);
        }
        parent = d;
      }
      const lower = name.toLowerCase();
      const kind = lower.endsWith('.rpf') ? 'archive' : lower.endsWith('.ttpf') ? 'store' : 'file';
      const n = node({ name, kind, parent, size: f.size, disk: kind === 'file' ? f : undefined });
      if (kind !== 'file') {
        n.fileId = this.register(f, name);
        if (kind === 'archive') n.ref = { file: n.fileId, chain: [] };
      }
      if (parent) parent.children!.push(n);
      else roots.push(n), added.push(n);
    }
    for (const d of folders.values()) {
      d.children!.sort((a, b) => Number(isContainer(b)) - Number(isContainer(a)) || a.name.localeCompare(b.name));
      d.size = 0;
    }
    this.roots = roots;
    const first = added.find((n) => n.kind !== 'file') ?? added[0];
    if (first) {
      if (first.kind === 'file') this.select(first);
      else await this.navigate(first);
    }
    this.mode = 'browse';
    this.touch();
  }

  async load(n: TreeNode) {
    if (n.children || n.loading || n.error) return;
    if (n.kind !== 'archive' && n.kind !== 'store') return;
    n.loading = true;
    this.touch();
    try {
      if (n.kind === 'archive') {
        await this.ensureNames();
        const ivs = this.keys?.ivs ?? 0;
        const res = await this.call<{ info: ArchiveInfo; rows: EntryRow[] }>('list', { ref: n.ref });
        fillArchive(n, res.rows, res.info);
        if (this.keys) {
          const info = await this.call<KeyInfo | null>('keyInfo');
          if (info && info.ivs > ivs) {
            this.keys = info;
            await this.saveKey();
          }
        }
      } else {
        await this.ensureNames();
        fillStore(n, await this.call<StoreTexture[]>('storeList', { file: n.fileId }));
      }
    } catch (e) {
      n.error = (e as Error).message;
    } finally {
      n.loading = false;
      this.touch();
    }
  }

  async navigate(n: TreeNode) {
    if (!isContainer(n)) return this.select(n);
    this.dir = n;
    const set = new Set(this.expanded);
    for (let c: TreeNode | null = n.parent; c; c = c.parent) set.add(c.id);
    this.expanded = set;
    this.mode = 'browse';
    await this.load(n);
  }

  select(n: TreeNode | null) {
    this.file = n;
  }

  async toggle(n: TreeNode) {
    const set = new Set(this.expanded);
    if (set.has(n.id)) set.delete(n.id);
    else {
      set.add(n.id);
      void this.load(n);
    }
    this.expanded = set;
  }

  closeRoot(n: TreeNode) {
    walk(n, (c) => {
      if (c.fileId && !c.row && (c.kind === 'archive' || c.kind === 'store')) {
        void this.call('removeFile', { id: c.fileId });
        this.files.delete(c.fileId);
      }
    });
    this.roots = this.roots.filter((r) => r !== n);
    if (this.isInside(this.dir, n)) this.dir = this.roots[0] ?? null;
    if (this.isInside(this.file, n)) this.file = null;
    this.touch();
  }

  async read(n: TreeNode, raw = false): Promise<Uint8Array> {
    if (n.disk) return new Uint8Array(await n.disk.arrayBuffer());
    if (n.kind === 'texture') return new Uint8Array(await this.call<ArrayBuffer>('storeDds', { file: n.fileId, t: n.storeTexture!.i }));
    if (!n.row) throw new Error('nothing to read');
    const container = n.kind === 'archive' ? { file: n.ref!.file, chain: n.ref!.chain.slice(0, -1) } : n.ref!;
    return new Uint8Array(await this.call<ArrayBuffer>('read', { ref: container, entry: n.row[0], raw }));
  }

  textures(n: TreeNode) {
    return this.call<TextureInfo[]>('textures', { ref: n.ref, entry: n.row![0] });
  }

  textureRgba(n: TreeNode, t: number, level: number) {
    if (n.kind === 'texture') return this.call<RgbaImage>('storeRgba', { file: n.fileId, t: n.storeTexture!.i, level });
    return this.call<RgbaImage>('textureRgba', { ref: n.ref, entry: n.row![0], t, level });
  }

  async textureDds(n: TreeNode, t: number): Promise<Uint8Array> {
    if (n.kind === 'texture') return this.read(n);
    return new Uint8Array(await this.call<ArrayBuffer>('textureDds', { ref: n.ref, entry: n.row![0], t }));
  }

  async metaXml(n: TreeNode): Promise<string> {
    if (n.disk) return this.call<string>('bytesXml', { bytes: new Uint8Array(await n.disk.arrayBuffer()) });
    return this.call<string>('metaXml', { ref: n.ref, entry: n.row![0] });
  }

  verify(n: TreeNode) {
    return this.call<{ ok: boolean; problems: string[]; notes: string[] }>('verify', { ref: n.ref });
  }

  async openSearchResult(n: TreeNode, line: number, column: number, length: number) {
    if (n.parent) {
      this.dir = n.parent;
      const set = new Set(this.expanded);
      for (let c: TreeNode | null = n.parent; c; c = c.parent) set.add(c.id);
      this.expanded = set;
    }
    this.file = n;
    this.jumpTo = line > 0 ? { node: n, line, column, length } : null;
  }
}

export const app = new App();

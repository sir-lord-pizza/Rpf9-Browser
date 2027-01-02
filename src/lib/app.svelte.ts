import { download } from './format';
import { hashText, keysOf } from './hashtext';
import type { HashKey } from './hash';
import { loadWorkers, startWorker, wasmModule } from './workers';
import { isMenu } from './kinds';
import { Client, FatalError } from './rpc';
import { csharp, stopScripts } from './csharp.svelte';
import { forgetTexts } from './gametexts';
import { closeMenus } from './gfx/session.svelte';
import { search } from './search.svelte';
import type { VideoInfo } from './engine';
import { detect, fetchSource, sources, type Format } from './namesources';
import { gunzipIfNeeded, storage } from './storage';
import { computeSizes, fillArchive, fillStore, isContainer, node, walk, type ExtractTarget, type TreeNode } from './tree';
import type { CodePlace, ExactPlace, ArchiveInfo, EntryRow, KeyInfo, StoreTexture, TextureInfo } from './types';

const EXE_NAMES = ['game_scarlett_master.exe'];

export interface Toast {
  id: number;
  kind: 'info' | 'error' | 'success';
  text: string;
}

export interface NamesState {
  status: 'off' | 'idle' | 'loading' | 'ready' | 'error';
  count: number;
  hashes: number;
  progress: string;
  errors: string[];
  error?: string;
  custom: string[];
}

export interface ViewPart {
  label: string;
  kind: 'text' | 'image' | 'audio' | 'sounds' | 'model' | 'file';
  lang: string;
  mime: string;
  data: Uint8Array;
}

export type DuplicateAction = 'replace' | 'skip' | 'copy';

export interface DuplicateQuestion {
  name: string;
  left: number;
  resolve: (answer: { action: DuplicateAction; all: boolean }) => void;
}

export interface ModelTexture {
  hash: string;
  name: string | null;
  found: boolean;
  inStore: boolean;
  placeholder: boolean;
}

export interface ModelResult {
  textures: ModelTexture[];
  stores: number;
  glb: ArrayBuffer;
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
  names = $state<NamesState>({ status: 'idle', count: 0, hashes: 0, progress: '', errors: [], custom: [] });
  toasts = $state<Toast[]>([]);
  ready = $state(false);
  mode = $state<'browse' | 'search'>('browse');
  dialog = $state<null | 'keys' | 'names' | 'about' | 'extract' | 'duplicate' | 'goto' | 'models'>(null);
  duplicate = $state.raw<DuplicateQuestion | null>(null);
  extractTarget = $state.raw<ExtractTarget | null>(null);
  // the menu (.gfx) that is open in its own window
  menu = $state.raw<TreeNode | null>(null);
  jumpTo = $state.raw<{ node: TreeNode; line: number; column: number; length: number; find?: { texts: string[]; nth: number }; code?: CodePlace; exact?: ExactPlace } | null>(null);

  readonly files = new Map<number, { blob: Blob; name: string }>();
  private client!: Client;
  private restarting: Promise<void> | undefined;
  // for a new worker, also when the browser can not save them
  private keyBytes: Uint8Array | null = null;
  private nextFile = 1;
  private namesPromise: Promise<void> | null = null;
  private toastId = 1;

  async init() {
    await loadWorkers();
    await this.startClient();
    const saved = await storage.getKey().catch(() => undefined);
    if (saved) {
      try {
        this.keys = await this.call<KeyInfo>('importKey', { bytes: saved });
        this.keyBytes = saved;
      } catch (e) {
        this.toast('error', `The saved key file could not be read: ${(e as Error).message}`);
      }
    }
    const fields = await storage.getFieldNames().catch(() => undefined);
    if (fields) await this.call('importFieldNames', { bytes: fields }).catch(() => undefined);
    this.names.custom = (await sources.files().catch(() => [])).map((c) => c.name);
    if (!this.namesWanted()) this.names.status = 'off';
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

  async call<T>(cmd: string, args: unknown = {}): Promise<T> {
    await this.restarting;
    const { client } = this;
    try {
      return await client.call<T>(cmd, args);
    } catch (e) {
      // one broken file should not take the others with it
      if (e instanceof FatalError && client === this.client) this.restarting = this.restart(e).catch((why) => this.toast('error', `The page has a problem, reload it: ${(why as Error).message}`));
      throw e;
    }
  }

  private async startClient() {
    this.client = new Client(startWorker('archive'));
    await this.client.call('init', { wasm: await wasmModule() });
  }

  // a new worker that knows the same as the one before
  private async restart(why: Error) {
    this.client.close(why);
    await this.startClient();
    if (this.keyBytes) await this.client.call('importKey', { bytes: this.keyBytes });
    const fields = await storage.getFieldNames().catch(() => undefined);
    if (fields) await this.client.call('importFieldNames', { bytes: fields }).catch(() => undefined);
    for (const [id, f] of this.files) void this.client.call('addFile', { id, ...f });
    forgetTexts();
    if (this.names.status === 'off') return;
    this.namesPromise = null;
    void this.ensureNames();
  }

  async loadExe(file: File) {
    try {
      this.keys = await this.call<KeyInfo>('loadExe', { blob: file });
      stopScripts();
      const saved = await this.saveKey();
      await storage.setFieldNames(new Uint8Array(await this.call<ArrayBuffer>('exportFieldNames'))).catch(() => undefined);
      this.toast('success', `Keys loaded from the game executable.${saved ? ' They are saved in this browser.' : ''}`);
      await this.retryFailed();
    } catch (e) {
      this.toast('error', `This file has no keys: ${(e as Error).message}`);
    }
  }

  async importKey(file: File) {
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      this.keys = await this.call<KeyInfo>('importKey', { bytes });
      stopScripts();
      const saved = await this.storeKey(bytes);
      this.toast('success', `Key file loaded.${saved ? ' It is saved in this browser.' : ''}`);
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

  private async saveKey(): Promise<boolean> {
    const b = await this.exportKeyBytes();
    return !!b && this.storeKey(b);
  }

  private async storeKey(bytes: Uint8Array): Promise<boolean> {
    this.keyBytes = bytes;
    try {
      await storage.setKey(bytes);
      return true;
    } catch {
      this.toast('info', 'The browser does not let this page save the keys, so you have to load them again next time.');
      return false;
    }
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

  private namesWanted(): boolean {
    return sources.all().some((x) => !x.kind && sources.enabled(x.id)) || this.names.custom.length > 0;
  }

  ensureNames(): Promise<void> {
    if (this.names.status === 'off') return Promise.resolve();
    this.namesPromise ??= this.loadNames().catch((e) => {
      this.names.status = 'error';
      this.names.error = (e as Error).message;
      this.toast('error', `The names could not be loaded, files show as hashes: ${(e as Error).message}`);
    });
    return this.namesPromise;
  }

  private async loadNames() {
    this.names.status = 'loading';
    this.names.errors = [];
    const jobs = sources
      .all()
      .filter((x) => !x.kind && sources.enabled(x.id))
      .flatMap((x) => x.urls.map((url) => ({ label: x.label, url, format: x.format })));
    let fetched = 0;
    const total = jobs.length;
    this.names.progress = `0 of ${total}`;
    const downloads = jobs.map((j) =>
      fetchSource(j.url).then(
        (data) => {
          this.names.progress = `${++fetched} of ${total}`;
          return data;
        },
        (e) => {
          this.names.progress = `${++fetched} of ${total}`;
          this.names.errors.push(`${j.label}: ${(e as Error).message}`);
          return null;
        },
      ),
    );
    await this.call('namesReset');
    const add = async (data: Uint8Array, format: Format) => {
      const text = await gunzipIfNeeded(data);
      for (const f of format === 9 ? detect(text) : [format]) await this.call('loadNameSource', { text, format: f });
    };
    for (let i = 0; i < jobs.length; i++) {
      const data = await downloads[i];
      if (data) await add(data, jobs[i].format).catch((e) => this.names.errors.push(`${jobs[i].label}: ${(e as Error).message}`));
    }
    for (const c of await sources.files()) await add(c.text, 9).catch((e) => this.names.errors.push(`${c.name}: ${(e as Error).message}`));
    const r = await this.call<{ names: number; hashes: number }>('namesFinish');
    this.names.count = r.names;
    this.names.hashes = r.hashes;
    this.names.progress = '';
    this.names.status = 'ready';
    if (this.names.errors.length) this.toast('error', `Some name sources could not be loaded: ${this.names.errors.join(', ')}`);
  }

  async reloadNames() {
    this.namesPromise = null;
    this.names.custom = (await sources.files()).map((c) => c.name);
    if (!this.namesWanted()) {
      await this.call('namesReset');
      await this.call('namesFinish');
      this.names.status = 'off';
      this.names.count = 0;
      this.names.hashes = 0;
    } else {
      this.names.status = 'idle';
      await this.ensureNames();
    }
    await this.relistAll();
  }

  private async relistAll() {
    const tops: TreeNode[] = [];
    for (const r of this.roots)
      walk(r, (n) => {
        if ((n.kind !== 'archive' && n.kind !== 'store') || n.row) return;
        if (n.children) tops.push(n);
        return false;
      });
    for (const n of tops) {
      n.children = null;
      n.info = undefined;
    }
    this.file = null;
    // only now all names are there, and script names go into the code
    stopScripts();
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

  private askDuplicate(name: string, left: number): Promise<{ action: DuplicateAction; all: boolean }> {
    return new Promise((resolve) => {
      this.duplicate = { name, left, resolve };
      this.dialog = 'duplicate';
    });
  }

  answerDuplicate(action: DuplicateAction, all: boolean) {
    const q = this.duplicate;
    this.duplicate = null;
    this.dialog = null;
    q?.resolve({ action, all });
  }

  closeDialog() {
    if (this.dialog === 'duplicate') this.answerDuplicate('skip', false);
    else this.dialog = null;
  }

  private copyName(name: string, taken: Set<string>): string {
    const dot = name.lastIndexOf('.');
    const [stem, ext] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, ''];
    for (let i = 2; ; i++) {
      const candidate = `${stem} (${i})${ext}`;
      if (!taken.has(candidate)) return candidate;
    }
  }

  async openFiles(list: File[], quiet = false) {
    if (!list.length) return;
    const exe = list.find((f) => EXE_NAMES.includes(f.name.toLowerCase()));
    if (exe && !this.keys) await this.loadExe(exe);
    const relOf = (f: File) => (f as File & { webkitRelativePath?: string }).webkitRelativePath || f.name;
    const items = list.filter((f) => !(f === exe && relOf(f) === f.name));
    const tops = [...new Set(items.map((f) => relOf(f).split('/').filter(Boolean)[0]))];
    const duplicates = tops.filter((t) => this.roots.some((r) => r.name === t));
    const skip = new Set<string>();
    const rename = new Map<string, string>();
    const replaced = new Map<string, number>();
    const places = this.roots.map((r) => r.name);
    let remembered: DuplicateAction | null = null;
    for (const [i, t] of duplicates.entries()) {
      let action: DuplicateAction | null = remembered;
      if (!action) {
        const answer = await this.askDuplicate(t, duplicates.length - i - 1);
        action = answer.action;
        if (answer.all) remembered = action;
      }
      if (action === 'skip') skip.add(t);
      else if (action === 'replace') {
        replaced.set(t, places.indexOf(t));
        for (const r of this.roots.filter((r) => r.name === t)) this.closeRoot(r);
      }
      else rename.set(t, this.copyName(t, new Set([...this.roots.map((r) => r.name), ...rename.values()])));
    }
    const folders = new Map<string, TreeNode>();
    const added: TreeNode[] = [];
    const roots = [...this.roots];
    for (const f of items) {
      const parts = relOf(f).split('/').filter(Boolean);
      if (skip.has(parts[0])) continue;
      const renamed = rename.get(parts[0]);
      if (renamed) parts[0] = renamed;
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
    }
    for (const n of added) computeSizes(n);
    for (const [name, at] of [...replaced].sort((a, b) => a[1] - b[1])) {
      const i = roots.findIndex((r) => r.name === name);
      if (i >= 0 && at >= 0) roots.splice(at, 0, ...roots.splice(i, 1));
    }
    this.roots = roots;
    const first = added.find((n) => n.kind !== 'file') ?? added[0];
    // before the reading, so that someone who starts a search in the meantime stays there
    this.mode = 'browse';
    if (first && !quiet) {
      if (first.kind === 'file') this.select(first);
      else await this.navigate(first);
    }
    this.touch();
  }

  private reading = new Map<TreeNode, Promise<void>>();

  load(n: TreeNode): Promise<void> {
    if (n.children || n.error || (n.kind !== 'archive' && n.kind !== 'store')) return Promise.resolve();
    let job = this.reading.get(n);
    if (!job) {
      job = this.readContainer(n).finally(() => this.reading.delete(n));
      this.reading.set(n, job);
    }
    return job;
  }

  private async readContainer(n: TreeNode) {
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
    if (this.file && !this.file.parent) this.file = null;
    const set = new Set(this.expanded);
    for (let c: TreeNode | null = n.parent; c; c = c.parent) set.add(c.id);
    this.expanded = set;
    this.mode = 'browse';
    await this.load(n);
  }

  select(n: TreeNode | null) {
    if (n && !n.parent) this.dir = null;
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
    csharp.closed(n);
    walk(n, (c) => {
      if (c.fileId && !c.row && (c.kind === 'archive' || c.kind === 'store')) {
        void this.call('removeFile', { id: c.fileId });
        this.files.delete(c.fileId);
      }
    });
    this.roots = this.roots.filter((r) => r !== n);
    if (this.isInside(this.dir, n)) this.dir = this.roots.find(isContainer) ?? null;
    if (this.isInside(this.file, n)) this.file = null;
    search.closed(n);
    closeMenus(n);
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

  textureRgba(n: TreeNode, t: number, slice: number, level: number) {
    if (n.kind === 'texture') return this.call<RgbaImage>('storeRgba', { file: n.fileId, t: n.storeTexture!.i, slice, level });
    return this.call<RgbaImage>('textureRgba', { ref: n.ref, entry: n.row![0], t, slice, level });
  }

  async textureDds(n: TreeNode, t: number): Promise<Uint8Array> {
    if (n.kind === 'texture') return this.read(n);
    return new Uint8Array(await this.call<ArrayBuffer>('textureDds', { ref: n.ref, entry: n.row![0], t }));
  }

  async videoOpen(n: TreeNode): Promise<VideoInfo> {
    if (n.disk) return this.call<VideoInfo>('videoOpen', { bytes: new Uint8Array(await n.disk.arrayBuffer()) });
    return this.call<VideoInfo>('videoOpen', { ref: n.ref, entry: n.row![0] });
  }

  videoFrameYuv(id: number, frame: number, limited = false) {
    return this.call<ArrayBuffer>('videoFrameYuv', { id, n: frame, limited });
  }

  videoAudio(id: number, track: number) {
    return this.call<ArrayBuffer>('videoAudio', { id, track });
  }

  videoClose(id: number) {
    return this.call<void>('videoClose', { id });
  }

  async model(n: TreeNode): Promise<ModelResult> {
    const buf = await this.call<ArrayBuffer>('modelGlb', { ref: n.ref, entry: n.row![0] });
    const len = new DataView(buf).getUint32(0, true);
    const head = JSON.parse(new TextDecoder().decode(new Uint8Array(buf, 4, len))) as Omit<ModelResult, 'glb'>;
    return { ...head, glb: buf.slice(4 + len) };
  }

  async view(n: TreeNode): Promise<ViewPart[]> {
    if (n.disk) return this.viewBytes(new Uint8Array(await n.disk.arrayBuffer()), n.name, true);
    return this.unpackParts(new Uint8Array(await this.call<ArrayBuffer>('view', { ref: n.ref, entry: n.row![0] })));
  }

  async sound(n: TreeNode, sound: number): Promise<ViewPart> {
    const buf = n.disk
      ? await this.call<ArrayBuffer>('soundBytes', { bytes: new Uint8Array(await n.disk.arrayBuffer()), sound })
      : await this.call<ArrayBuffer>('sound', { ref: n.ref, entry: n.row![0], sound });
    return this.unpackParts(new Uint8Array(buf))[0];
  }

  async viewBytes(bytes: Uint8Array, name: string, listSounds = false): Promise<ViewPart[]> {
    return this.unpackParts(new Uint8Array(await this.call<ArrayBuffer>('viewBytes', { bytes, name, listSounds })));
  }

  private unpackParts(buf: Uint8Array): ViewPart[] {
    const headLen = new DataView(buf.buffer).getUint32(0, true);
    const head = JSON.parse(new TextDecoder().decode(buf.subarray(4, 4 + headLen))) as (Omit<ViewPart, 'data'> & { len: number })[];
    let at = 4 + headLen;
    return head.map((p) => {
      const data = buf.subarray(at, at + p.len);
      at += p.len;
      return { label: p.label, kind: p.kind, lang: p.lang, mime: p.mime, data };
    });
  }

  async metaXml(n: TreeNode): Promise<string> {
    if (n.disk) return this.call<string>('bytesXml', { bytes: new Uint8Array(await n.disk.arrayBuffer()) });
    return this.call<string>('metaXml', { ref: n.ref, entry: n.row![0] });
  }

  metaMatches(n: TreeNode, pattern: RegExp) {
    return this.call<string[]>('metaMatches', { ref: n.ref, entry: n.row![0], pattern });
  }

  verify(n: TreeNode) {
    return this.call<{ ok: boolean; problems: string[]; notes: string[] }>('verify', { ref: n.ref });
  }

  async goTo(path: string): Promise<string | null> {
    const parts = path.trim().replace(/\\/g, '/').split('/').filter(Boolean);
    if (!parts.length) return 'Type or paste a path first.';
    let list = this.roots;
    let current: TreeNode | null = null;
    for (const [i, part] of parts.entries()) {
      const want = part.toLowerCase();
      const next: TreeNode | undefined = list.find((n) => n.name === part) ?? list.find((n) => n.name.toLowerCase() === want);
      if (!next) {
        const where = current ? current.name : 'the open files';
        return `"${part}" is not in ${where}.${i === 0 ? ' Open that file or folder first.' : ''}`;
      }
      current = next;
      if (i < parts.length - 1) {
        if (!isContainer(current)) return `"${current.name}" is a file, so it has no "${parts[i + 1]}" in it.`;
        if (!current.children) await this.load(current);
        if (current.error) return `"${current.name}" could not be opened: ${current.error}`;
        list = current.children ?? [];
      }
    }
    if (!current) return 'Nothing found.';
    if (isContainer(current)) await this.navigate(current);
    else {
      await this.openSearchResult(current, 0, 0, 0);
      if (isMenu(current.name)) this.menu = current;
    }
    this.mode = 'browse';
    this.touch();
    return null;
  }

  // a place in the code of a script: a position in the text, or the start of a function
  openAt(n: TreeNode, exact: ExactPlace) {
    if (n !== this.file) this.show(n);
    this.jumpTo = { node: n, line: 1, column: 1, length: 0, exact };
  }

  // back to what was open before
  restore({ dir, file, menu, mode }: { dir: TreeNode | null; file: TreeNode | null; menu: TreeNode | null; mode: 'browse' | 'search' }) {
    this.jumpTo = null;
    if (file) this.show(file);
    else this.file = null;
    if (dir) void this.navigate(dir);
    else this.dir = null;
    this.file = file;
    this.menu = menu;
    this.mode = mode;
  }

  private show(n: TreeNode) {
    if (n.parent) {
      this.dir = n.parent;
      const set = new Set(this.expanded);
      for (let c: TreeNode | null = n.parent; c; c = c.parent) set.add(c.id);
      this.expanded = set;
    } else this.dir = null;
    this.file = n;
  }

  async namesOf(hashes: HashKey[]): Promise<string[]> {
    return Object.values(await this.call<Record<string, string>>('hashNames', { list: hashes }));
  }

  // a hash that has a known name shows as that name, and on another line than the search saw it
  async openSearchResult(n: TreeNode, line: number, column: number, length: number, hash = '', nth = 0, code?: CodePlace) {
    const h = hashText(hash || code?.text || '');
    const names = h ? await this.namesOf(keysOf(h)) : [];
    this.show(n);
    this.jumpTo = line > 0 ? { node: n, line, column, length, code, find: hash || code ? { texts: [hash || code!.text, ...names], nth } : undefined } : null;
  }
}

export const app = new App();

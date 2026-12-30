import { app } from './app.svelte';
import { patterns, type Matcher } from './glob';
import { joaat, name64 } from './hash';
import { buildRegex, hashIn } from './match';
import { nativeNames } from './nativelists';
import { isScript } from './scripts.svelte';
import { startWorker, wasmModule } from './workers';
import { isContainer, pathOf, type ExtractTarget, type TreeNode } from './tree';
import type { ArchiveRef, ScriptQuery, SearchHit, SearchQuery, SearchTask } from './types';

export interface SearchOptions {
  text: string;
  mode: 'names' | 'contents';
  regex: boolean;
  matchCase: boolean;
  recursive: boolean;
  nested: boolean;
  include: string;
  exclude: string;
  maxSizeMB: number;
}

export interface ResultRow {
  node: TreeNode;
  path: string;
  hit?: SearchHit;
}

const MAX_SHOWN = 20_000;
const MAX_THREADS = 16;
const MEMORY = 256 * 1024 * 1024;
const BATCH = 16 * 1024 * 1024;
const WORKER_MEMORY = 128 * 1024 * 1024;

class Search {
  options = $state<SearchOptions>({
    text: '',
    mode: 'contents',
    regex: false,
    matchCase: false,
    recursive: true,
    nested: true,
    include: '',
    exclude: '',
    maxSizeMB: 64,
  });
  start = $state.raw<TreeNode | null>(null);
  running = $state(false);
  phase = $state('');
  results = $state.raw<ResultRow[]>([]);
  found = $state(0);
  total = $state(0);
  done = $state(0);
  bytes = $state(0);
  failed = $state(0);
  matches = $state(0);
  started = $state(0);
  elapsed = $state(0);
  error = $state('');

  // files where only the bytes of a hash are the same
  raw = $state.raw<ResultRow[]>([]);

  private all: ResultRow[] = [];
  private exclude: Matcher = patterns('');
  private workers = new Set<Worker>();
  private cancelled = false;
  private timer = 0;

  async run() {
    this.cancel();
    this.cancelled = false;
    this.error = '';
    const o = $state.snapshot(this.options);
    const filtered = !patterns(o.include).empty || !patterns(o.exclude).empty;
    if (!o.text && !(o.mode === 'names' && filtered)) {
      this.error = filtered ? 'Type something to search for, or choose "In file names" to list every file that your filters let through.' : 'Type something to search for.';
      return;
    }
    let query: SearchQuery;
    try {
      query = { text: o.text, regex: o.regex, matchCase: o.matchCase, maxMatchesPerFile: 50 };
      buildRegex(query);
    } catch (e) {
      this.error = `This is not a valid regular expression: ${(e as Error).message}`;
      return;
    }
    const roots = this.start ? [this.start] : app.roots;
    if (!roots.length) {
      this.error = 'Open an archive or a folder first.';
      return;
    }
    this.running = true;
    this.results = [];
    this.raw = [];
    this.all = [];
    this.exclude = patterns(o.exclude);
    this.found = this.total = this.done = this.bytes = this.failed = this.matches = 0;
    this.started = performance.now();
    this.timer = window.setInterval(() => (this.elapsed = performance.now() - this.started), 250);
    try {
      this.phase = 'Collecting files';
      const files = await this.collect(roots, o);
      if (this.cancelled) return;
      if (o.mode === 'names') this.searchNames(files, query);
      else await this.searchContents(files, query);
    } catch (e) {
      this.error = (e as Error).message;
    } finally {
      this.finish();
    }
  }

  private pathIn(n: TreeNode): string {
    return pathOf(n, this.start?.parent ?? null);
  }

  // paths are only made where they are needed: there can be more than a million files
  private async collect(roots: TreeNode[], o: SearchOptions): Promise<TreeNode[]> {
    const include = patterns(o.include);
    const exclude = patterns(o.exclude);
    const out: TreeNode[] = [];
    const free = include.empty && exclude.empty;
    const maxSize = o.maxSizeMB > 0 ? o.maxSizeMB * 1024 * 1024 : Infinity;
    const visit = async (n: TreeNode, base: TreeNode, depth: number) => {
      if (this.cancelled) return;
      if (n.kind === 'archive' || n.kind === 'store') {
        const top = n === base;
        if (!top && n.row && !o.nested) {
          const path = free ? '' : this.pathIn(n);
          if (o.mode === 'names' && (free || ((include.empty || include.test(path)) && !exclude.test(path)))) out.push(n);
          return;
        }
        if (!n.children) {
          this.phase = `Opening ${n.name}`;
          await app.load(n);
        }
      }
      if (isContainer(n)) {
        const path = free ? '' : this.pathIn(n);
        if (n !== base && !exclude.empty && exclude.test(path)) return;
        if (o.mode === 'names' && n !== base && (include.empty || include.test(path))) out.push(n);
        if (depth > 0 && !o.recursive) return;
        for (const c of n.children ?? []) await visit(c, base, depth + 1);
        return;
      }
      const path = free ? '' : this.pathIn(n);
      if (!include.empty && !include.test(path)) return;
      if (!exclude.empty && exclude.test(path)) return;
      if (o.mode === 'contents' && (n.size > maxSize || n.kind === 'texture')) return;
      out.push(n);
    };
    for (const r of roots) await visit(r, r, 0);
    return out;
  }

  private searchNames(files: TreeNode[], query: SearchQuery) {
    const re = buildRegex(query);
    const text = query.text.toLowerCase();
    for (const node of files) {
      re.lastIndex = 0;
      const path = this.pathIn(node);
      if (re.test(path) || node.row?.[2].includes(text)) this.all.push({ node, path });
    }
    this.total = this.done = files.length;
    this.results = this.all.slice(0, MAX_SHOWN);
    this.found = this.matches = this.all.length;
  }

  // the code of scripts is scrambled, and natives are only an address there
  private async scriptQuery(q: SearchQuery, needed: boolean): Promise<ScriptQuery> {
    const text = q.text.trim();
    const hash = hashIn(q);
    const name = /^(?:(?:joaat|murmur64|Hash|Hash64)\(")?([\w@.:-]{3,})(?:"\))?$/.exec(text)?.[1];
    // scripts have models by the long hash, and most other things by the short one
    const hashes = hash?.size === 4 ? hash.values.map(Number) : name && !hash && !q.regex ? [joaat(name)] : [];
    const hashes64 = hash?.size === 8 ? hash.values.map(String) : name && !hash && !q.regex ? [String(name64(name))] : [];
    const out: ScriptQuery = { hashes, hashes64, natives: [], text: q.regex ? '' : q.matchCase ? text : text.toLowerCase(), exact: q.matchCase, table: '' };
    if (!needed) return out;
    this.phase = 'Loading the names of natives';
    const all = await nativeNames('c');
    const re = buildRegex({ ...q, text });
    const fits = (name: string) => {
      re.lastIndex = 0;
      return re.test(name);
    };
    for (const n of all.all()) {
      if (!n.at) continue;
      const name = n.space ? `${n.space}::${n.name}` : n.name;
      // the C# code can have the name of another list
      if (text.length > 2 && (fits(name) || n.all.some((x) => fits(x.name)))) out.natives.push(n.at);
      out.table += `${n.at.toString(16)}\t${name}\n`;
    }
    this.phase = 'Searching';
    return out;
  }

  private async searchContents(files: TreeNode[], query: SearchQuery) {
    this.total = files.length;
    // files of one archive stay together, in the order they have on the disk
    const groups = new Map<ArchiveRef | null, TreeNode[]>();
    for (const n of files) {
      if (!n.disk && !(n.row && n.kind === 'file')) {
        this.done++;
        continue;
      }
      const key = n.disk ? null : n.ref!;
      const list = groups.get(key);
      if (list) list.push(n);
      else groups.set(key, [n]);
    }
    const tasks: TreeNode[] = [];
    for (const [ref, list] of groups) {
      if (ref) list.sort((a, b) => a.row![6] - b.row![6]);
      for (const n of list) tasks.push(n);
    }
    if (!tasks.length || this.cancelled) return;

    const found = this.all;
    let pending = false;
    const show = () => {
      this.found = found.length;
      if (this.results.length < MAX_SHOWN) this.results = found.slice(0, MAX_SHOWN);
    };
    const raw: ResultRow[] = [];
    const add = (node: TreeNode, hit: SearchHit) => {
      if (hit.raw) return void raw.push({ node, path: this.pathIn(node), hit });
      // previews of results that are not shown would only take up memory
      found.push({ node, path: this.pathIn(node), hit: found.length < MAX_SHOWN ? hit : undefined });
      this.matches += hit.matches.length;
      if (pending) return;
      pending = true;
      requestAnimationFrame(() => {
        pending = false;
        if (this.all === found) show();
      });
    };

    this.phase = 'Searching';
    const [key, wasm] = await Promise.all([app.exportKeyBytes(), wasmModule()]);
    const forScripts = await this.scriptQuery(query, tasks.some(isScript));
    if (this.cancelled) return;
    const used = new Set([...groups.keys()].map((r) => r?.file));
    const fileList = [...app.files].filter(([id]) => used.has(id)).map(([id, f]) => ({ id, blob: f.blob, name: f.name }));
    const threads = Math.max(1, Math.min((navigator.hardwareConcurrency || 5) - 1, MAX_THREADS, Math.ceil(tasks.length / 4)));

    let next = 0;
    let busy = 0;
    // a file has to be unpacked as a whole, so big ones wait until there is room
    const takeBatch = (): { tasks: SearchTask[]; size: number } | 'wait' | null => {
      if (this.cancelled || next >= tasks.length) return null;
      if (busy > 0 && busy + tasks[next].size > MEMORY) return 'wait';
      const batch: SearchTask[] = [];
      let size = 0;
      while (next < tasks.length && batch.length < 24 && (!batch.length || size + tasks[next].size < BATCH)) {
        const n = tasks[next];
        batch.push(n.disk ? { id: next, entry: 0, file: n.disk } : { id: next, ref: n.ref!, entry: n.row![0], isScript: isScript(n) });
        size += n.size;
        next++;
      }
      busy += size;
      return { tasks: batch, size };
    };

    await new Promise<void>((resolve) => {
      this.onCancel = () => resolve();
      let alive = threads;
      let waiting: (() => void)[] = [];
      const start = () => {
        const w = startWorker('search');
        this.workers.add(w);
        let size = 0;
        const stop = () => {
          w.terminate();
          this.workers.delete(w);
        };
        const release = () => {
          busy -= size;
          size = 0;
          const list = waiting;
          waiting = [];
          for (const f of list) f();
        };
        const feed = () => {
          const batch = takeBatch();
          if (batch === 'wait') return void waiting.push(feed);
          if (batch) {
            size = batch.size;
            w.postMessage({ type: 'batch', tasks: batch.tasks });
            return;
          }
          stop();
          if (--alive === 0) resolve();
        };
        w.onmessage = (e: MessageEvent) => {
          const m = e.data;
          if (m.type === 'ready') feed();
          else if (m.type === 'hit') add(tasks[m.hit.task], m.hit);
          else if (m.type === 'batchDone') {
            this.done += m.count;
            this.bytes += m.bytes;
            this.failed += m.failed;
            release();
            // WebAssembly never gives memory back, so a thread that had a big file makes place for a new one
            if (m.memory > WORKER_MEMORY && next < tasks.length) {
              stop();
              start();
            } else feed();
          }
        };
        w.onerror = (e) => {
          this.error = e.message || 'A search worker stopped.';
          stop();
          release();
          if (--alive === 0) resolve();
        };
        w.postMessage({ type: 'init', wasm, key: key?.buffer ?? null, files: fileList, query, scripts: forScripts });
      };
      for (let i = 0; i < threads; i++) start();
    });
    show();
    this.raw = raw;
  }

  // a found folder or archive with found files in it stands for those files, not for everything in it
  target(): ExtractTarget {
    const partly = new Set<TreeNode>();
    for (const r of this.all) {
      if (isContainer(r.node)) continue;
      for (let c = r.node.parent; c && !partly.has(c); c = c.parent) partly.add(c);
    }
    const { exclude } = this;
    return {
      name: 'search_results',
      label: 'the search results',
      items: this.all.filter((r) => !partly.has(r.node)).map((r) => ({ node: r.node, path: r.path })),
      skip: exclude.empty ? undefined : (path) => exclude.test(path),
    };
  }

  showRaw() {
    this.all.push(...this.raw);
    this.matches += this.raw.length;
    this.raw = [];
    this.found = this.all.length;
    this.results = this.all.slice(0, MAX_SHOWN);
  }

  private onCancel: (() => void) | null = null;

  cancel() {
    if (!this.running) return;
    this.cancelled = true;
    for (const w of this.workers) w.terminate();
    this.workers.clear();
    this.onCancel?.();
    this.onCancel = null;
  }

  private finish() {
    for (const w of this.workers) w.terminate();
    this.workers.clear();
    this.onCancel = null;
    clearInterval(this.timer);
    this.elapsed = performance.now() - this.started;
    this.running = false;
    this.phase = this.cancelled ? 'Stopped' : 'Done';
  }
}

export const search = new Search();

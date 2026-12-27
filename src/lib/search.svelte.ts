import { app, WASM_URL } from './app.svelte';
import { patterns } from './glob';
import { buildRegex, findMatches } from './match';
import { isContainer, pathOf, type TreeNode } from './tree';
import type { SearchHit, SearchQuery, SearchTask } from './types';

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

const MAX_RESULTS = 20_000;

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
  total = $state(0);
  done = $state(0);
  bytes = $state(0);
  failed = $state(0);
  matches = $state(0);
  started = $state(0);
  elapsed = $state(0);
  truncated = $state(false);
  error = $state('');

  private workers: Worker[] = [];
  private cancelled = false;
  private timer = 0;

  async run() {
    this.cancel();
    this.cancelled = false;
    this.error = '';
    const o = $state.snapshot(this.options);
    if (!o.text) {
      this.error = 'Type something to search for.';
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
    this.total = this.done = this.bytes = this.failed = this.matches = 0;
    this.truncated = false;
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

  private async collect(roots: TreeNode[], o: SearchOptions): Promise<ResultRow[]> {
    const include = patterns(o.include);
    const exclude = patterns(o.exclude);
    const out: ResultRow[] = [];
    const maxSize = o.maxSizeMB > 0 ? o.maxSizeMB * 1024 * 1024 : Infinity;
    const visit = async (n: TreeNode, base: TreeNode, depth: number) => {
      if (this.cancelled) return;
      if (n.kind === 'archive' || n.kind === 'store') {
        const top = n === base;
        if (!top && n.row && !o.nested) {
          if (o.mode === 'names') out.push({ node: n, path: pathOf(n, base.parent) });
          return;
        }
        if (!n.children) {
          this.phase = `Opening ${n.name}`;
          await app.load(n);
        }
      }
      if (isContainer(n)) {
        const path = pathOf(n, base.parent);
        if (n !== base && !exclude.empty && exclude.test(path)) return;
        if (o.mode === 'names' && n !== base && (include.empty || include.test(path))) out.push({ node: n, path });
        if (depth > 0 && !o.recursive) return;
        for (const c of n.children ?? []) await visit(c, base, depth + 1);
        return;
      }
      const path = pathOf(n, base.parent);
      if (!include.empty && !include.test(path)) return;
      if (!exclude.empty && exclude.test(path)) return;
      if (o.mode === 'contents' && (n.size > maxSize || n.kind === 'texture')) return;
      out.push({ node: n, path });
    };
    for (const r of roots) await visit(r, r, 0);
    return out;
  }

  private searchNames(files: ResultRow[], query: SearchQuery) {
    const re = buildRegex(query);
    const found: ResultRow[] = [];
    for (const f of files) {
      re.lastIndex = 0;
      const hit = re.test(f.path) || (f.node.row ? f.node.row[2].includes(query.text.toLowerCase()) : false);
      if (hit) found.push(f);
      if (found.length >= MAX_RESULTS) {
        this.truncated = true;
        break;
      }
    }
    this.total = this.done = files.length;
    this.results = found;
    this.matches = found.length;
  }

  private async searchContents(files: ResultRow[], query: SearchQuery) {
    this.total = files.length;
    const tasks: SearchTask[] = [];
    const disk: ResultRow[] = [];
    files.forEach((f, id) => {
      if (f.node.disk) disk.push(f);
      else if (f.node.row && f.node.kind === 'file') tasks.push({ id, ref: f.node.ref!, entry: f.node.row[0], path: f.path });
      else this.done++;
    });
    const found: ResultRow[] = [];
    let pending = false;
    const flush = () => {
      if (pending) return;
      pending = true;
      requestAnimationFrame(() => {
        pending = false;
        this.results = found.slice();
      });
    };
    const add = (row: ResultRow, hit: SearchHit) => {
      if (found.length >= MAX_RESULTS) {
        this.truncated = true;
        return;
      }
      found.push({ ...row, hit });
      this.matches += hit.matches.length;
      flush();
    };
    const re = buildRegex(query);
    for (const f of disk) {
      if (this.cancelled) return;
      const b = new Uint8Array(await f.node.disk!.arrayBuffer());
      this.bytes += b.length;
      const { matches, more } = findMatches(b, re, query.maxMatchesPerFile);
      if (matches.length) add(f, { task: -1, path: f.path, matches, more });
      this.done++;
    }
    if (!tasks.length || this.cancelled) return;
    this.phase = 'Searching';
    const key = await app.exportKeyBytes();
    const used = new Set(tasks.map((t) => t.ref.file));
    const fileList = [...app.files].filter(([id]) => used.has(id)).map(([id, f]) => ({ id, blob: f.blob, name: f.name }));
    const n = Math.max(1, Math.min(navigator.hardwareConcurrency ? navigator.hardwareConcurrency - 1 : 4, 8, Math.ceil(tasks.length / 8)));
    tasks.sort((a, b) => a.ref.file - b.ref.file || a.ref.chain.join('/').localeCompare(b.ref.chain.join('/')) || a.entry - b.entry);
    let next = 0;
    const takeBatch = () => {
      const batch: SearchTask[] = [];
      let size = 0;
      while (next < tasks.length && batch.length < 24 && size < 48 << 20) {
        const t = tasks[next++];
        batch.push(t);
        size += files[t.id].node.size;
      }
      return batch;
    };
    await new Promise<void>((resolve) => {
      let alive = n;
      const done = () => {
        if (--alive === 0) resolve();
      };
      for (let i = 0; i < n; i++) {
        const w = new Worker(new URL('../workers/search.worker.ts', import.meta.url), { type: 'module' });
        this.workers.push(w);
        const feed = () => {
          const batch = this.cancelled ? [] : takeBatch();
          if (!batch.length) {
            w.terminate();
            done();
            return;
          }
          w.postMessage({ type: 'batch', tasks: batch });
        };
        w.onmessage = (e: MessageEvent) => {
          const m = e.data;
          if (m.type === 'ready') feed();
          else if (m.type === 'hit') add(files[m.hit.task], m.hit);
          else if (m.type === 'batchDone') {
            this.done += m.count;
            this.bytes += m.bytes;
            this.failed += m.failed;
            feed();
          }
        };
        w.onerror = (e) => {
          this.error = e.message || 'A search worker stopped.';
          w.terminate();
          done();
        };
        w.postMessage({ type: 'init', wasm: WASM_URL, key: key?.buffer ?? null, files: fileList, query });
      }
      this.onCancel = () => resolve();
    });
    this.results = found.slice();
  }

  private onCancel: (() => void) | null = null;

  cancel() {
    if (!this.running) return;
    this.cancelled = true;
    for (const w of this.workers) w.terminate();
    this.workers = [];
    this.onCancel?.();
    this.onCancel = null;
  }

  private finish() {
    for (const w of this.workers) w.terminate();
    this.workers = [];
    this.onCancel = null;
    clearInterval(this.timer);
    this.elapsed = performance.now() - this.started;
    this.running = false;
    this.phase = this.cancelled ? 'Stopped' : 'Done';
  }
}

export const search = new Search();

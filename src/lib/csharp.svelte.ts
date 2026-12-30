import { app } from './app.svelte';
import type { HashKey } from './hash';
import type { CsStats } from './csengine';
import type { CsList, CsWritten, Gathered } from './csreader';
import { OWN_NOTES } from './cswords';
import { savedWork, sharedKey } from './csshared';
import { count } from './format';
import { gameTexts } from './gametexts';
import { scriptLists } from './namesources';
import { forgetNatives } from './nativelists';
import { Client, FatalError } from './rpc';
import { scriptNode, scripts } from './scripts.svelte';
import type { TreeNode } from './tree';
import { entryName } from './tree';
import { refKey, type ArchiveRef, type EntryRow } from './types';
import { csharpModule, startWorker, wasmModule } from './workers';

const SCRIPT = 89;
const LARGE = 3 << 20;
// the memory of WebAssembly never becomes smaller, so after a very large script a new worker is better
const MOST_MEMORY = 2 * 2 ** 30;
// finished code, so that the way back from a link is fast
const MOST_KEPT = 200 << 20;
const MOST_MEMORY_ALL = 2.5 * 2 ** 30;

// the work on the shared scripts takes about 2 GB for a short time, and only some browsers tell how much there is
const memory = (globalThis.navigator as { deviceMemory?: number } | undefined)?.deviceMemory;
const ASK = memory !== undefined && memory < 8;

// what happens with the better version of the code that is open: `ask` waits for the user, `made` for a click to show it
export type Better = '' | 'ask' | 'working' | 'adding' | 'made' | 'failed';

export interface CsCode {
  data: Uint8Array;
  // what the words in the code mean, one sentence each
  about: string[];
  notices: string[];
  // the entry of other scripts, and of the scripts that have a type, by their names in this code
  modules: Map<string, number>;
  types: Map<string, number>;
  better: boolean;
}

interface Init {
  wasm: WebAssembly.Module;
  csharp: WebAssembly.Module;
  key: Uint8Array | null;
  archive: { file: { id: number; blob: Blob; name: string }; ref: ArchiveRef; scripts: [entry: number, hash: string][] } | null;
  lists: CsList[];
}

// the slow work on the scripts that many others use, in a worker of its own
interface Job {
  key: string;
  node: TreeNode;
  client: Client;
}

// the work on the shared scripts of each archive, which several exports next to each other can use
export type Libraries = Map<string, Promise<Uint8Array | null>>;

// `all` connects all scripts of an archive at once, for the quick version of many
type Mode = 'page' | 'quick' | 'all' | Libraries;

interface Session {
  key: string;
  init: Init | null;
  // where the shared work is saved
  place: string | null;
  // the shared work is in the worker
  kept: boolean;
  node: TreeNode;
  client: Client;
  notices: string[];
  natives: boolean;
  ready: Promise<void>;
  // a large script takes long, and then a new worker is faster than to wait for this one
  slow: boolean;
  last: Promise<unknown>;
}

function sentences(about: string): string[] {
  const text = about.replace(/^\/\/ ?/gm, '').replace(/\s*\n\s*/g, ' ');
  const at = text.indexOf('words: ');
  return at < 0 ? [] : [...OWN_NOTES, ...text.slice(at + 7).trim().replace(/\.$/, '').split('; ')];
}

export class CSharp {
  status = $state('');
  version = $state(0);
  better = $state<Better>('');
  private session: Session | null = null;
  private turn = 0;
  // the turn whose code is on the screen
  private shown = 0;
  private newest: CsCode | null = null;
  private current: TreeNode | null = null;
  private waiting: { node: TreeNode; code: CsCode } | null = null;
  private job: Job | null = null;
  // archives where the slow work failed, was stopped, or has nothing to do
  private failed = new Set<string>();
  private stopped = new Set<string>();
  private none = new Set<string>();
  private kept = new Map<number, CsCode>();

  constructor(private mode: Mode = 'page') {}

  private get all(): boolean {
    return this.mode === 'all';
  }

  // null when another script was asked for in the meantime
  async code(n: TreeNode): Promise<CsCode | null> {
    const my = ++this.turn;
    this.waiting = null;
    this.better = this.job ? 'working' : '';
    const known = this.kept.get(n.id);
    if (known) {
      this.status = '';
      this.keep(n, known);
      this.shown = my;
      if (!known.better) this.offer(n);
      return known;
    }
    if (this.session?.slow) this.drop(this.session, new Error('Another script was opened.'));
    const s = this.open(n);
    const say = (text: string) => {
      if (my === this.turn) this.status = text;
    };
    try {
      say('Loading the C# decompiler and its lists');
      await s.ready;
      await s.last.catch(() => undefined);
      if (my !== this.turn) return null;
      const work = this.write(s, n, say);
      s.last = work;
      const code = await work;
      if (my !== this.turn) return null;
      this.keep(n, code);
      this.shown = my;
      if (!code.better) this.offer(n);
      return code;
    } catch (e) {
      if (e instanceof FatalError) this.drop(s, e);
      if (my !== this.turn) return null;
      if (e instanceof FatalError) throw new Error(`The decompiler can not write this script as C#. The other tabs still work. (${e.message})`);
      throw e;
    } finally {
      if (my === this.turn) this.status = '';
    }
  }

  private offer(n: TreeNode) {
    if (this.job || n.disk || this.all) return;
    const key = this.keyOf(n);
    if (this.none.has(key)) return;
    if (this.failed.has(key)) this.better = 'failed';
    else if (ASK || this.stopped.has(key)) this.better = 'ask';
    else void this.improve(n);
  }

  makeBetter(n: TreeNode) {
    if (!this.job) void this.improve(n);
  }

  stopBetter() {
    if (this.job) this.stopped.add(this.job.key);
    this.endJob();
    this.better = 'ask';
  }

  // the text is never replaced while someone reads it, so the page asks for the better version
  showBetter(): CsCode | null {
    const { waiting } = this;
    this.waiting = null;
    this.better = '';
    if (waiting) this.keep(waiting.node, waiting.code);
    return waiting?.code ?? null;
  }

  private endJob() {
    this.job?.client.close(new Error('The work on the shared scripts was stopped.'));
    this.job = null;
  }

  private startJob(s: Session, n: TreeNode): Job {
    const job: Job = { key: s.key, node: n, client: new Client(startWorker('csharp')) };
    job.client.worker.addEventListener('error', (e) => job.client.close(new Error(e.message || 'The worker stopped.')));
    this.job = job;
    return job;
  }

  // null when no script is used by many others
  private async makeLibrary(s: Session, { client }: Job): Promise<Uint8Array | null> {
    await client.call('init', s.init);
    const data = await client.call<Uint8Array | null>('library');
    // its memory is needed for the next steps
    client.close(new Error('The work on the shared scripts is done.'));
    if (data && s.place) await savedWork.write(s.place, data);
    return data;
  }

  private async improve(n: TreeNode) {
    const s = this.open(n);
    const job = this.startJob(s, n);
    this.better = 'working';
    try {
      await s.ready;
      const data = await this.makeLibrary(s, job);
      if (!data) this.none.add(job.key);
      const code = data && this.job === job ? await this.useLibrary(job, data) : null;
      if (this.job !== job) return;
      this.waiting = code;
      this.better = code ? 'made' : '';
      this.endJob();
    } catch (e) {
      // stopped by the user or because the archive was closed
      if (this.job !== job) return;
      console.warn('C# decompiler: no better version', e);
      this.endJob();
      this.failed.add(job.key);
      this.better = 'failed';
    }
  }

  // gives the better version of the open script, or null when another one is being opened, which then gets it by itself
  private async useLibrary(job: Job, data: Uint8Array): Promise<{ node: TreeNode; code: CsCode } | null> {
    for (const [id, x] of [...this.kept]) if (!x.better) this.kept.delete(id);
    const mine = (n: TreeNode | null) => (n && this.keyOf(n) === job.key ? n : null);
    const from = mine(this.current);
    const s = this.session?.key === job.key ? this.session : from && !this.session ? this.open(from) : null;
    if (!s) return null;
    const loaded = Promise.all([s.ready, s.last.catch(() => undefined)]).then(() => (s.kept ? undefined : this.load(s, data)));
    s.last = loaded;
    await loaded;
    const node = mine(this.current);
    const my = this.turn;
    if (!node || !s.kept || this.shown !== my || this.newest?.better) return null;
    this.better = 'adding';
    const work = this.write(s, node, () => undefined);
    s.last = work;
    try {
      const code = await work;
      return my === this.turn && code.better ? { node, code } : null;
    } catch (e) {
      if (e instanceof FatalError) this.drop(s, e);
      if (my !== this.turn) return null;
      throw e;
    }
  }

  private async load(s: Session, data: Uint8Array) {
    try {
      await s.client.call('keep', { data });
      s.kept = true;
    } catch (e) {
      if (e instanceof FatalError || this.session !== s) throw e;
      console.warn('C# decompiler: saved work', e);
      if (s.place) await savedWork.forget(s.place);
    }
  }

  // every script counts here, where code() only cares about the newest
  async export(n: TreeNode, again = true): Promise<{ data: Uint8Array; notice: string; better: boolean }> {
    const s = this.open(n);
    try {
      await s.ready;
      if (this.mode instanceof Map && !s.kept && !n.disk) await this.shareLibrary(s, n, this.mode);
      const { data, better } = await this.write(s, n, (text) => (this.status = text));
      return { data, notice: s.notices.join(' '), better };
    } catch (e) {
      if (!(e instanceof FatalError)) throw e;
      this.drop(s, e);
      // after many scripts the memory can be full, and a new worker starts empty
      if (again && this.mode instanceof Map) return this.export(n, false);
      throw e;
    }
  }

  // without the shared work, the quick version is still possible
  private async shareLibrary(s: Session, n: TreeNode, libraries: Libraries) {
    this.status = 'Working on the shared scripts. This takes a minute or two, one time for each archive';
    let data = libraries.get(s.key);
    if (!data) {
      const job = this.startJob(s, n);
      data = this.makeLibrary(s, job).finally(() => this.job === job && this.endJob());
      libraries.set(s.key, data);
    }
    const library = await data.catch((e) => {
      console.warn('C# decompiler: no better version', e);
      return null;
    });
    if (library && this.session === s) await this.load(s, library);
  }

  knows(name: string): boolean {
    return !!this.newest?.modules.has(name);
  }

  isType(name: string): boolean {
    return !!this.newest?.types.has(name);
  }

  named(from: TreeNode, name: string): TreeNode | null {
    const entry = this.newest?.modules.get(name);
    return entry === undefined ? null : scriptNode(from, entry);
  }

  withType(from: TreeNode, name: string): TreeNode | null {
    const entry = this.newest?.types.get(name);
    return entry === undefined ? null : scriptNode(from, entry);
  }

  stop() {
    this.turn++;
    this.status = '';
    this.newest = null;
    this.current = null;
    this.waiting = null;
    this.better = '';
    this.endJob();
    this.kept.clear();
    if (this.session) this.drop(this.session, new Error('The C# decompiler was stopped.'));
    this.version++;
  }

  closed(root: TreeNode) {
    if (this.kept.size || this.job || (this.session && app.isInside(this.session.node, root))) this.stop();
  }

  private keep(n: TreeNode, code: CsCode) {
    this.newest = code;
    this.current = n;
    this.kept.delete(n.id);
    this.kept.set(n.id, code);
    let size = 0;
    for (const [id, x] of [...this.kept].reverse()) if ((size += x.data.length) > MOST_KEPT) this.kept.delete(id);
  }

  private drop(s: Session, why: Error) {
    s.client.close(why);
    if (this.session === s) this.session = null;
  }

  private keyOf(n: TreeNode): string {
    return n.disk ? `disk:${n.id}` : refKey(n.ref!);
  }

  private open(n: TreeNode): Session {
    const key = this.keyOf(n);
    if (this.session?.key === key) return this.session;
    if (this.session) this.drop(this.session, new Error('Another script was opened.'));
    const client = new Client(startWorker('csharp'));
    const s: Session = { key, node: n, init: null, place: null, kept: false, client, notices: [], natives: true, ready: Promise.resolve(), slow: false, last: Promise.resolve() };
    client.worker.addEventListener('error', (e) => this.drop(s, new Error(e.message || 'The C# decompiler stopped.')));
    s.ready = this.prepare(s, n).catch((e) => {
      this.drop(s, e as Error);
      throw e;
    });
    s.ready.catch(() => undefined);
    this.session = s;
    return s;
  }

  // the decompiler only uses a word when both hashes of a program are of that word
  private words(rows: EntryRow[]) {
    const words = rows.map((r) => r[1] ?? '').filter((x) => /^[a-z]\w*$/i.test(x));
    return words.length ? [{ label: 'the names of the scripts', file: 'names of the scripts', kind: 'csharp', bytes: new TextEncoder().encode(words.join('\n')) }] : [];
  }

  private async prepare(s: Session, n: TreeNode) {
    const rows = n.disk ? [] : (await app.call<{ rows: EntryRow[] }>('list', { ref: n.ref })).rows;
    const own = n.disk ? -1 : n.row![0];
    const all = rows.filter((r) => (r[4] === SCRIPT && !r[14]) || r[0] === own);
    const [wasm, csharp, key, lists] = await Promise.all([wasmModule(), csharpModule(), app.exportKeyBytes(), scriptLists('csharp', 'types', 'natives', 'labels')]);
    const init: Init = {
      wasm,
      csharp,
      key,
      archive: n.disk ? null : { file: { id: n.ref!.file, ...app.files.get(n.ref!.file)! }, ref: n.ref!, scripts: all.map((r) => [r[0], r[2]]) },
      lists: [...lists.filter((x) => x.bytes), ...this.words(all)] as CsList[],
    };
    s.init = init;
    const refused = await s.client.call<string[]>('init', init);
    const problems = new Set([...lists.filter((x) => x.problem).map((x) => `the list "${x.label}" ${x.problem}`), ...refused.map((x) => `the list "${x}" could not be read`)]);
    if (problems.size) s.notices.push(`Some names are missing, because ${[...problems].join(' and ')}.`);
    s.natives = ['csharp', 'natives'].every((kind) => lists.some((x) => x.kind === kind));
    if (!s.natives) s.notices.push('Natives have no names, because a list for them is switched off in the Names window.');
    if (n.disk) return;
    if (!this.all) {
      s.place = await sharedKey(init.lists, all.map((r) => [r[2], r[8]]));
      const saved = this.mode !== 'quick' && s.place && (await savedWork.read(s.place));
      if (saved) await this.load(s, saved);
      return;
    }
    for (const [i, row] of all.entries()) {
      this.status = `Reading scripts, ${i + 1} of ${all.length}`;
      await s.client.call('addOne', { entry: row[0] }).catch((e) => {
        if (e instanceof FatalError || this.session !== s) throw e;
        console.warn(`C# decompiler: ${entryName(row)}`, e);
      });
    }
    this.status = 'Connecting the scripts, this takes a moment';
    await s.client.call('tables');
  }

  private async write(s: Session, n: TreeNode, say: (text: string) => void): Promise<CsCode> {
    const size = n.disk?.size ?? n.row![8];
    s.slow = size > LARGE;
    try {
      say('Reading the script and the scripts it uses');
      const bytes = n.disk ? new Uint8Array(await n.disk.arrayBuffer()) : undefined;
      let { index, missing, ready, better } = await s.client.call<Gathered>('gather', { entry: n.disk ? -1 : n.row![0], bytes });
      if (s.kept && !better) {
        say('Adding this script to the shared scripts');
        try {
          await s.client.call('better');
          better = true;
        } catch (e) {
          if (e instanceof FatalError || this.session !== s) throw e;
          console.warn('C# decompiler: saved work', e);
          s.kept = ready = false;
          if (s.place) await savedWork.forget(s.place);
        }
      }
      if (!ready && !better) {
        say('Connecting the scripts');
        const refused = await s.client.call<string[]>('tables');
        if (refused.length) console.warn('C# decompiler: refused lists', refused);
      }
      if (app.names.status === 'idle' || app.names.status === 'loading') say('Loading the name lists');
      await app.ensureNames();
      const list = await s.client.call<HashKey[]>('hashes', { entry: n.disk ? -1 : n.row![0], bytes });
      const members = await s.client.call<number[]>('members', { index });
      const names = await app.call<Record<string, string>>('hashNames', { list: [...new Set([...list, ...members])] });
      const texts = await gameTexts(list);
      say(s.slow ? 'Writing the code. This is a very large script, so it can take more than a minute' : 'Writing the code');
      const { data, about, stats, memory, modules, types } = await s.client.call<CsWritten>('text', { index, names, texts });
      if (memory > (this.all ? MOST_MEMORY_ALL : MOST_MEMORY)) this.drop(s, new Error('The C# decompiler was stopped.'));
      return { data, better, modules: new Map(modules), types: new Map(types), about: sentences(about), notices: [...s.notices, ...this.problems(stats, missing, !!n.disk, s.natives)] };
    } finally {
      s.slow = false;
    }
  }

  private problems(stats: CsStats, missing: number, disk: boolean, natives: boolean): string[] {
    const out: string[] = [];
    if (missing) {
      const what = missing === 1 ? 'one script' : `${count(missing)} scripts`;
      out.push(`This script uses ${what} that ${disk ? 'a loose file does not have, so open it from its archive for better code' : 'this archive does not have'}. Parts of the code are missing because of that.`);
    }
    if (stats.failed) out.push(`${stats.failed === 1 ? 'One function' : `${count(stats.failed)} functions`} could not be written as C#. A comment in the code says which. The tab Code (old) may still show them.`);
    if (natives && stats.nativeCalls > 20 && stats.nativesNamed * 2 < stats.nativeCalls) out.push('Most natives have no name here. The lists are made for GTA VI Xbox 1.0.2.1, so this may be another version of the game.');
    return out;
  }
}

export const csharp = new CSharp();

export function stopScripts() {
  forgetNatives();
  scripts.stop();
  csharp.stop();
}

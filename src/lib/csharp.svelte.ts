import { app } from './app.svelte';
import type { CsStats } from './csengine';
import type { CsWritten } from './csreader';
import { count } from './format';
import { gameTexts } from './gametexts';
import { scriptLists } from './namesources';
import { forgetNatives } from './nativelists';
import { Client, FatalError } from './rpc';
import { scriptNode, scripts } from './scripts.svelte';
import type { TreeNode } from './tree';
import { entryName } from './tree';
import { refKey, type EntryRow } from './types';
import { csharpModule, startWorker, wasmModule } from './workers';

const SCRIPT = 89;
const LARGE = 3 << 20;
// the memory of WebAssembly never becomes smaller, so after a very large script a new worker is better
const MOST_MEMORY = 1 << 30;
// finished code, so that the way back from a link is fast
const MOST_KEPT = 200 << 20;
const MOST_MEMORY_ALL = 2.5 * 2 ** 30;

export interface CsCode {
  data: Uint8Array;
  // what the words in the code mean, one sentence each
  about: string[];
  notices: string[];
  // the entry of other scripts, and of the scripts that have a type, by their names in this code
  modules: Map<string, number>;
  types: Map<string, number>;
}

interface Session {
  key: string;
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
  return at < 0 ? [] : text.slice(at + 7).trim().replace(/\.$/, '').split('; ');
}

export class CSharp {
  status = $state('');
  version = $state(0);
  private session: Session | null = null;
  private turn = 0;
  private newest: CsCode | null = null;
  private kept = new Map<number, CsCode>();

  // all scripts of an archive are connected at once when many are needed
  constructor(private all = false) {}

  // null when another script was asked for in the meantime
  async code(n: TreeNode): Promise<CsCode | null> {
    const my = ++this.turn;
    const known = this.kept.get(n.id);
    if (known) {
      this.status = '';
      this.keep(n, known);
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

  // every script counts here, where code() only cares about the newest
  async export(n: TreeNode): Promise<{ data: Uint8Array; notice: string }> {
    const s = this.open(n);
    try {
      await s.ready;
      const { data } = await this.write(s, n, (text) => (this.status = text));
      return { data, notice: s.notices.join(' ') };
    } catch (e) {
      if (e instanceof FatalError) this.drop(s, e);
      throw e;
    }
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
    this.kept.clear();
    if (this.session) this.drop(this.session, new Error('The C# decompiler was stopped.'));
    this.version++;
  }

  closed(root: TreeNode) {
    if (this.kept.size || (this.session && app.isInside(this.session.node, root))) this.stop();
  }

  private keep(n: TreeNode, code: CsCode) {
    this.newest = code;
    this.kept.delete(n.id);
    this.kept.set(n.id, code);
    let size = 0;
    for (const [id, x] of [...this.kept].reverse()) if ((size += x.data.length) > MOST_KEPT) this.kept.delete(id);
  }

  private drop(s: Session, why: Error) {
    s.client.close(why);
    if (this.session === s) this.session = null;
  }

  private open(n: TreeNode): Session {
    const key = n.disk ? `disk:${n.id}` : refKey(n.ref!);
    if (this.session?.key === key) return this.session;
    if (this.session) this.drop(this.session, new Error('Another script was opened.'));
    const client = new Client(startWorker('csharp'));
    const s: Session = { key, node: n, client, notices: [], natives: true, ready: Promise.resolve(), slow: false, last: Promise.resolve() };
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
    const refused = await s.client.call<string[]>('init', {
      wasm,
      csharp,
      key,
      archive: n.disk ? null : { file: { id: n.ref!.file, ...app.files.get(n.ref!.file)! }, ref: n.ref, scripts: all.map((r) => [r[0], r[2]]) },
      lists: [...lists.filter((x) => x.bytes), ...this.words(all)],
    });
    const problems = new Set([...lists.filter((x) => x.problem).map((x) => `the list "${x.label}" ${x.problem}`), ...refused.map((x) => `the list "${x}" could not be read`)]);
    if (problems.size) s.notices.push(`Some names are missing, because ${[...problems].join(' and ')}.`);
    s.natives = ['csharp', 'natives'].every((kind) => lists.some((x) => x.kind === kind));
    if (!s.natives) s.notices.push('Natives have no names, because a list for them is switched off in the Names window.');
    if (!this.all || n.disk) return;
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
      const { index, missing, ready } = await s.client.call<{ index: number; missing: number; ready: boolean }>('gather', { entry: n.disk ? -1 : n.row![0], bytes });
      if (!ready) {
        say('Connecting the scripts');
        const refused = await s.client.call<string[]>('tables');
        if (refused.length) console.warn('C# decompiler: refused lists', refused);
      }
      if (app.names.status === 'idle' || app.names.status === 'loading') say('Loading the name lists');
      await app.ensureNames();
      const list = await s.client.call<number[]>('hashes', { entry: n.disk ? -1 : n.row![0], bytes });
      const names = await app.call<Record<string, string>>('hashNames', { list });
      const texts = await gameTexts(list);
      say(s.slow ? 'Writing the code. This is a very large script, so it can take more than a minute' : 'Writing the code');
      const { data, about, stats, memory, modules, types } = await s.client.call<CsWritten>('text', { index, names, texts });
      if (memory > (this.all ? MOST_MEMORY_ALL : MOST_MEMORY)) this.drop(s, new Error('The C# decompiler was stopped.'));
      return { data, modules: new Map(modules), types: new Map(types), about: sentences(about), notices: [...s.notices, ...this.problems(stats, missing, !!n.disk, s.natives)] };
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
    if (stats.failed) out.push(`${stats.failed === 1 ? 'One function' : `${count(stats.failed)} functions`} could not be written as C#. A comment in the code says which. The Code tab may still show them.`);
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

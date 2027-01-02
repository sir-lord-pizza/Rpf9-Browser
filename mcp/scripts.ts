import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import type { CsList } from '../src/lib/csreader';
import { BUILTIN } from '../src/lib/namesources';
import { NativeNames, openRageFirst } from '../src/lib/natives';
import { scriptQuery } from '../src/lib/scriptquery';
import { SCRIPT } from '../src/lib/scripts';
import { buildRegex } from '../src/lib/match';
import { entryName } from '../src/lib/tree';
import { viewer } from '../src/lib/viewer';
import { refKey, type ArchiveRef, type SearchQuery } from '../src/lib/types';
import { breathe, BusyError, type Budget } from './budget';
import { CsThread, type CsReady } from './csworker';
import type { Found, Game } from './game';
import { download } from './lists';

const KINDS = ['csharp', 'types', 'natives'];
// WebAssembly never gives memory back, so after this much a new start is better
const MOST_MEMORY = 2 ** 31;

export interface Fn {
  name: string;
  head: string;
  text: string;
}

// the name says the place in the script, also for functions with a real name
export function functionsOf(code: string): Fn[] {
  return viewer().methods(code).map(({ from, to, at }) => {
    const text = code.slice(from, to);
    return { name: `func_${at.toString(16).toUpperCase().padStart(6, '0')}`, head: text.slice(0, text.indexOf('\n') < 0 ? undefined : text.indexOf('\n')).trim(), text };
  });
}

// all scripts of one archive: they need each other
export class ScriptSet {
  readonly warnings: string[] = [];
  readonly scripts: { path: string; entry: number; size: number }[] = [];
  readonly natives = new NativeNames();
  private thread: CsThread | null = null;
  private starting: Promise<void> | null = null;
  private texts = new Map<number, Buffer>();
  private writing = new Map<number, Promise<string>>();

  constructor(
    private game: Game,
    private ref: ArchiveRef,
    readonly at: string,
  ) {
    for (const r of game.rows(ref)) if (r[4] === SCRIPT && !r[14]) this.scripts.push({ path: `${at}/${entryName(r)}`, entry: r[0], size: r[8] });
  }

  start(): Promise<void> {
    if (this.thread && !this.thread.dead) return Promise.resolve();
    this.starting ??= this.prepare().finally(() => (this.starting = null));
    return this.starting;
  }

  private async prepare() {
    const lists: CsList[] = [];
    this.warnings.length = 0;
    const jobs = BUILTIN.filter((x) => x.kind && KINDS.includes(x.kind)).flatMap((x) => x.urls.map((url) => ({ x, url, data: download(url).catch((e: Error) => e) })));
    for (const { x, url, data } of jobs) {
      const bytes = await data;
      if (bytes instanceof Error) this.warnings.push(`The list "${x.label}" could not be loaded (${bytes.message}), so some names in the code are missing.`);
      else lists.push({ label: x.label, file: url.split('/').pop()!, kind: x.kind!, bytes });
    }
    if (!this.natives.size) for (const x of openRageFirst(lists.filter((x) => x.kind === 'natives'))) this.natives.add(new TextDecoder().decode(x.bytes), x.label.split(':')[0]);
    const rows = this.game.rows(this.ref).filter((r) => r[4] === SCRIPT && !r[14]);
    const words = rows.map((r) => entryName(r).replace(/\.zscript$/i, '')).filter((x) => /^[a-z]\w*$/i.test(x) && !/^[0-9a-f]{16}$/i.test(x));
    if (words.length) lists.push({ label: 'the names of the scripts', file: 'names of the scripts', kind: 'csharp', bytes: new TextEncoder().encode(words.join('\n')) });
    const file = { id: this.ref.file, name: this.game.nameOf(this.ref) };
    const thread = new CsThread({ root: this.game.root, file, ref: this.ref, key: this.game.engine.keyExport(), scripts: rows.map((r) => [r[0], r[2]]), lists });
    for (const label of await thread.call<string[]>({ cmd: 'start' })) this.warnings.push(`The list "${label}" could not be read, so some names in the code are missing.`);
    this.thread = thread;
  }

  // connects all scripts at once, which is faster when many of them are needed
  async connect(): Promise<void> {
    await this.start();
    await this.thread!.call({ cmd: 'connect' });
  }

  isWritten(entry: number): boolean {
    return this.texts.has(entry);
  }

  // goes on when nobody waits for it any more, for the next time that someone asks
  code(entry: number): Promise<string> {
    const known = this.texts.get(entry);
    if (known) return Promise.resolve(zlib.inflateRawSync(known).toString('utf8'));
    let work = this.writing.get(entry);
    if (!work) {
      work = this.write(entry).finally(() => this.writing.delete(entry));
      work.catch(() => undefined);
      this.writing.set(entry, work);
    }
    return work;
  }

  private async write(entry: number): Promise<string> {
    await this.start();
    const thread = this.thread!;
    const { index, hashes } = await thread.call<CsReady>({ cmd: 'gather', entry });
    const { text, memory } = await thread.call<{ text: Uint8Array; memory: number }>({ cmd: 'text', index, names: this.game.engine.hashNames(hashes) });
    if (memory > MOST_MEMORY) thread.stop('The C# decompiler starts again, call this again.');
    this.texts.set(entry, Buffer.from(text));
    return zlib.inflateRawSync(text).toString('utf8');
  }

  // the scripts whose instructions have what someone looks for, which is much faster than to read their code
  using(q: SearchQuery): Set<number> {
    const query = scriptQuery(q, this.natives);
    const out = new Set<number>();
    const { engine, archives } = this.game;
    const { h } = archives.open(this.ref);
    engine.scriptQuery(query);
    for (const { entry } of this.scripts) {
      try {
        if (engine.findInScript(h, entry, 1).found.length) out.add(entry);
      } catch {
        // its code can not be read either
      }
    }
    return out;
  }

  // the code has one name for a native, but someone can search for the name of another list
  shownNames(q: SearchQuery): string[] {
    const re = buildRegex(q);
    const fits = (x: string) => {
      re.lastIndex = 0;
      return re.test(x);
    };
    const out: string[] = [];
    for (const n of this.natives.all()) if (n.space && !fits(`${n.space}.${n.name}`) && n.all.some((x) => fits(x.name) || fits(x.name.replace('::', '.')))) out.push(`${n.space}.${n.name}`);
    return out;
  }
}

interface Place {
  set: ScriptSet;
  path: string;
  entry: number;
  size: number;
}

export class Scripts {
  private sets = new Map<string, ScriptSet>();
  private all: ScriptSet[] | null = null;
  private last: { key: string; sure: number; list: Place[]; re: RegExp } | null = null;

  constructor(private game: Game) {}

  private set(ref: ArchiveRef, at: string): ScriptSet {
    const key = refKey(ref);
    let s = this.sets.get(key);
    if (!s) this.sets.set(key, (s = new ScriptSet(this.game, ref, at)));
    return s;
  }

  of(f: Found): ScriptSet {
    if (f.row[4] !== SCRIPT) throw new Error(`${f.path} is not a script. Use read_file for it.`);
    return this.set(f.ref, f.path.slice(0, f.path.length - entryName(f.row).length - 1));
  }

  // the archives with "script" in their name, which is where the game keeps its scripts
  private every(): ScriptSet[] {
    if (this.all) return this.all;
    const out: ScriptSet[] = [];
    const archive = (ref: ArchiveRef, at: string) => {
      const rows = this.game.rows(ref);
      if (rows.some((r) => r[4] === SCRIPT && !r[14])) out.push(this.set(ref, at));
      for (const r of rows) if (r[14]) archive({ file: ref.file, chain: [...ref.chain, r[0]] }, `${at}/${entryName(r)}`);
    };
    const folder = (dir: string) => {
      for (const x of fs.readdirSync(path.join(this.game.root, dir), { withFileTypes: true })) {
        const p = dir ? `${dir}/${x.name}` : x.name;
        if (x.isDirectory()) folder(p);
        else if (/script.*\.rpf$/i.test(x.name)) {
          const place = this.game.find(p);
          if (place.kind === 'archive') archive(place.ref, place.path);
        }
      }
    };
    folder('');
    return (this.all = out);
  }

  // the scripts that surely use it go first, then all others, where only the words of the code can fit
  private async order(q: SearchQuery, budget: Budget) {
    const key = JSON.stringify(q);
    if (this.last?.key === key) return this.last;
    const sure: Place[] = [];
    const rest: Place[] = [];
    const names = new Set<string>();
    // the largest scripts take the longest, so they go last
    const small = (a: { size: number }, b: { size: number }) => a.size - b.size;
    for (const set of this.every()) {
      await budget.wait(set.start(), 'the C# decompiler and its lists of names are being loaded');
      const using = set.using(q);
      for (const s of set.scripts) (using.has(s.entry) ? sure : rest).push({ set, ...s });
      for (const x of set.shownNames(q)) names.add(x.replace(/\./g, '\\.'));
      await breathe();
    }
    const own = buildRegex(q);
    const re = new RegExp([own.source, ...[...names].map((x) => `${x}(?=\\()`)].join('|'), own.flags.replace('g', ''));
    return (this.last = { key, sure: sure.length, list: [...sure.sort(small), ...rest.sort(small)], re });
  }

  async search(q: SearchQuery, from: number, limit: number, budget: Budget) {
    const { list, sure, re } = await this.order(q, budget);
    const hits: { path: string; fn: string; line: string }[] = [];
    let at = from;
    for (; at < list.length && hits.length < limit && !budget.over; at++) {
      // the answer is quick when only these are left out, and most of the time they have nothing
      if (at === sure && from < sure) break;
      const { set, entry, path } = list[at];
      let code: string;
      try {
        // in one go for many scripts, because that is faster than one by one
        if (!set.isWritten(entry) && (sure - from > 12 || at >= sure)) await budget.wait(set.connect(), 'the scripts of this archive are being read and connected');
        code = await budget.wait(set.code(entry), `${path} is being written as C#`);
      } catch (e) {
        if (e instanceof BusyError) {
          if (!hits.length && at === from) throw e;
          break;
        }
        continue;
      }
      if (re.test(code)) {
        for (const f of functionsOf(code)) {
          for (const line of f.text.split('\n')) if (re.test(line)) hits.push({ path, fn: f.name, line: line.trim().slice(0, 240) });
        }
      }
      await breathe();
    }
    return { hits, next: at < list.length ? at : null, sure, total: list.length };
  }
}

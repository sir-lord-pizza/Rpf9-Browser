import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import type { Engine } from '../src/lib/engine';
import { BUILTIN } from '../src/lib/namesources';
import { Archives } from '../src/lib/open';
import { entryName } from '../src/lib/tree';
import { refKey, type ArchiveRef } from '../src/lib/types';
import { breathe, type Budget } from './budget';
import { CsScripts } from './csharp';
import { newEngine, type Found, type Game } from './game';
import { download } from './lists';

const SCRIPT = 89;

export interface Fn {
  name: string;
  head: string;
  text: string;
}

export function functionsOf(code: string): Fn[] {
  const out: Fn[] = [];
  for (const block of code.split('\n\n')) {
    const text = block.replace(/^\n+/, '');
    const m = /^(?:\/\/ (f_[0-9a-f]+): |\w+ (f_[0-9a-f]+\w*)\()/.exec(text);
    if (m) out.push({ name: m[1] ?? m[2], head: text.slice(0, text.indexOf('\n') < 0 ? undefined : text.indexOf('\n')), text });
  }
  return out;
}

// all scripts of one archive: they need each other
export class ScriptSet {
  readonly warnings: string[] = [];
  readonly scripts: { path: string; entry: number }[] = [];
  private engine!: Engine;
  private texts = new Map<number, Buffer>();
  private errors = new Map<number, string>();
  private ready: Promise<void> | null = null;
  readonly csharp: CsScripts;

  constructor(
    private game: Game,
    private ref: ArchiveRef,
    readonly at: string,
  ) {
    this.csharp = new CsScripts(game, ref);
    for (const r of game.rows(ref)) if (r[4] === SCRIPT && !r[14]) this.scripts.push({ path: `${at}/${entryName(r)}`, entry: r[0] });
  }

  start(): Promise<void> {
    this.ready ??= this.prepare().catch((e) => {
      this.ready = null;
      throw e;
    });
    return this.ready;
  }

  private async prepare() {
    const lists = BUILTIN.filter((x) => x.kind === 'natives' || x.kind === 'types').flatMap((x) => x.urls.map((url) => ({ x, data: download(url).catch((e: Error) => e) })));
    const e = await newEngine();
    this.game.loadKeys(e);
    const f = this.game.fileOf(this.ref);
    e.setFile(f.id, f.blob);
    const h = new Archives(e, new Map([[f.id, f]])).open(this.ref).h;
    for (const [i, s] of this.scripts.entries()) {
      try {
        e.scriptAdd(h, s.entry, s.path.slice(this.at.length + 1));
      } catch (err) {
        this.errors.set(i, (err as Error).message);
      }
      if (i % 20 === 0) await breathe();
    }
    e.scriptFinish();
    for (const { x, data } of lists) {
      const bytes = await data;
      let problem = '';
      if (bytes instanceof Error) problem = `could not be loaded (${bytes.message})`;
      else if (x.kind === 'natives') problem = { used: '', invalid: 'could not be read', other: 'is made for another version of the game' }[e.scriptNatives(bytes)];
      else if (!e.scriptNames(bytes)) problem = 'could not be read';
      if (problem) this.warnings.push(`The list "${x.label}" ${problem}, so some names in the code are missing.`);
    }
    this.engine = e;
  }

  code(i: number): string {
    const error = this.errors.get(i);
    if (error) throw new Error(error);
    const known = this.texts.get(i);
    if (known) return zlib.inflateRawSync(known).toString('utf8');
    const names = this.game.engine.hashNames(this.engine.scriptConstants(i));
    const text = Buffer.from(this.engine.scriptText(i, names));
    this.texts.set(i, zlib.deflateRawSync(text, { level: 1 }));
    return text.toString('utf8');
  }
}

export class Scripts {
  private sets = new Map<string, ScriptSet>();
  private all: ScriptSet[] | null = null;

  constructor(private game: Game) {}

  set(ref: ArchiveRef, at: string): ScriptSet {
    const key = refKey(ref);
    let s = this.sets.get(key);
    if (!s) this.sets.set(key, (s = new ScriptSet(this.game, ref, at)));
    return s;
  }

  of(f: Found): { set: ScriptSet; i: number } {
    if (f.row[4] !== SCRIPT) throw new Error(`${f.path} is not a script. Use read_file for it.`);
    const set = this.set(f.ref, f.path.slice(0, f.path.length - entryName(f.row).length - 1));
    return { set, i: set.scripts.findIndex((s) => s.entry === f.row[0]) };
  }

  // the archives with "script" in their name, which is where the game keeps its scripts
  every(): ScriptSet[] {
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

  async search(re: RegExp, from: number, limit: number, budget: Budget) {
    const list = this.every().flatMap((set) => set.scripts.map((s, i) => ({ set, i, path: s.path })));
    const hits: { path: string; fn: string; line: string }[] = [];
    let at = from;
    for (; at < list.length && hits.length < limit && !budget.over; at++) {
      const { set, i, path } = list[at];
      await budget.wait(set.start(), 'the scripts are being read and connected');
      let code: string;
      try {
        code = set.code(i);
      } catch {
        continue;
      }
      if (code.search(re) >= 0) {
        for (const f of functionsOf(code)) {
          for (const line of f.text.split('\n')) if (re.test(line)) hits.push({ path, fn: f.name, line: line.trim().slice(0, 240) });
        }
      }
      await breathe();
    }
    return { hits, next: at < list.length ? at : null, total: list.length };
  }
}

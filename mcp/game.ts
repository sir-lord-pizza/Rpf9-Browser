import fs from 'node:fs';
import path from 'node:path';
import { Engine } from '../src/lib/engine';
import { BUILTIN, detect, Format } from '../src/lib/namesources';
import { Archives } from '../src/lib/open';
import { entryName } from '../src/lib/tree';
import type { ArchiveRef, EntryRow } from '../src/lib/types';
import { loadViewer } from '../src/lib/viewer';
import wasm from '../src/wasm/rpfweb.wasm?url&inline';
import { breathe, type Budget } from './budget';
import { DiskFile } from './disk';
import { name64 } from '../src/lib/hash';
import { download } from './lists';

const EXE = 'game_scarlett_master.exe';
const KEPT_LISTS = 12;

export interface Item {
  name: string;
  kind: 'folder' | 'archive' | 'file';
  size: number;
}

export interface Found {
  path: string;
  ref: ArchiveRef;
  row: EntryRow;
}

export type Place = { kind: 'folder'; path: string; disk: string } | { kind: 'loose'; path: string; disk: string } | { kind: 'archive'; path: string; ref: ArchiveRef; inside: string } | ({ kind: 'file' } & Found);

export const newEngine = () => Engine.create(wasm);

export class Game {
  readonly root: string;
  engine!: Engine;
  archives!: Archives;
  readonly warnings: string[] = [];
  private files = new Map<number, { size: number; name: string }>();
  private ids = new Map<string, number>();
  private lists = new Map<string, EntryRow[]>();
  private ready: Promise<void> | null = null;
  private index: { path: string; names: [string, number][] }[] = [];
  private walk: Generator<void> | null = null;
  // folders and archives that the index could not read
  readonly skipped: string[] = [];

  constructor(root: string) {
    this.root = path.resolve(root);
  }

  start(): Promise<void> {
    this.ready ??= this.open().catch((e) => {
      this.ready = null;
      throw e;
    });
    return this.ready;
  }

  private async open() {
    if (!fs.existsSync(this.root)) throw new Error(`The game folder does not exist: ${this.root}`);
    const exe = path.join(this.root, EXE);
    if (!fs.existsSync(exe)) throw new Error(`${EXE} is not in ${this.root}. Start this server with the folder that holds it.`);
    await loadViewer(wasm);
    this.engine = await newEngine();
    this.loadKeys(this.engine);
    this.archives = new Archives(this.engine, this.files);
    this.engine.namesReset();
    const jobs = BUILTIN.filter((x) => !x.kind).flatMap((x) => x.urls.map((url) => ({ x, data: download(url).catch((e: Error) => e) })));
    for (const { x, data } of jobs) {
      const text = await data;
      if (text instanceof Error) {
        this.warnings.push(`The name list "${x.label}" could not be loaded (${text.message}), so more names show as hashes.`);
        continue;
      }
      for (const f of x.format === Format.Auto ? detect(text) : [x.format]) this.engine.loadNameSource(text, f);
      await breathe();
    }
    this.engine.namesFinish();
  }

  loadKeys(engine: Engine) {
    const f = new DiskFile(path.join(this.root, EXE));
    try {
      engine.loadExe(f.blob);
    } finally {
      f.close();
    }
  }

  // for another engine that reads the same archives
  nameOf(ref: ArchiveRef): string {
    return this.files.get(ref.file)!.name;
  }

  private refOf(disk: string): ArchiveRef {
    const rel = path.relative(this.root, disk).replace(/\\/g, '/');
    let id = this.ids.get(rel);
    if (!id) {
      const f = new DiskFile(disk);
      id = this.ids.size + 1;
      this.ids.set(rel, id);
      this.files.set(id, { size: f.size, name: rel });
      this.engine.setFile(id, f.blob);
    }
    return { file: id, chain: [] };
  }

  rows(ref: ArchiveRef): EntryRow[] {
    const key = `${ref.file}:${ref.chain.join('/')}`;
    let rows = this.lists.get(key);
    if (rows) this.lists.delete(key);
    else rows = this.engine.list(this.archives.open(ref).h).rows;
    this.lists.set(key, rows);
    if (this.lists.size > KEPT_LISTS) this.lists.delete(this.lists.keys().next().value!);
    return rows;
  }

  find(text: string): Place {
    let parts = text.replace(/\\/g, '/').split('/').filter((x) => x && x !== '.');
    if (parts.includes('..')) throw new Error('A path stays inside the game folder, so ".." is not allowed.');
    // the website shows paths with the name of the game folder in front
    if (parts[0]?.toLowerCase() === path.basename(this.root).toLowerCase() && !fs.existsSync(path.join(this.root, parts[0]))) parts = parts.slice(1);
    let disk = this.root;
    const shown: string[] = [];
    while (parts.length) {
      const want = parts[0].toLowerCase();
      const name = fs.readdirSync(disk).find((x) => x.toLowerCase() === want);
      if (!name) throw new Error(`"${parts[0]}" is not in ${shown.join('/') || 'the game folder'}.`);
      disk = path.join(disk, name);
      shown.push(name);
      parts = parts.slice(1);
      if (fs.statSync(disk).isDirectory()) continue;
      if (name.toLowerCase().endsWith('.rpf')) return this.findIn(this.refOf(disk), shown.join('/'), parts.join('/'));
      if (parts.length) throw new Error(`${shown.join('/')} is a file, so it has no "${parts[0]}" in it.`);
      return { kind: 'loose', path: shown.join('/'), disk };
    }
    return { kind: 'folder', path: shown.join('/'), disk };
  }

  private findIn(ref: ArchiveRef, at: string, rest: string): Place {
    if (!rest) return { kind: 'archive', path: at, ref, inside: '' };
    const want = rest.toLowerCase();
    // someone may know a name that is in none of the lists
    const hashes = new Set<string>();
    for (let end = want.length; end > 0; end = want.lastIndexOf('/', end - 1)) hashes.add(name64(want.slice(0, end).replace(/\.[^./]+$/, '')).toString(16).padStart(16, '0'));
    let folder = false;
    for (const row of this.rows(ref)) {
      let name = entryName(row).toLowerCase();
      if (row[1] === null && hashes.has(row[2])) name = want.split('/').reduce((a, _, i, all) => (name64(all.slice(0, i + 1).join('/').replace(/\.[^./]+$/, '')).toString(16).padStart(16, '0') === row[2] ? all.slice(0, i + 1).join('/') : a), name);
      if (row[14] && (want === name || want.startsWith(`${name}/`))) {
        return this.findIn({ file: ref.file, chain: [...ref.chain, row[0]] }, `${at}/${entryName(row)}`, rest.slice(name.length + 1));
      }
      if (name === want) return { kind: 'file', path: `${at}/${entryName(row)}`, ref, row };
      folder ||= name.startsWith(`${want}/`);
    }
    if (!folder) throw new Error(`"${rest}" is not in ${at}. Use list_files to see what is there, or find_files to search.`);
    return { kind: 'archive', path: at, ref, inside: rest.replace(/\/+$/, '') };
  }

  list(place: Place): Item[] {
    if (place.kind === 'folder') {
      return fs.readdirSync(place.disk, { withFileTypes: true }).map((x) => {
        if (x.isDirectory()) return { name: x.name, kind: 'folder', size: 0 };
        return { name: x.name, kind: x.name.toLowerCase().endsWith('.rpf') ? 'archive' : 'file', size: fs.statSync(path.join(place.disk, x.name)).size };
      });
    }
    if (place.kind !== 'archive') throw new Error(`${place.path} is a file. Use read_file or read_script for it.`);
    const start = place.inside ? `${place.inside.toLowerCase()}/` : '';
    const out = new Map<string, Item>();
    for (const row of this.rows(place.ref)) {
      const full = entryName(row);
      if (!full.toLowerCase().startsWith(start)) continue;
      const rest = full.slice(start.length);
      const cut = rest.indexOf('/');
      const name = cut < 0 ? rest : rest.slice(0, cut);
      const old = out.get(name);
      if (cut >= 0) out.set(name, { name, kind: 'folder', size: (old?.size ?? 0) + row[8] });
      else out.set(old ? `${name}#${row[0]}` : name, { name, kind: row[14] ? 'archive' : 'file', size: row[8] });
    }
    return [...out.values()];
  }

  private *indexAll(): Generator<void> {
    const disks: string[] = [];
    const shown = (full: string) => path.relative(this.root, full).replace(/\\/g, '/');
    const skip = <T>(at: string, work: () => T): T | null => {
      try {
        return work();
      } catch {
        this.skipped.push(at);
        return null;
      }
    };
    const folder = (dir: string) => {
      const names: [string, number][] = [];
      for (const x of skip(shown(dir), () => fs.readdirSync(dir, { withFileTypes: true })) ?? []) {
        const full = path.join(dir, x.name);
        if (x.isDirectory()) folder(full);
        else {
          names.push([x.name, skip(shown(full), () => fs.statSync(full).size) ?? 0]);
          if (x.name.toLowerCase().endsWith('.rpf')) disks.push(full);
        }
      }
      this.index.push({ path: shown(dir), names });
    };
    folder(this.root);
    for (const disk of disks) {
      const ref = skip(shown(disk), () => this.refOf(disk));
      if (ref) yield* this.indexArchive(ref, shown(disk));
    }
  }

  private *indexArchive(ref: ArchiveRef, at: string): Generator<void> {
    let rows: EntryRow[];
    try {
      rows = this.engine.list(this.archives.open(ref).h).rows;
    } catch {
      this.skipped.push(at);
      return;
    }
    this.index.push({ path: at, names: rows.map((r) => [entryName(r), r[8]]) });
    yield;
    for (const row of rows) if (row[14]) yield* this.indexArchive({ file: ref.file, chain: [...ref.chain, row[0]] }, `${at}/${entryName(row)}`);
  }

  // false while there is more to look through than fits in the time
  async fillIndex(budget: Budget): Promise<boolean> {
    this.walk ??= this.indexAll();
    while (!budget.over) {
      if (this.walk.next().done) return true;
      await breathe();
    }
    return false;
  }

  *names(): Generator<{ path: string; size: number }> {
    for (const a of this.index) for (const [name, size] of a.names) yield { path: a.path ? `${a.path}/${name}` : name, size };
  }

  get indexed(): number {
    return this.index.length;
  }
}

import { ListKind, type CsEngine, type CsStats } from './csengine';
import { withLongNames, withTexts } from './cslinks';
import type { Engine } from './engine';
import { long, name64, type HashKey } from './hash';
import type { ScriptNames } from './namesources';
import { NativeNames, openRageFirst } from './natives';

export interface CsList {
  label: string;
  file: string;
  kind: ScriptNames;
  bytes: Uint8Array;
}

export interface Gathered {
  index: number;
  missing: number;
  ready: boolean;
  better: boolean;
}

export interface CsWritten {
  data: Uint8Array;
  about: string;
  stats: CsStats;
  // the entry of other scripts, and of the scripts that have a type, by their names in the code
  modules: [name: string, entry: number][];
  types: [name: string, entry: number][];
  memory: number;
}

// writes the scripts of one archive as C#, or one loose script
export class CsReader {
  private hashes: Map<number, string>;
  // where the list of OpenRage says that a program is, by the hash of its file
  private hints = new Map<number, string>();
  // the program of each script that was read, and the other way around
  private programs = new Map<number, number>();
  private entries = new Map<number, number>();
  private kept = new Set<number>();
  // the place of each program when all scripts were added at once
  private indexes = new Map<number, number>();
  private scanned = false;
  // names for hashes of 64 bits from the lists for scripts
  private longNames = new Map<string, string>();

  constructor(
    private engine: Engine,
    private cs: CsEngine,
    private handle: number,
    scripts: [entry: number, hash: string][],
  ) {
    this.hashes = new Map(scripts);
  }

  // gives the labels of the lists that could not be read
  addLists(lists: CsList[]): string[] {
    const refused = new Set<string>();
    const natives = new NativeNames();
    for (const { label, file, kind, bytes } of openRageFirst(lists)) {
      try {
        if (kind === 'natives') natives.add(new TextDecoder().decode(bytes), label);
        else this.cs.addList(kind === 'labels' ? ListKind.Labels : ListKind.Names, file, bytes);
        if (file === 'names-text64.tsv') {
          for (const line of new TextDecoder().decode(bytes).split('\n').slice(1)) {
            const [hash, text] = line.split('\t');
            if (text && long(name64(text)) === hash) this.longNames.set(hash, text);
          }
        }
        if (file === 'names-programs.tsv') {
          for (const line of new TextDecoder().decode(bytes).split('\n').slice(1)) {
            const [program, hash] = line.split('\t');
            if (hash) this.hints.set(parseInt(program, 16), hash.replace(/^0x/, '').toLowerCase());
          }
        }
      } catch {
        refused.add(label);
      }
    }
    if (natives.text) this.cs.addList(ListKind.Natives, 'the lists of native names', new TextEncoder().encode(natives.text));
    return [...refused];
  }

  private read(entry: number): Uint8Array {
    const b = this.engine.read(this.handle, entry);
    if (b.length < 20) throw new Error('This script is too short to be one.');
    const program = new DataView(b.buffer, b.byteOffset).getUint32(16, true);
    this.programs.set(entry, program);
    this.entries.set(program, entry);
    return b;
  }

  // the list is made for one version of the game, so another version can have a program in another file
  private find(program: number): Uint8Array | null {
    let entry = this.entries.get(program);
    if (entry === undefined) {
      const hint = this.hints.get(program);
      const [likely] = [...this.hashes].find(([, hash]) => hash === hint) ?? [];
      if (likely !== undefined) {
        const b = this.read(likely);
        if (this.programs.get(likely) === program) return b;
      }
      if (!this.scanned) this.scan();
      entry = this.entries.get(program);
    }
    return entry === undefined ? null : this.read(entry);
  }

  private scan() {
    for (const e of this.hashes.keys()) {
      if (this.programs.has(e)) continue;
      try {
        this.read(e);
      } catch {
        // a script that can not be read can not be the one either
      }
    }
    this.scanned = true;
  }

  private add(bytes: Uint8Array, entry: number | undefined) {
    return this.cs.addProgram(BigInt(`0x${(entry !== undefined && this.hashes.get(entry)) || '0'}`), bytes);
  }

  // for many scripts it is faster to connect all of them once
  addOne(entry: number) {
    const { index, program } = this.add(this.read(entry), entry);
    this.indexes.set(program, index);
  }

  // the numbers in a script that can be a hash
  numbers(entry: number, bytes?: Uint8Array): HashKey[] {
    return this.engine.constantsOf(bytes ?? this.read(entry));
  }

  members(index: number): number[] {
    return this.cs.members(index);
  }

  // reads the script and all scripts that it needs
  gather(entry: number, bytes?: Uint8Array): Gathered {
    let program = this.programs.get(entry);
    const known = program === undefined ? undefined : this.indexes.get(program);
    if (known !== undefined) return { index: known, missing: 0, ready: true, better: false };
    if (program === undefined || !this.kept.has(program)) ({ program } = this.add(bytes ?? this.read(entry), entry));
    if (bytes) this.programs.set(entry, program);
    const absent = new Set<number>();
    for (;;) {
      const c = this.cs.closure(program);
      this.kept = new Set(c.kept);
      const next = c.missing.filter((p) => !absent.has(p));
      if (!next.length) return { index: c.index, missing: c.missing.length, ready: c.ready, better: c.better };
      for (const p of next) {
        const found = this.find(p);
        if (found) this.add(found, this.entries.get(p));
        else absent.add(p);
      }
    }
  }

  connect(): string[] {
    return this.cs.tables();
  }

  // the slow work on the scripts that many others use, or null when there are none
  library(): Uint8Array | null {
    const imports: Record<number, number[]> = {};
    const calls = new Map<number, Set<number>>();
    for (const entry of this.hashes.keys()) {
      try {
        const x = this.cs.imports(this.read(entry));
        imports[x.program] = x.imports;
        for (const [program, places] of Object.entries(x.calls)) {
          const all = calls.get(+program) ?? new Set();
          for (const at of places) all.add(at);
          calls.set(+program, all);
        }
      } catch {
        // a script that can not be read is not used by the others either
      }
    }
    const shared = this.cs.shared(imports);
    if (!shared.length) return null;
    for (const program of shared) this.add(this.find(program)!, this.entries.get(program));
    this.cs.setCalls(Object.fromEntries(shared.map((program) => [program, [...(calls.get(program) ?? [])]])));
    return this.cs.library();
  }

  keep(library: Uint8Array) {
    this.cs.keep(library);
  }

  better(): string[] {
    return this.cs.better();
  }

  text(index: number, names: Record<string, string>, texts: Record<string, string> = {}): CsWritten {
    const isLong = ([hash]: [string, string]) => hash.startsWith('0x');
    const all = Object.entries(names);
    const { links, ...out } = this.cs.text(index, Object.fromEntries(all.filter((x) => !isLong(x))));
    const longNames = new Map([...this.longNames, ...all.filter(isLong)]);
    if (longNames.size || Object.keys(texts).length) out.data = new TextEncoder().encode(withTexts(withLongNames(new TextDecoder().decode(out.data), longNames), texts));
    const inArchive = (list: Record<string, number>) => Object.entries(list).flatMap(([name, program]) => (this.entries.has(program) ? [[name, this.entries.get(program)!] as [string, number]] : []));
    return { ...out, modules: inArchive(links.modules), types: inArchive(links.types), memory: this.cs.memory };
  }
}

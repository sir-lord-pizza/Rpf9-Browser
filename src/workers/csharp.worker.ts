import { CsEngine, ListKind } from '../lib/csengine';
import { Engine } from '../lib/engine';
import { NativeNames } from '../lib/natives';
import type { ScriptNames } from '../lib/namesources';
import { Archives } from '../lib/open';
import { serve } from '../lib/rpc';
import type { ArchiveRef } from '../lib/types';

interface Init {
  wasm: WebAssembly.Module;
  csharp: WebAssembly.Module;
  key: Uint8Array | null;
  archive: { file: { id: number; blob: Blob; name: string }; ref: ArchiveRef; scripts: [entry: number, hash: string][] } | null;
  lists: { label: string; file: string; kind: ScriptNames; bytes: Uint8Array }[];
}

let engine: Engine;
let cs: CsEngine;
let handle = 0;
const hashes = new Map<number, string>();
// where the list of OpenRage says that a program is, by the hash of its file
const hints = new Map<number, string>();
// the program of each script that was read, and the other way around
const programs = new Map<number, number>();
const entries = new Map<number, number>();
let kept = new Set<number>();
let scanned = false;

function read(entry: number): Uint8Array {
  const b = engine.read(handle, entry);
  if (b.length < 20) throw new Error('This script is too short to be one.');
  const program = new DataView(b.buffer, b.byteOffset).getUint32(16, true);
  programs.set(entry, program);
  entries.set(program, entry);
  return b;
}

// the list is made for one version of the game, so another version can have a program in another file
function find(program: number): Uint8Array | null {
  let entry = entries.get(program);
  if (entry === undefined) {
    const hint = hints.get(program);
    const [likely] = [...hashes].find(([, hash]) => hash === hint) ?? [];
    if (likely !== undefined) {
      const b = read(likely);
      if (programs.get(likely) === program) return b;
    }
    if (!scanned) {
      for (const e of hashes.keys()) {
        if (programs.has(e)) continue;
        try {
          read(e);
        } catch {
          // a script that can not be read can not be the one either
        }
      }
      scanned = true;
    }
    entry = entries.get(program);
  }
  return entry === undefined ? null : read(entry);
}

const add = (bytes: Uint8Array, entry: number | undefined) => cs.addProgram(BigInt(`0x${(entry !== undefined && hashes.get(entry)) || '0'}`), bytes);

serve({
  async init({ wasm, csharp, key, archive, lists }: Init) {
    [engine, cs] = await Promise.all([Engine.create(wasm), CsEngine.create(csharp)]);
    if (key) engine.keyImport(key);
    if (archive) {
      const { file, ref, scripts } = archive;
      engine.setFile(file.id, file.blob);
      handle = new Archives(engine, new Map([[file.id, { size: file.blob.size, name: file.name }]])).open(ref).h;
      for (const [entry, hash] of scripts) hashes.set(entry, hash);
    }
    const refused: string[] = [];
    const natives = new NativeNames();
    for (const { label, file, kind, bytes } of lists) {
      try {
        if (kind === 'natives') natives.add(new TextDecoder().decode(bytes));
        else cs.addList(kind === 'labels' ? ListKind.Labels : ListKind.Names, file, bytes);
        if (file === 'names-programs.tsv') {
          for (const line of new TextDecoder().decode(bytes).split('\n').slice(1)) {
            const [program, hash] = line.split('\t');
            if (hash) hints.set(parseInt(program, 16), hash.replace(/^0x/, '').toLowerCase());
          }
        }
      } catch {
        refused.push(label);
      }
    }
    if (natives.text) cs.addList(ListKind.Natives, 'the lists of native names', new TextEncoder().encode(natives.text));
    return refused;
  },

  // reads the script and all scripts that it needs
  gather({ entry, bytes }: { entry: number; bytes?: Uint8Array }) {
    let program = programs.get(entry);
    if (program === undefined || !kept.has(program)) program = add(bytes ?? read(entry), entry);
    if (bytes) programs.set(entry, program);
    const absent = new Set<number>();
    for (;;) {
      const c = cs.closure(program);
      kept = new Set(c.kept);
      const next = c.missing.filter((p) => !absent.has(p));
      if (!next.length) return { index: c.index, missing: c.missing.length, ready: c.ready };
      for (const p of next) {
        const found = find(p);
        if (found) add(found, entries.get(p));
        else absent.add(p);
      }
    }
  },

  tables: () => cs.tables(),
  text: ({ index }: { index: number }) => ({ ...cs.text(index), memory: cs.memory }),
});

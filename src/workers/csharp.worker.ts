import { CsEngine } from '../lib/csengine';
import { CsReader, type CsList } from '../lib/csreader';
import { Engine } from '../lib/engine';
import { Archives } from '../lib/open';
import { gunzipIfNeeded, gzip } from '../lib/storage';
import { serve } from '../lib/rpc';
import type { ArchiveRef } from '../lib/types';

interface Init {
  wasm: WebAssembly.Module;
  csharp: WebAssembly.Module;
  key: Uint8Array | null;
  archive: { file: { id: number; blob: Blob; name: string }; ref: ArchiveRef; scripts: [entry: number, hash: string][] } | null;
  lists: CsList[];
}

let reader: CsReader;

serve({
  async init({ wasm, csharp, key, archive, lists }: Init) {
    const [engine, cs] = await Promise.all([Engine.create(wasm), CsEngine.create(csharp)]);
    if (key) engine.keyImport(key);
    let handle = 0;
    if (archive) {
      const { file, ref } = archive;
      engine.setFile(file.id, file.blob);
      handle = new Archives(engine, new Map([[file.id, { size: file.blob.size, name: file.name }]])).open(ref).h;
    }
    reader = new CsReader(engine, cs, handle, archive?.scripts ?? []);
    return reader.addLists(lists);
  },
  addOne: ({ entry }: { entry: number }) => reader.addOne(entry),
  hashes: ({ entry, bytes }: { entry: number; bytes?: Uint8Array }) => reader.numbers(entry, bytes),
  members: ({ index }: { index: number }) => reader.members(index),
  gather: ({ entry, bytes }: { entry: number; bytes?: Uint8Array }) => reader.gather(entry, bytes),
  tables: () => reader.connect(),
  async library() {
    const data = reader.library();
    return data && gzip(data);
  },
  async keep({ data }: { data: Uint8Array }) {
    reader.keep(await gunzipIfNeeded(data));
  },
  better: () => reader.better(),
  text: ({ index, names, texts }: { index: number; names: Record<string, string>; texts: Record<string, string> }) => reader.text(index, names, texts),
});

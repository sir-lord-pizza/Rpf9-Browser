import { Engine } from '../lib/engine';
import { Archives } from '../lib/open';
import { serve } from '../lib/rpc';
import type { ArchiveRef } from '../lib/types';

let engine: Engine;
let archives: Archives;

serve({
  async init({ wasm, key, file }: { wasm: WebAssembly.Module; key: Uint8Array | null; file: { id: number; blob: Blob; name: string } | null }) {
    engine = await Engine.create(wasm);
    if (key) engine.keyImport(key);
    const files = new Map<number, { size: number; name: string }>();
    if (file) {
      engine.setFile(file.id, file.blob);
      files.set(file.id, { size: file.blob.size, name: file.name });
    }
    archives = new Archives(engine, files);
    return true;
  },
  add: ({ ref, entry, name }: { ref: ArchiveRef; entry: number; name: string }) => engine.scriptAdd(archives.open(ref).h, entry, name),
  addBytes: ({ bytes, name }: { bytes: Uint8Array; name: string }) => engine.scriptAddBytes(bytes, name),
  finish: () => engine.scriptFinish(),
  natives: ({ bytes }: { bytes: Uint8Array }) => engine.scriptNatives(bytes),
  names: ({ bytes }: { bytes: Uint8Array }) => engine.scriptNames(bytes),
  shown: () => engine.scriptShown(),
  constants: ({ i }: { i: number }) => engine.scriptConstants(i),
  text: ({ i, names, texts }: { i: number; names: Record<string, string>; texts: Record<string, string> }) => engine.scriptText(i, names, texts),
});

import { Engine } from '../lib/engine';
import { Archives } from '../lib/open';
import { serve } from '../lib/rpc';
import type { HashKey } from '../lib/hash';
import type { ArchiveRef } from '../lib/types';

let engine: Engine;
let archives: Archives;
const files = new Map<number, { size: number; name: string }>();
const stores = new Map<number, number>();

function rgbaResult(r: { width: number; height: number; png: boolean; data: Uint8Array }) {
  const data = r.data.slice();
  return { width: r.width, height: r.height, png: r.png, data: data.buffer };
}

function store(file: number): number {
  const known = stores.get(file);
  if (known !== undefined) return known;
  const f = files.get(file);
  if (!f) throw new Error('this file is no longer open');
  const h = engine.openStore(file, f.size).h;
  stores.set(file, h);
  return h;
}

serve({
  async init({ wasm }: { wasm: WebAssembly.Module }) {
    engine = await Engine.create(wasm);
    archives = new Archives(engine, files);
    return true;
  },
  loadExe: ({ blob }: { blob: Blob }) => engine.loadExe(blob),
  importKey: ({ bytes }: { bytes: Uint8Array }) => engine.keyImport(bytes),
  exportKey: () => (engine.keyInfo() ? engine.keyExport() : null),
  keyInfo: () => engine.keyInfo(),
  exportFieldNames: () => engine.fieldNamesExport(),
  importFieldNames: ({ bytes }: { bytes: Uint8Array }) => engine.fieldNamesImport(bytes),
  metaXml: ({ ref, entry }: { ref: ArchiveRef; entry: number }) => engine.metaXml(archives.open(ref).h, entry),
  metaMatches({ ref, entry, pattern }: { ref: ArchiveRef; entry: number; pattern: RegExp }) {
    const found = engine.metaXml(archives.open(ref).h, entry).matchAll(pattern);
    return [...new Set(Array.from(found, (m) => m[1]))];
  },
  bytesXml: ({ bytes }: { bytes: Uint8Array }) => engine.bytesXml(bytes),
  view: ({ ref, entry }: { ref: ArchiveRef; entry: number }) => engine.view(archives.open(ref).h, entry, true).buffer,
  sound: ({ ref, entry, sound }: { ref: ArchiveRef; entry: number; sound: number }) => engine.sound(archives.open(ref).h, entry, sound).buffer,
  soundBytes: ({ bytes, sound }: { bytes: Uint8Array; sound: number }) => engine.soundBytes(bytes, sound).buffer,
  viewBytes: ({ bytes, name, listSounds }: { bytes: Uint8Array; name: string; listSounds: boolean }) => engine.viewBytes(bytes, name, listSounds).buffer,
  loadNames: ({ text, append }: { text: Uint8Array; append: boolean }) => engine.loadNames(text, append),
  namesReset: () => engine.namesReset(),
  loadNameSource: ({ text, format }: { text: Uint8Array; format: number }) => engine.loadNameSource(text, format),
  namesFinish: () => engine.namesFinish(),
  hashNames: ({ list }: { list: HashKey[] }) => engine.hashNames(list),
  loadTexts: ({ ref }: { ref: ArchiveRef }) => engine.loadTexts(archives.open(ref).h),
  textsOf: ({ list }: { list: number[] }) => engine.textsOf(list),
  addFile({ id, blob, name }: { id: number; blob: Blob; name: string }) {
    engine.setFile(id, blob);
    files.set(id, { size: blob.size, name });
    return true;
  },
  removeFile({ id }: { id: number }) {
    archives.closeFile(id);
    const s = stores.get(id);
    if (s !== undefined) engine.closeStore(s);
    stores.delete(id);
    files.delete(id);
    engine.removeFile(id);
    return true;
  },
  list({ ref }: { ref: ArchiveRef }) {
    return engine.list(archives.open(ref).h);
  },
  read({ ref, entry, raw }: { ref: ArchiveRef; entry: number; raw?: boolean }) {
    const h = archives.open(ref).h;
    return (raw ? engine.readRaw(h, entry) : engine.read(h, entry)).buffer;
  },
  verify: ({ ref }: { ref: ArchiveRef }) => engine.verify(archives.open(ref).h),
  textures: ({ ref, entry }: { ref: ArchiveRef; entry: number }) => engine.textures(archives.open(ref).h, entry),
  textureRgba: ({ ref, entry, t, slice, level }: { ref: ArchiveRef; entry: number; t: number; slice: number; level: number }) =>
    rgbaResult(engine.textureRgba(archives.open(ref).h, entry, t, slice, level)),
  textureDds: ({ ref, entry, t }: { ref: ArchiveRef; entry: number; t: number }) => engine.textureDds(archives.open(ref).h, entry, t).buffer,
  storeList: ({ file }: { file: number }) => engine.storeList(store(file)),
  modelGlb({ ref, entry }: { ref: ArchiveRef; entry: number }) {
    for (const file of files.keys()) if (files.get(file)!.name.toLowerCase().endsWith('.ttpf')) store(file);
    return engine.modelGlb(archives.open(ref).h, entry).buffer;
  },
  storeRgba: ({ file, t, slice, level }: { file: number; t: number; slice: number; level: number }) => rgbaResult(engine.storeRgba(store(file), t, slice, level)),
  videoOpen: ({ ref, entry, bytes }: { ref?: ArchiveRef; entry?: number; bytes?: Uint8Array }) =>
    bytes ? engine.videoOpenBytes(bytes) : engine.videoOpen(archives.open(ref!).h, entry!),
  videoFrameYuv: ({ id, n, limited }: { id: number; n: number; limited: boolean }) => engine.videoFrameYuv(id, n, limited).buffer,
  videoAudio: ({ id, track }: { id: number; track: number }) => engine.videoAudio(id, track).slice().buffer,
  videoClose: ({ id }: { id: number }) => engine.videoClose(id),
  storeDds: ({ file, t }: { file: number; t: number }) => engine.storeDds(store(file), t).buffer,
});

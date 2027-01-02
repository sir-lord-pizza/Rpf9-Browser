import type { HashKey } from './hash';
import type { ArchiveInfo, EntryRow, KeyInfo, ScriptFound, ScriptQuery, StoreTexture, TextureInfo } from './types';
import { instantiate, Wasm, type WasmExports } from './wasm';

interface Exports extends WasmExports {
  load_exe(file: number, size: number): number;
  field_names_export(): number;
  field_names_import(p: number, len: number): number;
  models_start(p: number, len: number, withFiles: number, files: number, filesLen: number): number;
  models_next(): number;
  models_read(h: number, i: number, file: number): number;
  models_finish(): number;
  view_entry(h: number, i: number, listSounds: number): number;
  view_bytes(p: number, len: number, name: number, nameLen: number, listSounds: number): number;
  sound_entry(h: number, i: number, sound: number): number;
  sound_bytes(p: number, len: number, sound: number): number;
  key_export(): number;
  key_import(p: number, len: number): number;
  key_info(): number;
  names_reset(): void;
  load_name_source(p: number, len: number, format: number): number;
  names_finish(): number;
  open_archive(file: number, size: number, label: number, labelLen: number): number;
  open_nested(h: number, i: number): number;
  close_archive(h: number): void;
  list(h: number): number;
  read_entry(h: number, i: number): number;
  script_query(q: number, qLen: number, table: number, tableLen: number): number;
  find_in_script(h: number, i: number, most: number): number;
  find_in_entry(h: number, i: number, text: number, textLen: number, anyCase: number, hashes: number, hashesLen: number, size: number): number;
  read_raw(h: number, i: number): number;
  verify(h: number): number;
  texture_list(h: number, i: number): number;
  texture_rgba(h: number, i: number, t: number, slice: number, level: number): number;
  texture_dds(h: number, i: number, t: number): number;
  ttpf_open(file: number, size: number): number;
  model_glb(h: number, i: number): number;
  ttpf_close(h: number): void;
  ttpf_list(h: number): number;
  ttpf_rgba(h: number, t: number, slice: number, level: number): number;
  ttpf_dds(h: number, t: number): number;
  bink_open(h: number, i: number): number;
  bink_open_bytes(p: number, len: number): number;
  bink_frame_yuv(id: number, n: number, limited: number): number;
  bink_audio(id: number, track: number): number;
  bink_close(id: number): void;
  constants_of(p: number, len: number): number;
  load_texts(h: number): number;
  texts_of(p: number, len: number): number;
  hash_names(p: number, len: number): number;
}

export interface VideoInfo {
  id: number;
  revision: string;
  width: number;
  height: number;
  fpsNum: number;
  fpsDen: number;
  frames: number;
  keyframes: number;
  alpha: boolean;
  audio: { rate: number; channels: number; supported: boolean }[];
}

export interface Rgba {
  width: number;
  height: number;
  png: boolean;
  data: Uint8Array;
}

export class Engine extends Wasm<Exports> {
  private files = new Map<number, Blob>();
  private nextFile = 1_000_000;
  private reader = new FileReaderSync();

  // workers can share one compiled module, which saves time and memory
  static async create(from: string | WebAssembly.Module): Promise<Engine> {
    let e: Engine;
    const env = { js_read: (file: number, off: number, len: number, dst: number) => e.jsRead(file, off, len, dst), js_knows: () => 0 };
    e = new Engine((await instantiate(from, { env })) as unknown as Exports);
    return e;
  }

  private jsRead(file: number, off: number, len: number, dst: number): number {
    const f = this.files.get(file);
    if (!f) return 0;
    const buf = this.reader.readAsArrayBuffer(f.slice(off, off + len));
    new Uint8Array(this.w.memory.buffer, dst, buf.byteLength).set(new Uint8Array(buf));
    return buf.byteLength;
  }

  addFile(blob: Blob): number {
    const id = this.nextFile++;
    this.files.set(id, blob);
    return id;
  }

  setFile(id: number, blob: Blob) {
    this.files.set(id, blob);
  }

  removeFile(id: number) {
    this.files.delete(id);
  }

  loadExe(blob: Blob): KeyInfo {
    const id = this.addFile(blob);
    try {
      return this.json<KeyInfo>(this.w.load_exe(id, blob.size));
    } finally {
      this.removeFile(id);
    }
  }

  fieldNamesExport(): Uint8Array {
    return this.bytes(this.w.field_names_export());
  }

  fieldNamesImport(b: Uint8Array): number {
    return this.json<{ fieldNames: number }>(this.with([b], (p, len) => this.w.field_names_import(p, len))).fieldNames;
  }

  // gives the files to read, one by one with `modelsRead`, and after the last ones nothing
  modelsNext(): { what: string; files: number[] } | null {
    return this.json(this.w.models_next());
  }

  modelsStart(group: string, withFiles: boolean, files: [path: string, hash: string][]) {
    this.json(this.with([group, JSON.stringify(files)], (p, len, f, filesLen) => this.w.models_start(p, len, +withFiles, f, filesLen)));
  }

  modelsRead(h: number, i: number, file: number) {
    this.json(this.w.models_read(h, i, file));
  }

  modelsFinish(): { models: number; json: string; leftOut: string[] } {
    return this.json(this.w.models_finish());
  }

  view(h: number, i: number, listSounds = false): Uint8Array {
    return this.bytes(this.w.view_entry(h, i, listSounds ? 1 : 0));
  }

  sound(h: number, i: number, sound: number): Uint8Array {
    return this.bytes(this.w.sound_entry(h, i, sound));
  }

  soundBytes(b: Uint8Array, sound: number): Uint8Array {
    return this.bytes(this.with([b], (p, len) => this.w.sound_bytes(p, len, sound)));
  }

  viewBytes(b: Uint8Array, name: string, listSounds = false): Uint8Array {
    return this.bytes(this.with([b, name], (p, len, n, nameLen) => this.w.view_bytes(p, len, n, nameLen, listSounds ? 1 : 0)));
  }

  keyExport(): Uint8Array {
    return this.bytes(this.w.key_export());
  }

  keyImport(b: Uint8Array): KeyInfo {
    return this.json<KeyInfo>(this.with([b], (p, len) => this.w.key_import(p, len)));
  }

  keyInfo(): KeyInfo | null {
    return this.json<KeyInfo | null>(this.w.key_info());
  }

  namesReset() {
    this.w.names_reset();
  }

  loadNameSource(text: Uint8Array, format: number): { files: number; hashes: number } {
    return this.json(this.with([text], (p, len) => this.w.load_name_source(p, len, format)));
  }

  namesFinish(): { names: number; hashes: number } {
    return this.json(this.w.names_finish());
  }

  openArchive(file: number, size: number, label: string): ArchiveInfo {
    return this.json(this.with([label], (p, len) => this.w.open_archive(file, size, p, len)));
  }

  openNested(h: number, i: number): ArchiveInfo {
    return this.json<ArchiveInfo>(this.w.open_nested(h, i));
  }

  closeArchive(h: number) {
    this.w.close_archive(h);
  }

  list(h: number): { info: ArchiveInfo; rows: EntryRow[] } {
    return this.json(this.w.list(h));
  }

  read(h: number, i: number): Uint8Array {
    return this.bytes(this.w.read_entry(h, i));
  }

  // the data only comes along when the text is in it, and at is the place of a hash or -1
  find(h: number, i: number, text: Uint8Array, anyCase: boolean, hashes: Uint8Array = new Uint8Array(), size = 0): { size: number; data: Uint8Array | null; at: number } {
    const b = this.bytes(this.with([text, hashes], (p, len, q, hashesLen) => this.w.find_in_entry(h, i, p, len, anyCase ? 1 : 0, q, hashesLen, size)));
    const v = new DataView(b.buffer);
    return { size: v.getUint32(0, true), data: v.getUint32(4, true) ? b.subarray(12) : null, at: v.getUint32(8, true) - 1 };
  }

  scriptQuery(q: ScriptQuery) {
    const { table, ...rest } = q;
    this.json(this.with([JSON.stringify(rest), table], (p, len, q, tableLen) => this.w.script_query(p, len, q, tableLen)));
  }

  findInScript(h: number, i: number, most: number): { size: number; found: ScriptFound[]; more: boolean } {
    return this.json(this.w.find_in_script(h, i, most));
  }

  readRaw(h: number, i: number): Uint8Array {
    return this.bytes(this.w.read_raw(h, i));
  }

  verify(h: number): { ok: boolean; problems: string[]; notes: string[] } {
    return this.json(this.w.verify(h));
  }

  textures(h: number, i: number): TextureInfo[] {
    return this.json(this.w.texture_list(h, i));
  }

  textureRgba(h: number, i: number, t: number, slice: number, level: number): Rgba {
    return toRgba(this.bytes(this.w.texture_rgba(h, i, t, slice, level)));
  }

  textureDds(h: number, i: number, t: number): Uint8Array {
    return this.bytes(this.w.texture_dds(h, i, t));
  }

  modelGlb(h: number, i: number): Uint8Array {
    return this.bytes(this.w.model_glb(h, i));
  }

  openStore(file: number, size: number): { h: number; textures: number } {
    return this.json(this.w.ttpf_open(file, size));
  }

  closeStore(h: number) {
    this.w.ttpf_close(h);
  }

  storeList(h: number): StoreTexture[] {
    return this.json(this.w.ttpf_list(h));
  }

  storeRgba(h: number, t: number, slice: number, level: number): Rgba {
    return toRgba(this.bytes(this.w.ttpf_rgba(h, t, slice, level)));
  }

  storeDds(h: number, t: number): Uint8Array {
    return this.bytes(this.w.ttpf_dds(h, t));
  }

  videoOpen(h: number, i: number): VideoInfo {
    return this.json(this.w.bink_open(h, i));
  }

  videoOpenBytes(b: Uint8Array): VideoInfo {
    return this.json(this.with([b], (p, len) => this.w.bink_open_bytes(p, len)));
  }

  videoFrameYuv(id: number, n: number, limited: boolean): Uint8Array {
    return this.bytes(this.w.bink_frame_yuv(id, n, limited ? 1 : 0));
  }

  videoAudio(id: number, track: number): Uint8Array {
    return this.bytes(this.w.bink_audio(id, track));
  }

  videoClose(id: number) {
    this.w.bink_close(id);
  }

  // the numbers in a script that can be a hash
  constantsOf(b: Uint8Array): HashKey[] {
    return this.json(this.with([b], (p, len) => this.w.constants_of(p, len)));
  }

  loadTexts(h: number): number {
    return this.json(this.w.load_texts(h));
  }

  textsOf(list: number[]): Record<string, string> {
    return this.json(this.with([JSON.stringify(list)], (p, len) => this.w.texts_of(p, len)));
  }

  hashNames(list: HashKey[]): Record<string, string> {
    return this.json(this.with([JSON.stringify(list)], (p, len) => this.w.hash_names(p, len)));
  }
}

function toRgba(b: Uint8Array): Rgba {
  const dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
  return { width: dv.getUint32(0, true), height: dv.getUint32(4, true), png: dv.getUint32(8, true) === 1, data: b.subarray(12) };
}

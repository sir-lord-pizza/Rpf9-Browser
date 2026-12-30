import type { HashKey } from './hash';
import type { ArchiveInfo, EntryRow, KeyInfo, ScriptFound, ScriptQuery, StoreTexture, TextureInfo } from './types';

interface Exports {
  memory: WebAssembly.Memory;
  alloc(len: number): number;
  dealloc(p: number, len: number): void;
  out_ptr(): number;
  out_len(): number;
  out_free(): void;
  load_exe(file: number, size: number): number;
  field_names_export(): number;
  field_names_import(p: number, len: number): number;
  meta_xml(h: number, i: number): number;
  bytes_xml(p: number, len: number): number;
  view_entry(h: number, i: number): number;
  view_bytes(p: number, len: number, name: number, nameLen: number): number;
  key_export(): number;
  key_import(p: number, len: number): number;
  key_info(): number;
  load_names(p: number, len: number, append: number): number;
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
  script_add(h: number, i: number, name: number, nameLen: number): number;
  script_add_bytes(p: number, len: number, name: number, nameLen: number): number;
  script_finish(): number;
  script_natives(p: number, len: number): number;
  script_names(p: number, len: number): number;
  script_shown(): number;
  script_constants(i: number): number;
  constants_of(p: number, len: number): number;
  script_text(i: number, names: number, len: number, texts: number, textsLen: number): number;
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

export interface ScriptInfo {
  programs: number;
  called: number;
}

export type NativesResult = 'used' | 'invalid' | 'other';

export interface Rgba {
  width: number;
  height: number;
  png: boolean;
  data: Uint8Array;
}

export class Engine {
  private w!: Exports;
  private files = new Map<number, Blob>();
  private nextFile = 1_000_000;
  private reader = new FileReaderSync();

  // workers can share one compiled module, which saves time and memory
  static async create(from: string | WebAssembly.Module): Promise<Engine> {
    const e = new Engine();
    const imports = {
      env: { js_read: (file: number, off: number, len: number, dst: number) => e.jsRead(file, off, len, dst) },
    };
    const instance = typeof from === 'string' ? (await WebAssembly.instantiateStreaming(fetch(from), imports)).instance : await WebAssembly.instantiate(from, imports);
    e.w = instance.exports as unknown as Exports;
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

  private bytes(): Uint8Array {
    const b = new Uint8Array(this.w.memory.buffer, this.w.out_ptr(), this.w.out_len()).slice();
    this.w.out_free();
    return b;
  }

  private text(): string {
    return new TextDecoder().decode(this.bytes());
  }

  private call(r: number) {
    if (r !== 0) throw new Error(this.text());
  }

  private json<T>(r: number): T {
    this.call(r);
    return JSON.parse(this.text()) as T;
  }

  private buf(r: number): Uint8Array {
    this.call(r);
    return this.bytes();
  }

  private put(b: Uint8Array): [number, number] {
    const p = this.w.alloc(b.length);
    new Uint8Array(this.w.memory.buffer, p, b.length).set(b);
    return [p, b.length];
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
    return this.buf(this.w.field_names_export());
  }

  fieldNamesImport(b: Uint8Array): number {
    return this.json<{ fieldNames: number }>(this.w.field_names_import(...this.put(b))).fieldNames;
  }

  metaXml(h: number, i: number): string {
    return new TextDecoder().decode(this.buf(this.w.meta_xml(h, i)));
  }

  view(h: number, i: number): Uint8Array {
    return this.buf(this.w.view_entry(h, i));
  }

  viewBytes(b: Uint8Array, name: string): Uint8Array {
    const [p, l] = this.put(b);
    const [np, nl] = this.put(new TextEncoder().encode(name));
    return this.buf(this.w.view_bytes(p, l, np, nl));
  }

  bytesXml(b: Uint8Array): string {
    return new TextDecoder().decode(this.buf(this.w.bytes_xml(...this.put(b))));
  }

  keyExport(): Uint8Array {
    return this.buf(this.w.key_export());
  }

  keyImport(b: Uint8Array): KeyInfo {
    return this.json<KeyInfo>(this.w.key_import(...this.put(b)));
  }

  keyInfo(): KeyInfo | null {
    return this.json<KeyInfo | null>(this.w.key_info());
  }

  loadNames(text: Uint8Array, append: boolean): number {
    return this.json<{ names: number }>(this.w.load_names(...this.put(text), append ? 1 : 0)).names;
  }

  namesReset() {
    this.w.names_reset();
  }

  loadNameSource(text: Uint8Array, format: number): { files: number; hashes: number } {
    return this.json(this.w.load_name_source(...this.put(text), format));
  }

  namesFinish(): { names: number; hashes: number } {
    return this.json(this.w.names_finish());
  }

  openArchive(file: number, size: number, label: string): ArchiveInfo {
    const [p, l] = this.put(new TextEncoder().encode(label));
    return this.json<ArchiveInfo>(this.w.open_archive(file, size, p, l));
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
    return this.buf(this.w.read_entry(h, i));
  }

  // the data only comes along when the text is in it, and at is the place of a hash or -1
  find(h: number, i: number, text: Uint8Array, anyCase: boolean, hashes: Uint8Array = new Uint8Array(), size = 0): { size: number; data: Uint8Array | null; at: number } {
    this.call(this.w.find_in_entry(h, i, ...this.put(text), anyCase ? 1 : 0, ...this.put(hashes), size));
    const b = this.bytes();
    const v = new DataView(b.buffer);
    return { size: v.getUint32(0, true), data: v.getUint32(4, true) ? b.subarray(12) : null, at: v.getUint32(8, true) - 1 };
  }

  scriptQuery(q: ScriptQuery) {
    const { table, ...rest } = q;
    this.json(this.w.script_query(...this.putText(JSON.stringify(rest)), ...this.putText(table)));
  }

  findInScript(h: number, i: number, most: number): { size: number; found: ScriptFound[]; more: boolean } {
    return this.json(this.w.find_in_script(h, i, most));
  }

  get memory(): number {
    return this.w.memory.buffer.byteLength;
  }

  readRaw(h: number, i: number): Uint8Array {
    return this.buf(this.w.read_raw(h, i));
  }

  verify(h: number): { ok: boolean; problems: string[]; notes: string[] } {
    return this.json(this.w.verify(h));
  }

  textures(h: number, i: number): TextureInfo[] {
    return this.json(this.w.texture_list(h, i));
  }

  textureRgba(h: number, i: number, t: number, slice: number, level: number): Rgba {
    return toRgba(this.buf(this.w.texture_rgba(h, i, t, slice, level)));
  }

  textureDds(h: number, i: number, t: number): Uint8Array {
    return this.buf(this.w.texture_dds(h, i, t));
  }

  modelGlb(h: number, i: number): Uint8Array {
    return this.buf(this.w.model_glb(h, i));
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
    return toRgba(this.buf(this.w.ttpf_rgba(h, t, slice, level)));
  }

  storeDds(h: number, t: number): Uint8Array {
    return this.buf(this.w.ttpf_dds(h, t));
  }

  videoOpen(h: number, i: number): VideoInfo {
    return this.json(this.w.bink_open(h, i));
  }

  videoOpenBytes(b: Uint8Array): VideoInfo {
    return this.json(this.w.bink_open_bytes(...this.put(b)));
  }

  videoFrameYuv(id: number, n: number, limited: boolean): Uint8Array {
    return this.buf(this.w.bink_frame_yuv(id, n, limited ? 1 : 0));
  }

  videoAudio(id: number, track: number): Uint8Array {
    return this.buf(this.w.bink_audio(id, track));
  }

  videoClose(id: number) {
    this.w.bink_close(id);
  }

  private putText(s: string): [number, number] {
    return this.put(new TextEncoder().encode(s));
  }

  scriptAdd(h: number, i: number, name: string) {
    this.json(this.w.script_add(h, i, ...this.putText(name)));
  }

  scriptAddBytes(b: Uint8Array, name: string) {
    const [p, l] = this.put(b);
    this.json(this.w.script_add_bytes(p, l, ...this.putText(name)));
  }

  scriptFinish(): ScriptInfo {
    return this.json(this.w.script_finish());
  }

  scriptNatives(table: Uint8Array): NativesResult {
    return this.json(this.w.script_natives(...this.put(table)));
  }

  scriptNames(list: Uint8Array): number {
    return this.json(this.w.script_names(...this.put(list)));
  }

  scriptShown(): (string | null)[] {
    return this.json(this.w.script_shown());
  }

  scriptConstants(i: number): HashKey[] {
    return this.json(this.w.script_constants(i));
  }

  // the numbers in a script that can be a hash
  constantsOf(b: Uint8Array): HashKey[] {
    const [p, len] = this.put(b);
    const out = this.json<HashKey[]>(this.w.constants_of(p, len));
    this.w.dealloc(p, len);
    return out;
  }

  scriptText(i: number, names: Record<string, string>, texts: Record<string, string> = {}): Uint8Array {
    return this.buf(this.w.script_text(i, ...this.putText(JSON.stringify(names)), ...this.putText(JSON.stringify(texts))));
  }

  loadTexts(h: number): number {
    return this.json(this.w.load_texts(h));
  }

  textsOf(list: number[]): Record<string, string> {
    return this.json(this.w.texts_of(...this.putText(JSON.stringify(list))));
  }

  hashNames(list: HashKey[]): Record<string, string> {
    return this.json(this.w.hash_names(...this.putText(JSON.stringify(list))));
  }
}

function toRgba(b: Uint8Array): Rgba {
  const dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
  return { width: dv.getUint32(0, true), height: dv.getUint32(4, true), png: dv.getUint32(8, true) === 1, data: b.subarray(12) };
}

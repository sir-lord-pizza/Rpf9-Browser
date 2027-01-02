import type { Link } from './codelinks';
import type { Info, Op, Piece, Rect, Thing } from './gfx/types';
import type { HashText } from './hashtext';
import type { NativeRow } from './natives';
import type { ModelGroup } from './types';
import { instantiate, Wasm, type WasmExports } from './wasm';

interface Exports extends WasmExports {
  menu_open(p: number, len: number): number;
  menu_close(h: number): void;
  menu_other(h: number, i: number): number;
  menu_thing(h: number, id: number): number;
  menu_bounds(h: number, id: number, inner: number, every: number): number;
  menu_frame(h: number, id: number, frame: number, inner: number): number;
  menu_pieces(h: number, id: number, ratio: number): number;
  menu_glyph(h: number, id: number, i: number): number;
  menu_svg(h: number, id: number, ratio: number): number;
  code_link(p: number, len: number, column: number): number;
  code_function(p: number, len: number, at: number): number;
  code_type(p: number, len: number, name: number, nameLen: number): number;
  code_values(p: number, len: number, name: number, nameLen: number, pos: number): number;
  code_heads(p: number, len: number): number;
  code_around(p: number, len: number, at: number): number;
  code_methods(p: number, len: number): number;
  code_word(p: number, len: number): number;
  code_notes(p: number, len: number): number;
  hash_text(p: number, len: number): number;
  natives_reset(): void;
  natives_add(p: number, len: number, source: number, sourceLen: number): void;
  natives_rows(): number;
  models_folders(p: number, len: number, withFiles: number): number;
}

export interface Method {
  // its place in the game
  at: number;
  from: number;
  to: number;
}

// the main screen of a menu has no number
const numberOf = (id: number | null) => id ?? -1;

// the Rust code that the page itself uses, for answers that it needs at once
export class Viewer extends Wasm<Exports> {
  static async create(from: string | WebAssembly.Module): Promise<Viewer> {
    let v: Viewer;
    const js_knows = (kind: number, p: number, len: number) => +v.knows[kind](new TextDecoder().decode(new Uint8Array(v.w.memory.buffer, p, len)));
    v = new Viewer((await instantiate(from, { env: { js_read: () => 0, js_knows } })) as unknown as Exports);
    return v;
  }

  // if there is a script, or a type, with a name
  private knows: ((name: string) => boolean)[] = [];

  openMenu(data: Uint8Array): Info {
    return this.json(this.with([data], (p, len) => this.w.menu_open(p, len)));
  }

  closeMenu(menu: number) {
    this.w.menu_close(menu);
  }

  other(menu: number, i: number): Uint8Array {
    return this.bytes(this.w.menu_other(menu, i));
  }

  thing(menu: number, id: number | null): Thing {
    return this.json(this.w.menu_thing(menu, numberOf(id)));
  }

  bounds(menu: number, id: number | null, inner: boolean, every: boolean): Rect | null {
    return this.json(this.w.menu_bounds(menu, numberOf(id), +inner, +every));
  }

  frame(menu: number, id: number | null, frame: number, inner: number | null): Op[] {
    return this.json(this.w.menu_frame(menu, numberOf(id), frame, inner ?? -1));
  }

  pieces(menu: number, id: number, ratio: number): Piece[] {
    return this.json(this.w.menu_pieces(menu, id, ratio));
  }

  glyph(menu: number, id: number, i: number): string {
    return this.string(this.w.menu_glyph(menu, id, i));
  }

  svg(menu: number, id: number, ratio: number): string {
    return this.string(this.w.menu_svg(menu, id, ratio));
  }

  linkAt(line: string, column: number, isScript: (name: string) => boolean, isType: (name: string) => boolean): Link | null {
    this.knows = [isScript, isType];
    return this.json(this.with([line], (p, len) => this.w.code_link(p, len, column)));
  }

  functionPlace(code: string, at: number): number | null {
    return this.json(this.with([code], (p, len) => this.w.code_function(p, len, at)));
  }

  typePlace(code: string, name: string): number | null {
    return this.json(this.with([code, name], (p, len, n, nameLen) => this.w.code_type(p, len, n, nameLen)));
  }

  // where a value is made. From there, the places that change it
  valuePlaces(code: string, name: string, pos: number): number[] {
    return this.json(this.with([code, name], (p, len, n, nameLen) => this.w.code_values(p, len, n, nameLen, pos)));
  }

  // what a word means that the game does not have, and that the decompiler had to make
  explain(word: string): string | null {
    return this.json(this.with([word], (p, len) => this.w.code_word(p, len)));
  }

  // what words mean and the other names of natives, as a comment for the top of a file
  notes(code: string): string {
    return this.string(this.with([code], (p, len) => this.w.code_notes(p, len)));
  }

  hashText(text: string): HashText | null {
    return this.json(this.with([text], (p, len) => this.w.hash_text(p, len)));
  }

  // joins these lists to one, which `notes` uses too
  natives(lists: { label: string; bytes: Uint8Array }[]): NativeRow[] {
    this.w.natives_reset();
    for (const { label, bytes } of lists) this.with([bytes, label], (p, len, source, sourceLen) => this.w.natives_add(p, len, source, sourceLen));
    return this.json(this.w.natives_rows());
  }

  // the folders and archives that a list of models needs
  modelFolders(group: ModelGroup, withFiles: boolean): string[] {
    return this.json(this.with([group], (p, len) => this.w.models_folders(p, len, +withFiles)));
  }

  // the functions in the order of the text, and where the line starts that names them
  heads(code: string): { at: number; index: number }[] {
    return this.json(this.with([code], (p, len) => this.w.code_heads(p, len)));
  }

  // the function that holds an instruction
  functionAround(code: string, at: number): Method | null {
    return this.json(this.with([code], (p, len) => this.w.code_around(p, len, at)));
  }

  methods(code: string): Method[] {
    return this.json(this.with([code], (p, len) => this.w.code_methods(p, len)));
  }
}

let ready: Viewer | undefined;

export async function loadViewer(wasm: string | WebAssembly.Module) {
  ready = await Viewer.create(wasm);
}

export function viewer(): Viewer {
  if (!ready) throw new Error('The page is not ready yet.');
  return ready;
}

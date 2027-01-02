import type { Info, Op, Piece, Rect, Thing } from './gfx/types';
import { instantiate, Wasm, type WasmExports } from './wasm';

interface Exports extends WasmExports {
  menu_open(p: number, len: number): number;
  menu_other(h: number, i: number): number;
  menu_thing(h: number, id: number): number;
  menu_bounds(h: number, id: number, inner: number, every: number): number;
  menu_frame(h: number, id: number, frame: number, inner: number): number;
  menu_pieces(h: number, id: number, ratio: number): number;
  menu_glyph(h: number, id: number, i: number): number;
  menu_svg(h: number, id: number, ratio: number): number;
}

// the main screen of a menu has no number
const numberOf = (id: number | null) => id ?? -1;

// the Rust code that the page itself uses, for answers that it needs at once
export class Viewer extends Wasm<Exports> {
  static async create(from: string | WebAssembly.Module): Promise<Viewer> {
    return new Viewer((await instantiate(from, { env: { js_read: () => 0 } })) as unknown as Exports);
  }

  openMenu(data: Uint8Array): Info {
    return this.json(this.with([data], (p, len) => this.w.menu_open(p, len)));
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
}

let ready: Viewer | undefined;

export async function loadViewer(wasm: WebAssembly.Module) {
  ready = await Viewer.create(wasm);
}

export function viewer(): Viewer {
  if (!ready) throw new Error('The page is not ready yet.');
  return ready;
}

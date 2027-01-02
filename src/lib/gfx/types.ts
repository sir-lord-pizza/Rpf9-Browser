// what the Rust code says about a menu, see crates/rpfweb/src/menus.rs
export type Matrix = [a: number, b: number, c: number, d: number, x: number, y: number];
export type Rgba = [r: number, g: number, b: number, a: number];
export type At = [x: number, y: number];

export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface ColorChange {
  mul: Rgba;
  add: Rgba;
}

export interface Label {
  frame: number;
  name: string;
}

interface Base {
  id: number;
  name: string;
  uses: number[];
}
export interface Picture extends Base {
  kind: 'picture';
  file: string;
  width: number;
  height: number;
}
export interface TextField extends Base {
  kind: 'text';
  bounds: Rect;
  text: string;
  font: string;
  height: number;
  color: Rgba;
  align: 'left' | 'right' | 'center';
}
export interface Font extends Base {
  kind: 'font';
  codes: number[];
}
export type Character = (Base & { kind: 'shape' | 'morph' }) | (Base & { kind: 'sprite'; labels: Label[] }) | Picture | TextField | Font;

export interface ScriptFile {
  name: string;
  folder: string;
  full: string;
  base: string;
  // functions that show as instructions, because they could not be turned into code
  listed: number;
  text: string;
  instructions: string;
}

export interface Info {
  handle: number;
  stage: Rect;
  rate: number;
  labels: Label[];
  characters: Character[];
  classes: Record<string, number>;
  mainClass: string;
  problems: string[];
  others: { kind: number; name: string; index: number; id: number | null; size: number }[];
  scripts: ScriptFile[];
}

export interface Thing {
  frames: number;
  // of this one and every clip inside it
  longest: number;
  // clips often wait in an empty frame
  first: number;
  // the pictures to draw it
  needs: number[];
}

export type Stop = [at: number, color: Rgba];
export type Fill =
  | { kind: 'solid'; color: Rgba }
  | { kind: 'picture'; id: number; matrix: Matrix; repeats: boolean }
  | { kind: 'linear'; from: At; to: At; stops: Stop[] }
  | { kind: 'radial'; focus: At; middle: At; size: number; stops: Stop[] };

export interface Piece {
  path: string;
  fill: Fill;
  // for a line along the path, and not for what is inside it
  line: { width: number; cap: CanvasLineCap; join: CanvasLineJoin; miter: number } | null;
}

export type Op =
  | { kind: 'shape'; id: number; ratio: number; at: Matrix; change: ColorChange | null }
  | { kind: 'picture' | 'text'; id: number; at: Matrix; change: ColorChange | null }
  | { kind: 'masked'; inside: Op[]; mask: Op[] };

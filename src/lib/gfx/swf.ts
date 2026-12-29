export type Matrix = [a: number, b: number, c: number, d: number, x: number, y: number];
export type Rgba = [r: number, g: number, b: number, a: number];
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

export interface Gradient {
  kind: 'linear' | 'radial';
  matrix: Matrix;
  stops: { at: number; color: Rgba }[];
  focus: number;
}
export type Fill = { kind: 'solid'; color: Rgba } | Gradient | { kind: 'picture'; id: number; matrix: Matrix; repeat: boolean; smooth: boolean };
export interface Line {
  width: number;
  fill: Fill;
  cap: 'round' | 'butt' | 'square';
  join: 'round' | 'bevel' | 'miter';
  miter: number;
}
// cx and cy are the control point of a curve. A straight edge has it in the middle
export interface Edge {
  x0: number;
  y0: number;
  cx: number;
  cy: number;
  x1: number;
  y1: number;
  curve: boolean;
  left: number;
  right: number;
  line: number;
}
export interface EdgeGroup {
  fills: Fill[];
  lines: Line[];
  edges: Edge[];
}

export interface Place {
  depth: number;
  move: boolean;
  id?: number;
  className?: string;
  matrix?: Matrix;
  color?: ColorChange;
  ratio?: number;
  name?: string;
  clip?: number;
  blend?: number;
  visible?: boolean;
  filters?: string[];
}
export type Step = { kind: 'place'; place: Place } | { kind: 'remove'; depth: number };
export interface Timeline {
  frames: Step[][];
  labels: { frame: number; name: string }[];
}

interface Base {
  id: number;
  name: string;
  size: number;
}
export interface Shape extends Base {
  kind: 'shape';
  bounds: Rect;
  groups: EdgeGroup[];
}
export interface Morph extends Base {
  kind: 'morph';
  bounds: Rect;
  endBounds: Rect;
  start: EdgeGroup;
  end: EdgeGroup;
}
export interface Sprite extends Base {
  kind: 'sprite';
  timeline: Timeline;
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
  align: 'left' | 'right' | 'center' | 'justify';
  multiline: boolean;
  html: boolean;
  variable: string;
}
export interface Font extends Base {
  kind: 'font';
  bold: boolean;
  italic: boolean;
  codes: number[];
  em: number;
  glyph(index: number): EdgeGroup[];
  advances: number[];
}
export type Character = Shape | Morph | Sprite | Picture | TextField | Font;

export interface OtherTag {
  kind: number;
  index: number;
  data: Uint8Array;
  id?: number;
}

export interface Movie {
  version: number;
  stage: Rect;
  rate: number;
  background: Rgba | null;
  timeline: Timeline;
  characters: Map<number, Character>;
  classes: Map<string, number>;
  mainClass: string;
  code: { name: string; data: Uint8Array }[];
  others: OtherTag[];
  problems: string[];
}

const IDENTITY: Matrix = [1, 0, 0, 1, 0, 0];
const TWIPS = 20;

export class Reader {
  at = 0;
  private bit = 0;
  private view: DataView;

  constructor(readonly d: Uint8Array) {
    this.view = new DataView(d.buffer, d.byteOffset, d.byteLength);
  }

  get left() {
    return this.d.length - this.at;
  }
  align() {
    if (this.bit) {
      this.bit = 0;
      this.at++;
    }
  }
  private step(n: number) {
    this.align();
    const at = this.at;
    this.at += n;
    return at;
  }
  u8 = () => this.view.getUint8(this.step(1));
  u16 = () => this.view.getUint16(this.step(2), true);
  s16 = () => this.view.getInt16(this.step(2), true);
  u32 = () => this.view.getUint32(this.step(4), true);
  bytes(n: number) {
    const at = this.step(n);
    if (n < 0 || this.at > this.d.length) throw new Error('it ends too early');
    return this.d.subarray(at, at + n);
  }
  bits(n: number): number {
    let v = 0;
    for (let i = 0; i < n; i++) {
      if (this.at >= this.d.length) throw new Error('it ends too early');
      v = v * 2 + ((this.d[this.at] >> (7 - this.bit)) & 1);
      if (++this.bit === 8) {
        this.bit = 0;
        this.at++;
      }
    }
    return v;
  }
  flag = () => this.bits(1) === 1;
  sbits(n: number): number {
    const v = this.bits(n);
    return n && v >= 2 ** (n - 1) ? v - 2 ** n : v;
  }
  text(): string {
    this.align();
    const end = this.d.indexOf(0, this.at);
    if (end < 0) throw new Error('a text does not end');
    const s = new TextDecoder().decode(this.d.subarray(this.at, end));
    this.at = end + 1;
    return s;
  }
  shortText = () => new TextDecoder().decode(this.bytes(this.u8())).replace(/\0$/, '');

  rect(): Rect {
    this.align();
    const n = this.bits(5);
    const [x0, x1, y0, y1] = [this.sbits(n), this.sbits(n), this.sbits(n), this.sbits(n)].map((v) => v / TWIPS);
    this.align();
    return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
  }
  matrix(): Matrix {
    this.align();
    const m: Matrix = [...IDENTITY];
    if (this.flag()) {
      const n = this.bits(5);
      m[0] = this.sbits(n) / 65536;
      m[3] = this.sbits(n) / 65536;
    }
    if (this.flag()) {
      const n = this.bits(5);
      m[1] = this.sbits(n) / 65536;
      m[2] = this.sbits(n) / 65536;
    }
    const n = this.bits(5);
    m[4] = this.sbits(n) / TWIPS;
    m[5] = this.sbits(n) / TWIPS;
    this.align();
    return m;
  }
  color(alpha: boolean): Rgba {
    return [this.u8(), this.u8(), this.u8(), alpha ? this.u8() / 255 : 1];
  }
  colorChange(alpha: boolean): ColorChange {
    this.align();
    const [add, mul] = [this.flag(), this.flag()];
    const n = this.bits(4);
    const four = (scale: number, none: number): Rgba => [this.sbits(n) / scale, this.sbits(n) / scale, this.sbits(n) / scale, alpha ? this.sbits(n) / scale : none];
    const out: ColorChange = { mul: mul ? four(256, 1) : [1, 1, 1, 1], add: add ? four(1, 0) : [0, 0, 0, 0] };
    this.align();
    return out;
  }
}

function gradient(r: Reader, kind: number, alpha: boolean): Gradient {
  const matrix = r.matrix();
  const n = r.u8() & 15;
  const stops = Array.from({ length: n }, () => ({ at: r.u8() / 255, color: r.color(alpha) }));
  return { kind: kind === 0x10 ? 'linear' : 'radial', matrix, stops, focus: kind === 0x13 ? r.s16() / 256 : 0 };
}

function fill(r: Reader, alpha: boolean): Fill {
  const kind = r.u8();
  if (kind === 0) return { kind: 'solid', color: r.color(alpha) };
  if (kind === 0x10 || kind === 0x12 || kind === 0x13) return gradient(r, kind, alpha);
  if (kind >= 0x40 && kind <= 0x43) return { kind: 'picture', id: r.u16(), matrix: r.matrix(), repeat: !(kind & 1), smooth: kind < 0x42 };
  throw new Error(`a fill of unknown kind ${kind}`);
}

const CAPS = ['round', 'butt', 'square', 'round'] as const;
const JOINS = ['round', 'bevel', 'miter', 'round'] as const;

function lineFlags(r: Reader) {
  const cap = CAPS[r.bits(2)];
  const join = JOINS[r.bits(2)];
  const hasFill = r.flag();
  r.bits(11);
  return { cap, join, hasFill, miter: join === 'miter' ? r.u16() / 256 : 3 };
}

function styles(r: Reader, version: number) {
  const many = () => {
    const n = r.u8();
    return n === 255 && version > 1 ? r.u16() : n;
  };
  const alpha = version > 2;
  const fills = Array.from({ length: many() }, () => fill(r, alpha));
  const lines = Array.from({ length: many() }, (): Line => {
    const width = r.u16() / TWIPS;
    if (version < 4) return { width, fill: { kind: 'solid', color: r.color(alpha) }, cap: 'round', join: 'round', miter: 3 };
    const { hasFill, ...rest } = lineFlags(r);
    return { width, ...rest, fill: hasFill ? fill(r, true) : { kind: 'solid', color: r.color(true) } };
  });
  return { fills, lines };
}

// version 0 has no styles of its own: glyphs, and the end of a morph
function edges(r: Reader, version: number, first: { fills: Fill[]; lines: Line[] }, unit = TWIPS): EdgeGroup[] {
  r.align();
  let group: EdgeGroup = { ...first, edges: [] };
  const groups = [group];
  let [fillBits, lineBits] = [r.bits(4), r.bits(4)];
  let [x, y, left, right, line] = [0, 0, 0, 0, 0];
  for (;;) {
    if (!r.flag()) {
      const what = r.bits(5);
      if (!what) break;
      if (what & 1) {
        const n = r.bits(5);
        x = r.sbits(n);
        y = r.sbits(n);
      }
      if (what & 2) left = r.bits(fillBits);
      if (what & 4) right = r.bits(fillBits);
      if (what & 8) line = r.bits(lineBits);
      if (what & 16) {
        group = { ...styles(r, version), edges: [] };
        groups.push(group);
        r.align();
        [fillBits, lineBits] = [r.bits(4), r.bits(4)];
      }
      continue;
    }
    const [x0, y0] = [x, y];
    const straight = r.flag();
    const n = r.bits(4) + 2;
    let [cx, cy] = [0, 0];
    if (straight) {
      if (r.flag()) {
        x += r.sbits(n);
        y += r.sbits(n);
      } else if (r.flag()) y += r.sbits(n);
      else x += r.sbits(n);
      [cx, cy] = [(x0 + x) / 2, (y0 + y) / 2];
    } else {
      cx = x + r.sbits(n);
      cy = y + r.sbits(n);
      x = cx + r.sbits(n);
      y = cy + r.sbits(n);
    }
    group.edges.push({ x0: x0 / unit, y0: y0 / unit, cx: cx / unit, cy: cy / unit, x1: x / unit, y1: y / unit, curve: !straight, left, right, line });
  }
  r.align();
  return groups;
}

const SHAPES: Record<number, number> = { 2: 1, 22: 2, 32: 3, 83: 4 };

function shape(r: Reader, tag: number, base: Base): Shape {
  const version = SHAPES[tag];
  const bounds = r.rect();
  if (version === 4) {
    r.rect();
    r.u8();
  }
  return { ...base, kind: 'shape', bounds, groups: edges(r, version, styles(r, version)) };
}

function morph(r: Reader, tag: number, base: Base): Morph {
  const bounds = r.rect();
  const endBounds = r.rect();
  if (tag === 84) {
    r.rect();
    r.rect();
    r.u8();
  }
  const offset = r.u32();
  const endAt = r.at + offset;
  const many = () => {
    const n = r.u8();
    return n === 255 ? r.u16() : n;
  };
  const pair = (): [Fill, Fill] => {
    const kind = r.u8();
    if (kind === 0) return [{ kind: 'solid', color: r.color(true) }, { kind: 'solid', color: r.color(true) }];
    if (kind === 0x10 || kind === 0x12 || kind === 0x13) {
      const [m0, m1] = [r.matrix(), r.matrix()];
      const stops = Array.from({ length: r.u8() & 15 }, () => [{ at: r.u8() / 255, color: r.color(true) }, { at: r.u8() / 255, color: r.color(true) }]);
      const focus = kind === 0x13 ? [r.s16() / 256, r.s16() / 256] : [0, 0];
      const one = (m: Matrix, i: number): Gradient => ({ kind: kind === 0x10 ? 'linear' : 'radial', matrix: m, stops: stops.map((s) => s[i]), focus: focus[i] });
      return [one(m0, 0), one(m1, 1)];
    }
    if (kind < 0x40 || kind > 0x43) throw new Error(`a fill of unknown kind ${kind}`);
    const id = r.u16();
    const one = (matrix: Matrix): Fill => ({ kind: 'picture', id, matrix, repeat: !(kind & 1), smooth: kind < 0x42 });
    return [one(r.matrix()), one(r.matrix())];
  };
  const fills = Array.from({ length: many() }, pair);
  const lines = Array.from({ length: many() }, (): [Line, Line] => {
    const [w0, w1] = [r.u16() / TWIPS, r.u16() / TWIPS];
    const { hasFill, ...rest } = tag === 84 ? lineFlags(r) : { hasFill: false, cap: 'round' as const, join: 'round' as const, miter: 3 };
    const [f0, f1] = hasFill ? pair() : [r.color(true), r.color(true)].map((color): Fill => ({ kind: 'solid', color }));
    return [
      { width: w0, ...rest, fill: f0 },
      { width: w1, ...rest, fill: f1 },
    ];
  });
  const side = (i: 0 | 1) => ({ fills: fills.map((f) => f[i]), lines: lines.map((l) => l[i]) });
  const [start] = edges(r, 0, side(0));
  r.align();
  r.at = endAt;
  const [end] = edges(r, 0, side(1));
  return { ...base, kind: 'morph', bounds, endBounds, start, end };
}

const FILTERS: [string, (r: Reader) => number][] = [
  ['Drop shadow', () => 23],
  ['Blur', () => 9],
  ['Glow', () => 15],
  ['Bevel', () => 27],
  ['Gradient glow', (r) => 1 + r.d[r.at] * 5 + 19],
  ['Convolution', (r) => 2 + 8 + r.d[r.at] * r.d[r.at + 1] * 4 + 5],
  ['Color matrix', () => 80],
  ['Gradient bevel', (r) => 1 + r.d[r.at] * 5 + 19],
];

function place(r: Reader, tag: number): Place {
  if (tag === 4) {
    const id = r.u16();
    const out: Place = { id, depth: r.u16(), move: false, matrix: r.matrix() };
    if (r.left > 0) out.color = r.colorChange(false);
    return out;
  }
  const f = r.u8();
  const g = tag === 70 ? r.u8() : 0;
  const out: Place = { depth: r.u16(), move: !!(f & 1) };
  if (g & 8) out.className = r.text();
  if (f & 2) out.id = r.u16();
  if (f & 4) out.matrix = r.matrix();
  if (f & 8) out.color = r.colorChange(true);
  if (f & 16) out.ratio = r.u16() / 65535;
  if (f & 32) out.name = r.text();
  if (f & 64) out.clip = r.u16();
  if (g & 1) {
    out.filters = Array.from({ length: r.u8() }, () => {
      const filter = FILTERS[r.u8()];
      if (!filter) throw new Error('an unknown filter');
      r.bytes(filter[1](r));
      return filter[0];
    });
  }
  if (g & 2) out.blend = r.u8();
  if (g & 4) r.u8();
  // some programs only write this for a hidden object, and leave out the value
  if (g & 32) out.visible = r.left > 0 && r.u8() !== 0;
  return out;
}

function font(r: Reader, base: Base): Font {
  const f = r.u8();
  r.u8();
  const name = r.shortText();
  const n = r.u16();
  const table = r.at;
  const wide = !!(f & 8);
  const offsets = Array.from({ length: n + 1 }, () => (n ? (wide ? r.u32() : r.u16()) : 0));
  if (n) r.at = table + offsets[n];
  const codes = Array.from({ length: n }, () => r.u16());
  const advances: number[] = [];
  if (f & 128) {
    r.at += 6;
    for (let i = 0; i < n; i++) advances.push(r.s16() / TWIPS);
  }
  const data = r.d;
  const black: Fill = { kind: 'solid', color: [236, 232, 244, 1] };
  return {
    ...base,
    kind: 'font',
    name: name || base.name,
    bold: !!(f & 1),
    italic: !!(f & 2),
    codes,
    advances,
    em: 1024,
    glyph(i) {
      const [from, to] = [offsets[i], offsets[i + 1]];
      return to > from ? edges(new Reader(data.subarray(table + from, table + to)), 0, { fills: [black], lines: [] }) : [];
    },
  };
}

const ALIGN = ['left', 'right', 'center', 'justify'] as const;

function textField(r: Reader, base: Base): TextField {
  const bounds = r.rect();
  const [f, g] = [r.u8(), r.u8()];
  const out: TextField = { ...base, kind: 'text', bounds, text: '', font: '', height: 12, color: [0, 0, 0, 1], align: 'left', multiline: !!(f & 32), html: !!(g & 2), variable: '' };
  if (f & 1) out.font = `#${r.u16()}`;
  if (g & 128) out.font = r.text();
  if (f & 1 || g & 128) out.height = r.u16() / TWIPS;
  if (f & 4) out.color = r.color(true);
  if (f & 2) r.u16();
  if (g & 32) {
    out.align = ALIGN[r.u8()] ?? 'left';
    r.at += 8;
  }
  out.variable = r.text();
  if (f & 128) out.text = r.text();
  return out;
}

const TAG_NAMES: Record<number, string> = {
  6: 'JPEG picture', 8: 'JPEG tables', 10: 'Font (version 1)', 11: 'Fixed text', 12: 'ActionScript 2', 13: 'Font information', 14: 'Sound', 15: 'Start sound', 18: 'Sound stream',
  19: 'Sound stream block', 20: 'Bitmap', 21: 'JPEG picture', 33: 'Fixed text', 34: 'Button', 35: 'JPEG picture', 36: 'Bitmap', 39: 'Clip', 41: 'Product information', 45: 'Sound stream', 48: 'Font (version 2)',
  57: 'Import', 59: 'ActionScript 2 of a clip', 60: 'Video', 61: 'Video frame', 64: 'Debugger', 65: 'Script limits', 71: 'Import', 72: 'ActionScript 3', 73: 'Font alignment', 74: 'Text settings',
  77: 'Metadata', 78: 'Nine part scaling', 86: 'Scenes', 87: 'Binary data', 88: 'Font name', 90: 'JPEG picture', 91: 'Font (version 4)', 1000: 'Scaleform export information',
};
const WITH_ID = new Set([6, 10, 11, 14, 20, 21, 33, 34, 35, 36, 39, 48, 60, 73, 74, 78, 87, 88, 90, 91]);

export const tagName = (kind: number) => TAG_NAMES[kind] ?? `Tag ${kind}`;

function* tagsOf(r: Reader): Generator<[number, Uint8Array]> {
  while (r.left >= 2) {
    const h = r.u16();
    const len = (h & 63) === 63 ? r.u32() : h & 63;
    yield [h >> 6, r.bytes(len)];
    if (h >> 6 === 0) return;
  }
}

async function unpack(d: Uint8Array): Promise<Uint8Array> {
  const sign = String.fromCharCode(...d.subarray(0, 3));
  if (sign === 'FWS' || sign === 'GFX') return d.subarray(8);
  if (sign !== 'CWS' && sign !== 'CFX') throw new Error('This is not a Flash movie that this page can read.');
  const stream = new Blob([d.subarray(8) as BlobPart]).stream().pipeThrough(new DecompressionStream('deflate'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

export async function readMovie(d: Uint8Array): Promise<Movie> {
  const r = new Reader(await unpack(d));
  const stage = r.rect();
  const rate = r.u16() / 256;
  r.u16();
  const movie: Movie = { version: d[3], stage, rate, background: null, timeline: { frames: [], labels: [] }, characters: new Map(), classes: new Map(), mainClass: '', code: [], others: [], problems: [] };
  const exported = new Map<number, string>();

  const read = (tags: Reader, line: Timeline) => {
    let steps: Step[] = [];
    let index = 0;
    for (const [kind, data] of tagsOf(tags)) {
      index++;
      const t = new Reader(data);
      const other = () => movie.others.push({ kind, index, data, id: WITH_ID.has(kind) && data.length > 1 ? new Reader(data).u16() : undefined });
      const define = (make: (base: Base) => Character) => {
        const c = make({ id: t.u16(), name: '', size: data.length });
        movie.characters.set(c.id, c);
      };
      try {
        if (kind === 0) break;
        else if (kind === 1) {
          line.frames.push(steps);
          steps = [];
        } else if (kind in SHAPES) define((b) => shape(t, kind, b));
        else if (kind === 46 || kind === 84) define((b) => morph(t, kind, b));
        else if (kind === 75) define((b) => font(t, b));
        else if (kind === 37) define((b) => textField(t, b));
        else if (kind === 39)
          define((b) => {
            t.u16();
            const timeline: Timeline = { frames: [], labels: [] };
            read(new Reader(data.subarray(4)), timeline);
            return { ...b, kind: 'sprite', timeline };
          });
        else if (kind === 1009) {
          const id = t.u32();
          t.u16();
          const [width, height] = [t.u16(), t.u16()];
          const name = t.shortText();
          movie.characters.set(id, { id, name, size: data.length, kind: 'picture', file: t.shortText(), width, height });
        } else if (kind === 4 || kind === 26 || kind === 70) steps.push({ kind: 'place', place: place(t, kind) });
        else if (kind === 5) {
          t.u16();
          steps.push({ kind: 'remove', depth: t.u16() });
        } else if (kind === 28) steps.push({ kind: 'remove', depth: t.u16() });
        else if (kind === 43) line.labels.push({ frame: line.frames.length, name: t.text() });
        else if (kind === 9) movie.background = t.color(false);
        else if (kind === 56 || kind === 76) {
          for (let n = t.u16(); n > 0; n--) {
            const id = t.u16();
            const name = t.text();
            if (kind === 56) exported.set(id, name);
            else if (id) movie.classes.set(name, id);
            else movie.mainClass = name;
          }
        } else if (kind === 82) {
          t.u32();
          const name = t.text();
          movie.code.push({ name, data: data.subarray(t.at) });
        } else if (kind !== 69) other();
      } catch (e) {
        movie.problems.push(`${tagName(kind)} (number ${index}): ${(e as Error).message}`);
        other();
      }
    }
    if (steps.length || !line.frames.length) line.frames.push(steps);
  };
  read(r, movie.timeline);
  for (const [name, id] of movie.classes) exported.set(id, name);
  for (const [id, name] of exported) {
    const c = movie.characters.get(id);
    if (c && c.kind !== 'font') c.name = name;
  }
  return movie;
}

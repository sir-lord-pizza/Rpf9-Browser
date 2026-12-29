import type { Character, ColorChange, Edge, EdgeGroup, Fill, Line, Matrix, Morph, Movie, Place, Rect, Rgba, Sprite, TextField, Timeline } from './swf';

export type Picture = HTMLCanvasElement;
export type Pictures = Map<number, Picture>;

interface Piece {
  path: string;
  fill?: Fill;
  line?: Line;
}

const mix = (a: number, b: number, t: number) => a + (b - a) * t;
const mixColor = (a: Rgba, b: Rgba, t: number) => a.map((v, i) => mix(v, b[i], t)) as Rgba;
const mixMatrix = (a: Matrix, b: Matrix, t: number) => a.map((v, i) => mix(v, b[i], t)) as Matrix;

function mixFill(a: Fill, b: Fill, t: number): Fill {
  if (a.kind === 'solid' && b.kind === 'solid') return { kind: 'solid', color: mixColor(a.color, b.color, t) };
  if (a.kind === 'picture' && b.kind === 'picture') return { ...a, matrix: mixMatrix(a.matrix, b.matrix, t) };
  if ('stops' in a && 'stops' in b) {
    return { ...a, matrix: mixMatrix(a.matrix, b.matrix, t), focus: mix(a.focus, b.focus, t), stops: a.stops.map((s, i) => ({ at: mix(s.at, b.stops[i].at, t), color: mixColor(s.color, b.stops[i].color, t) })) };
  }
  return a;
}

export function morphAt(m: Morph, t: number): EdgeGroup {
  const { start, end } = m;
  const edges = start.edges.map((e, i): Edge => {
    const o = end.edges[i] ?? e;
    return { ...e, x0: mix(e.x0, o.x0, t), y0: mix(e.y0, o.y0, t), cx: mix(e.cx, o.cx, t), cy: mix(e.cy, o.cy, t), x1: mix(e.x1, o.x1, t), y1: mix(e.y1, o.y1, t), curve: e.curve || o.curve };
  });
  return {
    fills: start.fills.map((f, i) => mixFill(f, end.fills[i] ?? f, t)),
    lines: start.lines.map((l, i) => ({ ...l, width: mix(l.width, end.lines[i]?.width ?? l.width, t), fill: mixFill(l.fill, end.lines[i]?.fill ?? l.fill, t) })),
    edges,
  };
}

const n = (v: number) => String(Math.round(v * 100) / 100);
const point = (x: number, y: number) => `${n(x)} ${n(y)}`;
const draw = (e: Edge) => (e.curve ? `Q${point(e.cx, e.cy)} ${point(e.x1, e.y1)}` : `L${point(e.x1, e.y1)}`);

// each edge says what is on its left and right, so the outline of a fill has to be put together from loose edges
function outline(edges: Edge[]): string {
  const from = new Map<string, Edge[]>();
  for (const e of edges) {
    const k = point(e.x0, e.y0);
    const list = from.get(k);
    if (list) list.push(e);
    else from.set(k, [e]);
  }
  let out = '';
  for (const first of edges) {
    let list = from.get(point(first.x0, first.y0));
    let at = list?.indexOf(first) ?? -1;
    if (at < 0) continue;
    out += `M${point(first.x0, first.y0)}`;
    for (let e: Edge | undefined = first; e; ) {
      list!.splice(at, 1);
      out += draw(e);
      list = from.get(point(e.x1, e.y1));
      at = 0;
      e = list?.[0];
    }
    out += 'Z';
  }
  return out;
}

export function pieces(groups: EdgeGroup[]): Piece[] {
  const out: Piece[] = [];
  for (const g of groups) {
    const fills: Edge[][] = g.fills.map(() => []);
    const lines: Edge[][] = g.lines.map(() => []);
    for (const e of g.edges) {
      if (e.right !== e.left) {
        fills[e.right - 1]?.push(e);
        fills[e.left - 1]?.push({ ...e, x0: e.x1, y0: e.y1, x1: e.x0, y1: e.y0 });
      }
      lines[e.line - 1]?.push(e);
    }
    fills.forEach((edges, i) => edges.length && out.push({ path: outline(edges), fill: g.fills[i] }));
    lines.forEach((edges, i) => {
      let path = '';
      let last: Edge | null = null;
      for (const e of edges) {
        if (!last || last.x1 !== e.x0 || last.y1 !== e.y0) path += `M${point(e.x0, e.y0)}`;
        path += draw(e);
        last = e;
      }
      if (path) out.push({ path, line: g.lines[i] });
    });
  }
  return out;
}

const NO_CHANGE: ColorChange = { mul: [1, 1, 1, 1], add: [0, 0, 0, 0] };

function join(a: ColorChange, b?: ColorChange): ColorChange {
  if (!b) return a;
  return { mul: a.mul.map((v, i) => v * b.mul[i]) as Rgba, add: a.add.map((v, i) => v + b.add[i] * a.mul[i]) as Rgba };
}

function css(c: Rgba, change: ColorChange): string {
  const v = c.map((x, i) => (i === 3 ? x * change.mul[3] + change.add[3] / 255 : x * change.mul[i] + change.add[i]));
  const rgb = v.slice(0, 3).map((x) => Math.round(Math.max(0, Math.min(255, x))));
  return `rgba(${rgb.join(',')},${Math.max(0, Math.min(1, v[3])).toFixed(3)})`;
}

const GRADIENT = 819.2;

interface Placed extends Place {
  since: number;
}

export function placedAt(t: Timeline, frame: number): Placed[] {
  const list = new Map<number, Placed>();
  for (let f = 0; f <= Math.min(frame, t.frames.length - 1); f++) {
    for (const s of t.frames[f]) {
      if (s.kind === 'remove') {
        list.delete(s.depth);
        continue;
      }
      const p = s.place;
      const old = list.get(p.depth);
      const given = Object.fromEntries(Object.entries(p).filter(([, v]) => v !== undefined)) as unknown as Place;
      if (!p.move || !old) list.set(p.depth, { ...given, since: f });
      else list.set(p.depth, { ...old, ...given, since: p.id !== undefined && p.id !== old.id ? f : old.since });
    }
  }
  return [...list.values()].sort((a, b) => a.depth - b.depth);
}

function corners(r: Rect, m: Matrix): [number, number][] {
  return [
    [r.x, r.y],
    [r.x + r.w, r.y],
    [r.x, r.y + r.h],
    [r.x + r.w, r.y + r.h],
  ].map(([x, y]) => [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]);
}

function around(points: [number, number][]): Rect | null {
  if (!points.length) return null;
  const xs = points.map((p) => p[0]);
  const ys = points.map((p) => p[1]);
  const [x, y] = [Math.min(...xs), Math.min(...ys)];
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}

const SAME: Matrix = [1, 0, 0, 1, 0, 0];

export class Painter {
  private made = new Map<string, Piece[]>();
  private paths = new Map<string, Path2D>();
  private tints = new Map<string, Picture>();

  constructor(
    readonly movie: Movie,
    readonly pictures: Pictures,
  ) {}

  frames(id: number | null): number {
    const c = id === null ? null : this.movie.characters.get(id);
    return id === null ? this.movie.timeline.frames.length : c?.kind === 'sprite' ? c.timeline.frames.length : c?.kind === 'morph' ? 101 : 1;
  }

  // the longest clip in a thing, also when that is a clip inside another one
  longest(id: number | null, deep = 0): number {
    const c = id === null ? undefined : this.movie.characters.get(id);
    const own = id === null || c?.kind === 'sprite' ? this.frames(id) : 1;
    const inside = id === null ? timelineUses(this.movie.timeline) : c?.kind === 'sprite' ? uses(c) : [];
    return deep > 20 ? own : Math.max(own, ...[...inside].map((x) => this.longest(x, deep + 1)));
  }

  private innerFrame(p: Placed, inner: number | null): number {
    const child = p.id === undefined ? undefined : this.movie.characters.get(p.id);
    const total = child?.kind === 'sprite' ? child.timeline.frames.length : 1;
    return inner === null ? 0 : (((inner - p.since) % total) + total) % total;
  }

  bounds(id: number, frame = 0, inner: number | null = null, deep = 0): Rect | null {
    const c = this.movie.characters.get(id);
    if (!c || deep > 20) return null;
    if (c.kind === 'shape' || c.kind === 'text') return c.bounds;
    if (c.kind === 'morph') return around([...corners(c.bounds, SAME), ...corners(c.endBounds, SAME)]);
    if (c.kind === 'picture') return { x: 0, y: 0, w: c.width, h: c.height };
    if (c.kind !== 'sprite') return null;
    const points: [number, number][] = [];
    for (const p of placedAt(c.timeline, frame)) {
      const r = p.id === undefined || p.clip ? null : this.bounds(p.id, this.innerFrame(p, inner), inner, deep + 1);
      if (r) points.push(...corners(r, p.matrix ?? SAME));
    }
    return around(points);
  }

  // the space that all frames together need, so that the picture does not jump while it plays
  allBounds(id: number, inner = false, every = false): Rect | null {
    const own = this.movie.characters.get(id)?.kind === 'sprite' ? this.frames(id) : 1;
    const total = inner ? Math.max(own, this.longest(id)) : own;
    const step = every ? 1 : Math.max(1, Math.floor(total / 40));
    const points: [number, number][] = [];
    for (let f = 0; f < total; f += step) {
      const r = this.bounds(id, f % own, inner ? f : null);
      if (r) points.push(...corners(r, SAME));
    }
    return around(points);
  }

  // clips often wait in an empty frame
  firstFrame(id: number): number {
    if (this.movie.characters.get(id)?.kind !== 'sprite') return 0;
    for (let f = 0; f < this.frames(id); f++) {
      const b = this.bounds(id, f);
      if (b && b.w + b.h > 0) return f;
    }
    return 0;
  }

  // the pictures that are needed to draw a thing
  needs(id: number | null): Set<number> {
    const out = new Set<number>();
    const seen = new Set<number>();
    const visit = (i: number) => {
      if (seen.has(i)) return;
      seen.add(i);
      const c = this.movie.characters.get(i);
      if (c?.kind === 'picture') out.add(i);
      for (const u of uses(c)) visit(u);
    };
    if (id === null) for (const u of timelineUses(this.movie.timeline)) visit(u);
    else visit(id);
    return out;
  }

  draw(ctx: CanvasRenderingContext2D, id: number | null, frame: number, inner: number | null) {
    if (id === null) this.timeline(ctx, this.movie.timeline, frame, NO_CHANGE, inner, 0);
    else this.character(ctx, id, frame, NO_CHANGE, inner, frame / 100, 0);
  }

  private character(ctx: CanvasRenderingContext2D, id: number, frame: number, change: ColorChange, inner: number | null, ratio: number, deep: number) {
    const c = this.movie.characters.get(id);
    if (!c || deep > 20) return;
    if (c.kind === 'shape') this.shape(ctx, String(id), () => c.groups, change);
    else if (c.kind === 'morph') this.shape(ctx, `${id}:${ratio.toFixed(3)}`, () => [morphAt(c, ratio)], change);
    else if (c.kind === 'sprite') this.timeline(ctx, c.timeline, frame, change, inner, deep);
    else if (c.kind === 'text') this.text(ctx, c, change);
    else if (c.kind === 'picture') {
      const p = this.picture(id, change);
      if (p) ctx.drawImage(p, 0, 0, c.width, c.height);
    }
  }

  private timeline(ctx: CanvasRenderingContext2D, t: Timeline, frame: number, change: ColorChange, inner: number | null, deep: number) {
    const list = placedAt(t, frame);
    const one = (to: CanvasRenderingContext2D, p: Placed, c: ColorChange) => {
      if (p.id === undefined || p.visible === false) return;
      to.save();
      if (p.matrix) to.transform(...p.matrix);
      this.character(to, p.id, this.innerFrame(p, inner), c, inner, p.ratio ?? 0, deep + 1);
      to.restore();
    };
    for (let i = 0; i < list.length; i++) {
      const p = list[i];
      if (!p.clip) {
        one(ctx, p, join(change, p.color));
        continue;
      }
      const under = list.slice(i + 1).filter((x) => x.depth <= p.clip!);
      const [inside, mask] = [0, 1].map(() => {
        const c = document.createElement('canvas');
        c.width = ctx.canvas.width;
        c.height = ctx.canvas.height;
        const x = c.getContext('2d')!;
        x.setTransform(ctx.getTransform());
        return x;
      });
      for (const x of under) one(inside, x, join(change, x.color));
      one(mask, p, { mul: [0, 0, 0, 1], add: [0, 0, 0, 255] });
      inside.setTransform(1, 0, 0, 1, 0, 0);
      inside.globalCompositeOperation = 'destination-in';
      inside.drawImage(mask.canvas, 0, 0);
      ctx.save();
      ctx.setTransform(1, 0, 0, 1, 0, 0);
      ctx.drawImage(inside.canvas, 0, 0);
      ctx.restore();
      i += under.length;
    }
  }

  private shape(ctx: CanvasRenderingContext2D, key: string, groups: () => EdgeGroup[], change: ColorChange) {
    let list = this.made.get(key);
    if (!list) {
      list = pieces(groups());
      this.made.set(key, list);
    }
    for (const p of list) {
      let path = this.paths.get(p.path);
      if (!path) {
        path = new Path2D(p.path);
        this.paths.set(p.path, path);
      }
      if (p.fill) {
        const s = this.style(ctx, p.fill, change);
        if (!s) continue;
        ctx.fillStyle = s;
        ctx.fill(path, 'evenodd');
      } else if (p.line) {
        const s = this.style(ctx, p.line.fill, change);
        if (!s) continue;
        const m = ctx.getTransform();
        const scale = Math.sqrt(Math.abs(m.a * m.d - m.b * m.c)) || 1;
        ctx.strokeStyle = s;
        ctx.lineWidth = Math.max(p.line.width, 1 / scale);
        ctx.lineCap = p.line.cap;
        ctx.lineJoin = p.line.join;
        ctx.miterLimit = p.line.miter;
        ctx.stroke(path);
      }
    }
  }

  private style(ctx: CanvasRenderingContext2D, f: Fill, change: ColorChange): string | CanvasGradient | CanvasPattern | null {
    if (f.kind === 'solid') return css(f.color, change);
    if (f.kind === 'picture') {
      const p = this.picture(f.id, change);
      const c = this.movie.characters.get(f.id);
      if (!p || c?.kind !== 'picture') return null;
      const pattern = ctx.createPattern(p, f.repeat ? 'repeat' : 'no-repeat')!;
      const [a, b, cc, d, x, y] = f.matrix;
      const [sx, sy] = [c.width / p.width / 20, c.height / p.height / 20];
      pattern.setTransform(new DOMMatrix([a * sx, b * sx, cc * sy, d * sy, x, y]));
      return pattern;
    }
    const [a, b, c, d, x, y] = f.matrix;
    // the slant of a gradient that is not evenly scaled cannot be shown exactly
    const g =
      f.kind === 'linear'
        ? (() => {
            const [px, py] = [c * GRADIENT, d * GRADIENT];
            const [qx, qy] = [a * GRADIENT, b * GRADIENT];
            const len = px * px + py * py || 1;
            const k = (qx * px + qy * py) / len;
            const [vx, vy] = [qx - k * px, qy - k * py];
            return ctx.createLinearGradient(x - vx, y - vy, x + vx, y + vy);
          })()
        : ctx.createRadialGradient(x + a * GRADIENT * f.focus, y + b * GRADIENT * f.focus, 0, x, y, Math.max(0.01, Math.max(Math.hypot(a, b), Math.hypot(c, d)) * GRADIENT));
    for (const s of f.stops) g.addColorStop(Math.max(0, Math.min(1, s.at)), css(s.color, change));
    return g;
  }

  private picture(id: number, change: ColorChange): Picture | null {
    const p = this.pictures.get(id);
    if (!p || (change.mul.every((v) => v === 1) && change.add.every((v) => v === 0))) return p ?? null;
    const key = `${id}:${[...change.mul, ...change.add].map((v) => v.toFixed(2)).join()}`;
    let t = this.tints.get(key);
    if (!t) {
      t = document.createElement('canvas');
      t.width = p.width;
      t.height = p.height;
      const x = t.getContext('2d')!;
      x.drawImage(p, 0, 0);
      const d = x.getImageData(0, 0, t.width, t.height);
      const { mul, add } = change;
      for (let i = 0; i < d.data.length; i += 4) for (let k = 0; k < 4; k++) d.data[i + k] = d.data[i + k] * mul[k] + (k < 3 || d.data[i + 3] ? add[k] : 0);
      x.putImageData(d, 0, 0);
      if (this.tints.size > 60) this.tints.clear();
      this.tints.set(key, t);
    }
    return t;
  }

  private text(ctx: CanvasRenderingContext2D, t: TextField, change: ColorChange) {
    const lines = plainText(t).split('\n');
    ctx.save();
    ctx.beginPath();
    ctx.rect(t.bounds.x, t.bounds.y, t.bounds.w, t.bounds.h);
    ctx.clip();
    ctx.fillStyle = css(t.color, change);
    ctx.font = `${t.height}px sans-serif`;
    ctx.textBaseline = 'top';
    ctx.textAlign = t.align === 'justify' ? 'left' : t.align;
    const x = t.align === 'right' ? t.bounds.x + t.bounds.w - 2 : t.align === 'center' ? t.bounds.x + t.bounds.w / 2 : t.bounds.x + 2;
    lines.forEach((l, i) => ctx.fillText(l, x, t.bounds.y + 2 + i * t.height * 1.2));
    ctx.restore();
  }

  svg(id: number, ratio = 0): string {
    const c = this.movie.characters.get(id);
    if (c?.kind !== 'shape' && c?.kind !== 'morph') throw new Error('only shapes can be saved as SVG');
    const list = pieces(c.kind === 'shape' ? c.groups : [morphAt(c, ratio)]);
    const line = Math.max(0, ...list.map((p) => p.line?.width ?? 0));
    const b = this.bounds(id)!;
    const defs: string[] = [];
    const paint = (f: Fill): string => {
      if (f.kind === 'solid') return `"${hex(f.color)}"${f.color[3] < 1 ? ` $-opacity="${n(f.color[3])}"` : ''}`;
      const name = `f${defs.length}`;
      if (f.kind === 'picture') {
        const p = this.pictures.get(f.id);
        const q = this.movie.characters.get(f.id);
        if (!p || q?.kind !== 'picture') return '"none"';
        const [a, bb, cc, d, x, y] = f.matrix;
        const size = `width="${q.width}" height="${q.height}"`;
        defs.push(`<pattern id="${name}" patternUnits="userSpaceOnUse" ${size} patternTransform="matrix(${[a / 20, bb / 20, cc / 20, d / 20, x, y].join(' ')})"><image ${size} preserveAspectRatio="none" href="${p.toDataURL()}"/></pattern>`);
      } else {
        const stops = f.stops.map((s) => `<stop offset="${n(s.at)}" stop-color="${hex(s.color)}" stop-opacity="${n(s.color[3])}"/>`).join('');
        const place = f.kind === 'linear' ? `x1="${-GRADIENT}" x2="${GRADIENT}" y1="0" y2="0"` : `cx="0" cy="0" r="${GRADIENT}" fx="${n(f.focus * GRADIENT)}" fy="0"`;
        const tag = f.kind === 'linear' ? 'linearGradient' : 'radialGradient';
        defs.push(`<${tag} id="${name}" gradientUnits="userSpaceOnUse" ${place} gradientTransform="matrix(${f.matrix.join(' ')})">${stops}</${tag}>`);
      }
      return `"url(#${name})"`;
    };
    const body = list.map((p) =>
      p.fill
        ? `<path fill-rule="evenodd" fill=${paint(p.fill).replace('$', 'fill')} d="${p.path}"/>`
        : `<path fill="none" stroke=${paint(p.line!.fill).replace('$', 'stroke')} stroke-width="${n(p.line!.width)}" stroke-linecap="${p.line!.cap}" stroke-linejoin="${p.line!.join}" d="${p.path}"/>`,
    );
    const box = [b.x - line / 2, b.y - line / 2, b.w + line, b.h + line].map(n);
    return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${box.join(' ')}" width="${box[2]}" height="${box[3]}">${defs.length ? `<defs>${defs.join('')}</defs>` : ''}${body.join('')}</svg>`;
  }
}

const hex = (c: Rgba) => `#${c.slice(0, 3).map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')}`;

export function plainText(t: TextField): string {
  if (!t.html) return t.text.replace(/\r\n?/g, '\n');
  return (new DOMParser().parseFromString(t.text.replace(/<br\s*\/?>|<\/p>(?=.)/gi, '\n'), 'text/html').body.textContent ?? '').replace(/\r\n?/g, '\n');
}

const timelineUses = (t: Timeline) => new Set(t.frames.flat().flatMap((s) => (s.kind === 'place' && s.place.id !== undefined ? [s.place.id] : [])));

export function uses(c: Character | undefined): Set<number> {
  if (c?.kind === 'sprite') return timelineUses((c as Sprite).timeline);
  const groups = c?.kind === 'shape' ? c.groups : c?.kind === 'morph' ? [c.start] : [];
  const fills = groups.flatMap((g) => [...g.fills, ...g.lines.map((l) => l.fill)]);
  return new Set(fills.flatMap((f) => (f.kind === 'picture' && f.id !== 65535 ? [f.id] : [])));
}

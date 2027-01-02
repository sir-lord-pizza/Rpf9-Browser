import { viewer } from '../viewer';
import type { Character, ColorChange, Fill, Op, Piece, Rect, Rgba, TextField, Thing } from './types';

export type Picture = HTMLCanvasElement;
export type Pictures = Map<number, Picture>;

const MOST_TINTS = 60;
const NO_CHANGE: ColorChange = { mul: [1, 1, 1, 1], add: [0, 0, 0, 0] };

function css(c: Rgba, { mul, add }: ColorChange): string {
  const rgb = c.slice(0, 3).map((x, i) => Math.round(Math.max(0, Math.min(255, x * mul[i] + add[i]))));
  return `rgba(${rgb.join(',')},${Math.max(0, Math.min(1, c[3] * mul[3] + add[3] / 255)).toFixed(3)})`;
}

// paints one menu. The Rust code says what to paint and where
export class Painter {
  private things = new Map<number | null, Thing>();
  private made = new Map<string, (Piece & { shape: Path2D })[]>();
  private tints = new Map<string, Picture>();

  constructor(
    private menu: number,
    private characters: Map<number, Character>,
    private pictures: Pictures,
  ) {}

  thing(id: number | null): Thing {
    let t = this.things.get(id);
    if (!t) this.things.set(id, (t = viewer().thing(this.menu, id)));
    return t;
  }

  // the space that all frames together need, so that the picture does not jump while it plays
  allBounds(id: number | null, inner = false, every = false): Rect | null {
    return viewer().bounds(this.menu, id, inner, every);
  }

  glyph(id: number, i: number): string {
    return viewer().glyph(this.menu, id, i);
  }

  svg(id: number, ratio = 0): string {
    return viewer()
      .svg(this.menu, id, ratio)
      .replace(/"picture:(\d+)"/g, (_, p: string) => `"${this.pictures.get(+p)?.toDataURL() ?? ''}"`);
  }

  // with `inner`, the clips inside it play along
  draw(ctx: CanvasRenderingContext2D, id: number | null, frame: number, inner: number | null) {
    this.paint(ctx, viewer().frame(this.menu, id, frame, inner));
  }

  private paint(ctx: CanvasRenderingContext2D, ops: Op[]) {
    const start = ctx.getTransform();
    for (const op of ops) {
      if (op.kind === 'masked') {
        this.masked(ctx, op.inside, op.mask);
        continue;
      }
      ctx.transform(...op.at);
      const change = op.change ?? NO_CHANGE;
      const c = this.characters.get(op.id);
      if (op.kind === 'shape') this.shape(ctx, op.id, op.ratio, change);
      else if (c?.kind === 'text') this.text(ctx, c, change);
      else if (c?.kind === 'picture') {
        const p = this.picture(op.id, change);
        if (p) ctx.drawImage(p, 0, 0, c.width, c.height);
      }
      ctx.setTransform(start);
    }
  }

  private masked(ctx: CanvasRenderingContext2D, ...both: [inside: Op[], mask: Op[]]) {
    const [inside, mask] = both.map((ops) => {
      const { width, height } = ctx.canvas;
      const x = Object.assign(document.createElement('canvas'), { width, height }).getContext('2d')!;
      x.setTransform(ctx.getTransform());
      this.paint(x, ops);
      x.resetTransform();
      return x;
    });
    inside.globalCompositeOperation = 'destination-in';
    inside.drawImage(mask.canvas, 0, 0);
    ctx.save();
    ctx.resetTransform();
    ctx.drawImage(inside.canvas, 0, 0);
    ctx.restore();
  }

  private shape(ctx: CanvasRenderingContext2D, id: number, ratio: number, change: ColorChange) {
    const key = `${id}:${ratio}`;
    let list = this.made.get(key);
    if (!list) this.made.set(key, (list = viewer().pieces(this.menu, id, ratio).map((p) => ({ ...p, shape: new Path2D(p.path) }))));
    for (const { shape, fill, line } of list) {
      const style = this.style(ctx, fill, change);
      if (!style) continue;
      if (!line) {
        ctx.fillStyle = style;
        ctx.fill(shape, 'evenodd');
        continue;
      }
      const m = ctx.getTransform();
      const scale = Math.sqrt(Math.abs(m.a * m.d - m.b * m.c)) || 1;
      ctx.strokeStyle = style;
      ctx.lineWidth = Math.max(line.width, 1 / scale);
      ctx.lineCap = line.cap;
      ctx.lineJoin = line.join;
      ctx.miterLimit = line.miter;
      ctx.stroke(shape);
    }
  }

  private style(ctx: CanvasRenderingContext2D, f: Fill, change: ColorChange): string | CanvasGradient | CanvasPattern | null {
    if (f.kind === 'solid') return css(f.color, change);
    if (f.kind === 'picture') {
      const p = this.picture(f.id, change);
      const c = this.characters.get(f.id);
      if (!p || c?.kind !== 'picture') return null;
      const pattern = ctx.createPattern(p, f.repeats ? 'repeat' : 'no-repeat')!;
      pattern.setTransform(new DOMMatrix(f.matrix).scale(c.width / p.width / 20, c.height / p.height / 20));
      return pattern;
    }
    const g = f.kind === 'linear' ? ctx.createLinearGradient(...f.from, ...f.to) : ctx.createRadialGradient(...f.focus, 0, ...f.middle, f.size);
    for (const [at, color] of f.stops) g.addColorStop(Math.max(0, Math.min(1, at)), css(color, change));
    return g;
  }

  private picture(id: number, change: ColorChange): Picture | null {
    const p = this.pictures.get(id);
    if (!p || change === NO_CHANGE) return p ?? null;
    const { mul, add } = change;
    const key = `${id}:${[...mul, ...add].map((v) => v.toFixed(2)).join()}`;
    let t = this.tints.get(key);
    if (!t) {
      t = Object.assign(document.createElement('canvas'), { width: p.width, height: p.height });
      const x = t.getContext('2d')!;
      x.drawImage(p, 0, 0);
      const d = x.getImageData(0, 0, t.width, t.height);
      for (let i = 0; i < d.data.length; i += 4) for (let k = 0; k < 4; k++) d.data[i + k] = d.data[i + k] * mul[k] + (k < 3 || d.data[i + 3] ? add[k] : 0);
      x.putImageData(d, 0, 0);
      if (this.tints.size > MOST_TINTS) this.tints.clear();
      this.tints.set(key, t);
    }
    return t;
  }

  private text(ctx: CanvasRenderingContext2D, t: TextField, change: ColorChange) {
    const { x, y, w, h } = t.bounds;
    ctx.save();
    ctx.beginPath();
    ctx.rect(x, y, w, h);
    ctx.clip();
    ctx.fillStyle = css(t.color, change);
    ctx.font = `${t.height}px sans-serif`;
    ctx.textBaseline = 'top';
    ctx.textAlign = t.align;
    const at = t.align === 'right' ? x + w - 2 : t.align === 'center' ? x + w / 2 : x + 2;
    t.text.split('\n').forEach((l, i) => ctx.fillText(l, at, y + 2 + i * t.height * 1.2));
    ctx.restore();
  }
}

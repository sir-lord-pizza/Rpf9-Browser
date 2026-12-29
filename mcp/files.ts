import fs from 'node:fs';
import { looksLikeText } from '../src/lib/kinds';
import type { Game, Place } from './game';

const MAX = 256 * 1024 * 1024;

interface Part {
  label: string;
  kind: string;
  mime: string;
  len: number;
}

function parts(b: Uint8Array): (Part & { data: Uint8Array })[] {
  const n = new DataView(b.buffer, b.byteOffset).getUint32(0, true);
  let at = 4 + n;
  return (JSON.parse(new TextDecoder().decode(b.subarray(4, at))) as Part[]).map((p) => ({ ...p, data: b.subarray(at, (at += p.len)) }));
}

function decode(b: Uint8Array): string {
  if ((b[0] === 0xff && b[1] === 0xfe) || (b.length > 3 && b[1] === 0 && b[3] === 0)) return new TextDecoder('utf-16le').decode(b);
  return new TextDecoder().decode(b);
}

function hex(b: Uint8Array): string {
  const out: string[] = [];
  for (let i = 0; i < Math.min(b.length, 1024); i += 16) {
    const row = [...b.subarray(i, i + 16)];
    out.push(`${i.toString(16).padStart(6, '0')}  ${row.map((x) => x.toString(16).padStart(2, '0')).join(' ').padEnd(47)}  ${row.map((x) => (x > 31 && x < 127 ? String.fromCharCode(x) : '.')).join('')}`);
  }
  return out.join('\n');
}

// what a file holds: as text where it can be, else what it is
export function readable(game: Game, place: Extract<Place, { kind: 'file' | 'loose' }>): { what: string; text: string } {
  const size = place.kind === 'file' ? place.row[8] : fs.statSync(place.disk).size;
  if (size > MAX) throw new Error(`${place.path} is ${Math.round(size / 1048576)} MB, which is too much to read as text.`);
  const e = game.engine;
  let view: Uint8Array;
  let raw: () => Uint8Array;
  if (place.kind === 'file') {
    const h = game.archives.open(place.ref).h;
    const i = place.row[0];
    if (place.row[5] === 'ztd') return { what: 'a texture dictionary, these are its textures', text: JSON.stringify(e.textures(h, i), null, 1) };
    raw = () => e.read(h, i);
    try {
      view = e.view(h, i);
    } catch {
      view = new Uint8Array();
    }
  } else {
    const b = new Uint8Array(fs.readFileSync(place.disk));
    raw = () => b;
    try {
      view = e.viewBytes(b, place.path);
    } catch {
      view = new Uint8Array();
    }
  }
  const list = view.length ? parts(view) : [];
  const text = list.find((p) => p.kind === 'text');
  if (text) return { what: `converted to ${text.label}`, text: decode(text.data) };
  if (list.length) return { what: 'not text', text: list.map((p) => `${p.label}: ${p.kind}, ${p.len} bytes`).join('\n') };
  const b = raw();
  if (looksLikeText(b)) return { what: 'text', text: decode(b) };
  return { what: `binary, ${b.length} bytes, these are the first 1024`, text: hex(b) };
}

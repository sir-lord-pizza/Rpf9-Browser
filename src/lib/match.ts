import type { SearchMatch, SearchQuery } from './types';

export function buildRegex(q: SearchQuery): RegExp {
  const source = q.regex ? q.text : q.text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  return new RegExp(source, q.matchCase ? 'g' : 'gi');
}

export interface HashQuery {
  // the same hash with its bytes in both orders, because both are used in the game files
  bytes: Uint8Array;
  size: number;
  forms: string[];
}

export function hashIn(q: SearchQuery): HashQuery | null {
  const text = q.text.trim();
  if (q.regex) return null;
  let hex = /^_?(?:0x)?([0-9a-f]{8}|[0-9a-f]{16})$/i.exec(text)?.[1];
  // scripts show a hash as a decimal number
  const number = /^-?\d{8,10}$/.test(text) ? Number(text) : NaN;
  if (number >= -(2 ** 31) && number < 2 ** 32 && !hex) hex = (number >>> 0).toString(16).padStart(8, '0');
  if (!hex) return null;
  const pairs = hex.match(/../g)!;
  const back = [...pairs].reverse();
  return { bytes: Uint8Array.from([...back, ...pairs], (x) => parseInt(x, 16)), size: pairs.length, forms: [hex, back.join('')] };
}

export function placeOf(data: Uint8Array, h: HashQuery): number {
  const starts = [0, h.size].map((s) => h.bytes.subarray(s, s + h.size));
  for (const want of starts) {
    for (let at = data.indexOf(want[0]); at >= 0; at = data.indexOf(want[0], at + 1)) if (want.every((b, i) => data[at + i] === b)) return at;
  }
  return -1;
}

export function findHash(text: Uint8Array, h: HashQuery, max: number) {
  const found = findMatches(text, new RegExp(`(?:0x)?(?:${h.forms.join('|')})`, 'gi'), max);
  for (const m of found.matches) m.find = m.preview.slice(m.start, m.end);
  return found;
}

const decoder = new TextDecoder('utf-8');

export function findMatches(bytes: Uint8Array, re: RegExp, max: number): { matches: SearchMatch[]; more: boolean } {
  const text = decoder.decode(bytes);
  const matches: SearchMatch[] = [];
  re.lastIndex = 0;
  let line = 1;
  let lineStart = 0;
  let scanned = 0;
  let m: RegExpExecArray | null;
  while ((m = re.exec(text))) {
    if (m[0].length === 0) re.lastIndex++;
    if (matches.length >= max) return { matches, more: true };
    for (let i = scanned; i < m.index; i++) {
      if (text.charCodeAt(i) === 10) {
        line++;
        lineStart = i + 1;
      }
    }
    scanned = m.index;
    let lineEnd = text.indexOf('\n', m.index);
    if (lineEnd < 0) lineEnd = text.length;
    const column = m.index - lineStart;
    const from = Math.max(lineStart, m.index - 80);
    const to = Math.min(lineEnd, m.index + m[0].length + 120);
    const raw = text.slice(from, to);
    const lead = raw.length - raw.trimStart().length;
    matches.push({
      line,
      column: column + 1,
      preview: raw.trim().replace(/[\x00-\x08\x0b-\x1f]/g, '·'),
      start: m.index - from - lead,
      end: m.index - from - lead + m[0].length,
    });
  }
  return { matches, more: false };
}

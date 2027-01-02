import { hashBytes, hashPattern, hashText, type HashText } from './hashtext';
import type { SearchMatch, SearchQuery } from './types';

export function buildRegex(q: SearchQuery): RegExp {
  const source = q.regex ? q.text : q.text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  return new RegExp(source, q.matchCase ? 'g' : 'gi');
}

export const hashIn = (q: SearchQuery): HashText | null => (q.regex ? null : hashText(q.text));

export function placeOf(data: Uint8Array, h: HashText): number {
  const bytes = hashBytes(h);
  for (let s = 0; s < bytes.length; s += h.size) {
    const want = bytes.subarray(s, s + h.size);
    for (let at = data.indexOf(want[0]); at >= 0; at = data.indexOf(want[0], at + 1)) if (want.every((b, i) => data[at + i] === b)) return at;
  }
  return -1;
}

export function findHash(text: Uint8Array, h: HashText, max: number) {
  const found = findMatches(text, new RegExp(hashPattern(h), 'gi'), max);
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
    const before = text.slice(from, m.index).trimStart();
    const after = text.slice(m.index + m[0].length, to).trimEnd();
    const preview = (before + m[0] + after).replace(/[\x00-\x08\x0b-\x1f]/g, '·');
    matches.push({ line, column: column + 1, preview, start: before.length, end: before.length + m[0].length });
  }
  return { matches, more: false };
}

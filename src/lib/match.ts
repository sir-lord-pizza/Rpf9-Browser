import type { SearchMatch, SearchQuery } from './types';

export function buildRegex(q: SearchQuery): RegExp {
  const source = q.regex ? q.text : q.text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  return new RegExp(source, q.matchCase ? 'g' : 'gi');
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

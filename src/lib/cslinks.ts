import { joaat, long, name64, type HashKey } from './hash';
import type { CodePlace } from './types';
import { viewer } from './viewer';

// the place in the text of something that was found in the instructions
export function codePlace(text: string, code: CodePlace, what: RegExp): { from: number; length: number } | null {
  const f = viewer().functionAround(text, code.at);
  if (!f) return null;
  const skip = code.all.filter((a) => a >= f.at && a < code.at).length;
  const found = [...text.slice(f.from, f.to).matchAll(what)];
  const m = found[Math.min(skip, found.length - 1)];
  return m ? { from: f.from + m.index, length: m[0].length } : { from: f.from, length: 0 };
}

// the words in the code that stand for these hashes
export function wordsOf(text: string, hashes: HashKey[]): string[] {
  const out = new Set<string>();
  for (const m of text.matchAll(/\bHash(64)?\("([^"\\\n]+)"\)/g)) if (hashes.includes(m[1] ? long(name64(m[2])) : joaat(m[2]))) out.add(m[2]);
  return [...out];
}

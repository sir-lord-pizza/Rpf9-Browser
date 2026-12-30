import type { Link } from './codelinks';
import { joaat, long, name64, type HashKey } from './hash';
import type { CodePlace } from './types';

const PART = /\w/;
// a word for the kind of type, and the hash of its name
const TYPE = /^[A-Za-z]\w*_[0-9A-F]{16}$/;
const CELL = /^(?:Global|Static)_[0-9A-F]+$/;
const LOCAL = /^[a-z_]\w*$/;
const KEYWORDS = new Set(
  'abstract as async await base bool break byte case catch char checked class const continue decimal default delegate do double else enum event explicit extern false finally fixed float for foreach goto if implicit in int interface internal is lock long nameof namespace new null object operator out override params partial private protected public readonly ref return sbyte sealed short sizeof stackalloc static string struct switch this throw true try typeof uint ulong unchecked unsafe ushort using var virtual void volatile when where while yield get set value add remove'.split(' '),
);
// the start of a method, also of one that belongs to an interface and has no other words in front
const HEAD = /^( {4,})(?:(?:internal|public|private|protected|static|async)\b[^;=]*\(|(?!else|return|await|new|case|throw|goto|yield)\w[\w<>\[\],*]* (?!inlined_)[\w.<>]+\([^;]*\)(?: \/\/.*)?$)/;

export const functionName = (at: number) => `func_${at.toString(16).toUpperCase().padStart(6, '0')}`;

// texts and comments have no links in them
function isCode(line: string, column: number): boolean {
  const skip = /"(?:[^"\\]|\\.)*"|\/\*.*?\*\/|\/\/.*/g;
  for (let m = skip.exec(line); m; m = skip.exec(line)) if (m.index <= column && column < m.index + m[0].length) return false;
  return true;
}

export function linkAt(line: string, column: number, isScript: (name: string) => boolean, isType: (name: string) => boolean): Link | null {
  let from = column;
  let to = column;
  while (from > 0 && PART.test(line[from - 1])) from--;
  while (to < line.length && PART.test(line[to])) to++;
  if (from === to || !isCode(line, from)) return null;
  const word = line.slice(from, to);
  let start = from;
  while (start > 0 && /[\w.]/.test(line[start - 1])) start--;
  const before = line.slice(start, from).replace(/\.$/, '');
  const member = !!before || /[)\]>]\.?$|->$/.test(line.slice(0, from));
  const script = isScript(before) ? before : '';
  const f = /^func_([0-9A-F]{6})$/.exec(word);
  // a method of a value has its place in its name too
  if (f) return { kind: 'function', from: script ? start : from, to, script, at: parseInt(f[1], 16) };
  if (CELL.test(word)) return member && !script ? null : { kind: 'value', from: script ? start : from, to, script, name: word };
  const rest = /^\.(func_([0-9A-F]{6})|(?:Global|Static)_[0-9A-F]+)\b/.exec(line.slice(to));
  const whole = line.slice(start, to);
  if (rest && isScript(whole)) {
    const end = to + rest[0].length;
    return rest[2] ? { kind: 'function', from: start, to: end, script: whole, at: parseInt(rest[2], 16) } : { kind: 'value', from: start, to: end, script: whole, name: rest[1] };
  }
  if (TYPE.test(word) || isType(word)) return { kind: 'type', from, to, name: word };
  if (!member && LOCAL.test(word) && !KEYWORDS.has(word) && !/^f_[0-9A-F]+$/.test(word) && !isScript(word) && !/^\s*[(:]/.test(line.slice(to))) return { kind: 'value', from, to, script: '', name: word };
  return null;
}

const lineStart = (text: string, at: number) => text.lastIndexOf('\n', at - 1) + 1;

function lineAt(text: string, start: number): string {
  const end = text.indexOf('\n', start);
  return text.slice(start, end < 0 ? undefined : end);
}

function* wordPlaces(text: string, word: string): Generator<number> {
  for (let at = text.indexOf(word); at >= 0; at = text.indexOf(word, at + word.length)) {
    if (!PART.test(text[at - 1] ?? ' ') && !PART.test(text[at + word.length] ?? ' ')) yield at;
  }
}

const isDeclared = (line: string, column: number, name: string) => /^ +(?!return |await |else |throw |new |yield |case )[\w.<>[\], ]+ $/.test(line.slice(0, column)) && line[column + name.length] === '(';
const isNoted = (line: string, column: number) => line.slice(0, column).endsWith('// ');

// where a function starts in the text, or -1
export function functionPlace(text: string, at: number): number {
  const name = functionName(at);
  for (const place of wordPlaces(text, name)) {
    const start = lineStart(text, place);
    const line = lineAt(text, start);
    if (isDeclared(line, place - start, name)) return start;
    if (isNoted(line, place - start)) return methodAround(text, start)?.[0] ?? start;
  }
  return -1;
}

// the hash is enough to find a type, the word in front of it is ours
export function typePlace(text: string, name: string): number {
  const hash = TYPE.test(name) ? name.slice(-17) : name;
  for (let at = text.indexOf(hash); at >= 0; at = text.indexOf(hash, at + hash.length)) {
    if (PART.test(text[at + hash.length] ?? ' ')) continue;
    let place = at;
    while (place > 0 && PART.test(text[place - 1])) place--;
    if (hash === name && place !== at) continue;
    const start = lineStart(text, place);
    if (/^ *(?:[a-z]+ )*(?:class|struct|enum|interface|delegate \S+) $/.test(text.slice(start, place))) return start;
  }
  return -1;
}

function methodEnd(text: string, start: number, space: string): number {
  const close = text.indexOf(`\n${space}}`, start);
  const open = text.indexOf(`\n${space}{`, start);
  const next = text.indexOf('\n\n', start);
  const hasBody = open >= 0 && (next < 0 || open < next);
  const end = hasBody && close >= 0 ? close + space.length + 2 : text.indexOf('\n', start);
  return end < 0 ? text.length : end;
}

function methodAround(text: string, pos: number): [number, number] | null {
  for (let start = lineStart(text, pos); ; start = lineStart(text, start - 1)) {
    const head = HEAD.exec(lineAt(text, start));
    if (head) {
      const end = methodEnd(text, start, head[1]);
      if (pos <= end) return [start, end];
    }
    if (start === 0) return null;
  }
}

// the methods that have a place in the game, in the order of the text
export function methodsOf(text: string): { at: number; from: number; to: number }[] {
  // one time through the lines, because the largest scripts have many megabytes. `last` is the furthest end so far
  const methods: { from: number; to: number; last: number }[] = [];
  for (let from = 0, line; from < text.length; from = line + 1) {
    line = text.indexOf('\n', from);
    if (line < 0) line = text.length;
    const head = text.startsWith('    ', from) ? HEAD.exec(text.slice(from, line)) : null;
    if (!head) continue;
    const to = methodEnd(text, from, head[1]);
    methods.push({ from, to, last: Math.max(to, methods.at(-1)?.last ?? 0) });
  }
  const around = (pos: number) => {
    let low = 0;
    for (let high = methods.length; low < high; ) {
      const mid = (low + high) >> 1;
      if (methods[mid].from <= pos) low = mid + 1;
      else high = mid;
    }
    for (let i = low - 1; i >= 0 && methods[i].last >= pos; i--) if (methods[i].to >= pos) return methods[i];
  };
  const out = new Map<number, { at: number; from: number; to: number }>();
  for (const { at, index } of heads(text)) {
    const m = out.has(at) ? undefined : around(index);
    if (m) out.set(at, { at, from: m.from, to: m.to });
  }
  return [...out.values()].sort((a, b) => a.from - b.from);
}

export function* heads(text: string): Generator<{ at: number; index: number }> {
  for (const m of text.matchAll(/^ +(?!return |await |else |throw |new |yield |case )[\w.<>[\], ]+ func_([0-9A-F]{6})\(/gm)) yield { at: parseInt(m[1], 16), index: m.index };
  for (const m of text.matchAll(/\/\/ func_([0-9A-F]{6})\b/g)) yield { at: parseInt(m[1], 16), index: m.index };
}

const MOST = 200;

function places(text: string, pattern: string, from: number, to: number, most: number): number[] {
  const re = new RegExp(pattern, 'g');
  const out: number[] = [];
  re.lastIndex = from;
  for (let m = re.exec(text); m && m.index < to && out.length < most; m = re.exec(text)) out.push(m.index);
  return out;
}

// where a value is made. From there, the places that change it
export function valuePlaces(text: string, name: string, pos: number): number[] {
  const everywhere = CELL.test(name);
  const [from, to] = everywhere ? [0, text.length] : (methodAround(text, pos) ?? [0, text.length]);
  const own = `(?<![\\w.>])${name}(?!\\w)`;
  const changes = () => places(text, `${own}(?: (?:[^\\w\\s=!<>]{1,2}|<<|>>|>>>)?= |\\+\\+|--)|(?<=\\b(?:ref|out) |&|\\+\\+|--)${own}`, from, to, MOST);
  const [first] = places(text, own, from, to, 1);
  if (first === undefined) return [];
  if (!everywhere && (pos < first || pos > first + name.length)) return [first];
  const list = changes().filter((x) => x !== first);
  return list.length ? list : [first];
}

// the place in the text of something that was found in the instructions. The functions are not in the order of the game here
export function codePlace(text: string, code: CodePlace, what: RegExp): { from: number; length: number } | null {
  let best = -1;
  let head = -1;
  for (const { at, index } of heads(text)) if (at <= code.at && at > best) [best, head] = [at, index];
  if (head < 0) return null;
  const [from, to] = methodAround(text, head) ?? [lineStart(text, head), text.indexOf('\n', head)];
  const skip = code.all.filter((a) => a >= best && a < code.at).length;
  const found = [...text.slice(from, to).matchAll(what)];
  const m = found[Math.min(skip, found.length - 1)];
  return m ? { from: from + m.index, length: m[0].length } : { from, length: 0 };
}

// the words in the code that stand for these hashes
export function wordsOf(text: string, hashes: HashKey[]): string[] {
  const out = new Set<string>();
  for (const m of text.matchAll(/\bHash(64)?\("([^"\\\n]+)"\)/g)) if (hashes.includes(m[1] ? long(name64(m[2])) : joaat(m[2]))) out.add(m[2]);
  return [...out];
}

// the decompiler only names hashes of 32 bits, and writes the longer ones as numbers
export function withLongNames(code: string, names: Map<string, string>): string {
  return code.replace(/^ *\/\/.*$|"(?:[^"\\\n]|\\.)*"|(?<![\w.])(?:0x([0-9A-F]{9,16})|(-?\d{10,20})(?:UL|L)?)(?![\w.])/gm, (all, hex?: string, number?: string) => {
    const hash = hex ? BigInt(`0x${hex}`) : number ? BigInt.asUintN(64, BigInt(number)) : null;
    const name = hash !== null && names.get(long(hash));
    return name ? `Hash64("${name}")` : all;
  });
}

const LONGEST = 60;

// the English text of the game behind each hash
export function withTexts(code: string, texts: Record<string, string>): string {
  return code.replace(/^ *\/\/.*$|\bHash\("([^"\\\n]+)"\)|"(?:[^"\\\n]|\\.)*"|(?<![\w.])(?:0x([0-9A-F]{8})|(-?\d{6,10}))(?![\w.])/gm, (all, word?: string, hex?: string, number?: string) => {
    const hash = word !== undefined ? joaat(word) : hex !== undefined ? parseInt(hex, 16) : number !== undefined ? Number(number) >>> 0 : -1;
    const text = hash < 0 ? undefined : texts[hash];
    if (!text) return all;
    const short = text.length > LONGEST ? `${text.slice(0, LONGEST)}...` : text;
    return `${all} /* "${short.replace(/\*\//g, '* /').replace(/[\r\n]+/g, ' ')}" */`;
  });
}

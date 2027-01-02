import { Engine } from '../lib/engine';
import { buildRegex, findHash, findMatches, hashIn, placeOf } from '../lib/match';
import { hashBytes } from '../lib/hashtext';
import { Archives } from '../lib/open';
import type { SearchMatch, SearchQuery, SearchTask } from '../lib/types';

const CONVERT_LIMIT = 32 * 1024 * 1024;

let engine: Engine;
let archives: Archives;
const files = new Map<number, { size: number; name: string }>();
const reader = new FileReaderSync();
let query: SearchQuery;
let re: RegExp;
let hash: ReturnType<typeof hashIn>;
let want = new Uint8Array();
let hashes: Uint8Array | undefined;
// the fast search only knows upper and lower case for the letters a to z
let isPlain = false;

const post = (m: unknown) => (self as unknown as Worker).postMessage(m);

// hashes are only text after a file is converted, as the preview does
function readable(convert: () => Uint8Array, size: number, at: number): { matches: SearchMatch[]; more: boolean; raw?: boolean } {
  if (size <= CONVERT_LIMIT) {
    try {
      const view = convert();
      const head = new DataView(view.buffer, view.byteOffset).getUint32(0, true);
      let from = 4 + head;
      for (const p of JSON.parse(new TextDecoder().decode(view.subarray(4, from))) as { kind: string; len: number }[]) {
        if (p.kind === 'text') {
          const found = findHash(view.subarray(from, from + p.len), hash!, query.maxMatchesPerFile);
          if (found.matches.length) return found;
        }
        from += p.len;
      }
    } catch {
      // not a file that can be converted
    }
  }
  const preview = `As raw bytes, at 0x${at.toString(16).toUpperCase()}`;
  return { matches: [{ line: 0, column: 0, preview, start: 0, end: 0 }], more: false, raw: true };
}

function searchScript(h: number, entry: number) {
  const { size, found, more } = engine.findInScript(h, entry, query.maxMatchesPerFile);
  const matches = found.map((f): SearchMatch => {
    const what = f.kind === 'text' ? JSON.stringify(f.what) : f.what;
    const preview = f.does && f.kind === 'native' ? f.does : f.does ? `${what} in ${f.does}` : what;
    const start = preview.indexOf(what);
    const all = found.filter((x) => x.kind === f.kind && x.what === f.what).map((x) => x.at);
    return { line: 1, column: 1, preview, start, end: start + what.length, code: { at: f.at, text: f.what, all } };
  });
  return { size, matches, more };
}

function searchFile(file: File) {
  const data = new Uint8Array(reader.readAsArrayBuffer(file));
  const found = findMatches(data, re, query.maxMatchesPerFile);
  const at = hash && !found.matches.length ? placeOf(data, hash) : -1;
  return { size: data.length, ...(at < 0 ? found : readable(() => engine.viewBytes(data, file.name), data.length, at)) };
}

function searchEntry(t: SearchTask) {
  const h = archives.open(t.ref!).h;
  archives.keepOnly(t.ref!);
  if (t.isScript) {
    const found = searchScript(h, t.entry);
    if (found.matches.length) return found;
  }
  if (!isPlain) {
    const data = engine.read(h, t.entry);
    return { size: data.length, ...findMatches(data, re, query.maxMatchesPerFile) };
  }
  const { size, data, at } = engine.find(h, t.entry, want, !query.matchCase, hashes, hash?.size);
  if (data) return { size, ...findMatches(data, re, query.maxMatchesPerFile) };
  if (at >= 0) return { size, ...readable(() => engine.view(h, t.entry), size, at) };
  return { size, matches: [], more: false };
}

self.onmessage = async (e: MessageEvent) => {
  const msg = e.data;
  if (msg.type === 'init') {
    engine = await Engine.create(msg.wasm);
    if (msg.key) engine.keyImport(new Uint8Array(msg.key));
    for (const f of msg.files as { id: number; blob: Blob; name: string }[]) {
      engine.setFile(f.id, f.blob);
      files.set(f.id, { size: f.blob.size, name: f.name });
    }
    archives = new Archives(engine, files);
    query = msg.query;
    re = buildRegex(query);
    hash = hashIn(query);
    hashes = hash ? hashBytes(hash) : undefined;
    want = new TextEncoder().encode(query.text);
    engine.scriptQuery(msg.scripts);
    isPlain = !query.regex && (query.matchCase || /^[\x00-\x7f]*$/.test(query.text));
    post({ type: 'ready' });
    return;
  }
  if (msg.type === 'batch') {
    let bytes = 0;
    let failed = 0;
    let broken = false;
    let rest: SearchTask[] = [];
    const tasks = msg.tasks as SearchTask[];
    for (const [i, t] of tasks.entries()) {
      try {
        const { size, matches, more, raw }: { size: number; matches: SearchMatch[]; more: boolean; raw?: boolean } = t.file ? searchFile(t.file) : searchEntry(t);
        bytes += size;
        if (matches.length) post({ type: 'hit', hit: { task: t.id, matches, more, raw } });
      } catch (e) {
        failed++;
        // the Rust code can not be used any more, so another worker has to do the others
        if (e instanceof WebAssembly.RuntimeError || e instanceof RangeError) {
          rest = tasks.slice(i + 1);
          broken = true;
          break;
        }
      }
    }
    post({ type: 'batchDone', count: tasks.length - rest.length, bytes, failed, memory: engine.memory, broken, rest });
  }
};

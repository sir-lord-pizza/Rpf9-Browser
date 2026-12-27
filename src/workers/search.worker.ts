import { Engine } from '../lib/engine';
import { buildRegex, findMatches } from '../lib/match';
import { Archives } from '../lib/open';
import type { SearchQuery, SearchTask } from '../lib/types';

let engine: Engine;
let archives: Archives;
const files = new Map<number, { size: number; name: string }>();
let query: SearchQuery;
let re: RegExp;

const post = (m: unknown) => (self as unknown as Worker).postMessage(m);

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
    post({ type: 'ready' });
    return;
  }
  if (msg.type === 'batch') {
    let bytes = 0;
    let failed = 0;
    for (const t of msg.tasks as SearchTask[]) {
      try {
        const data = engine.read(archives.open(t.ref).h, t.entry);
        bytes += data.length;
        const { matches, more } = findMatches(data, re, query.maxMatchesPerFile);
        if (matches.length) post({ type: 'hit', hit: { task: t.id, path: t.path, matches, more } });
      } catch {
        failed++;
      }
    }
    post({ type: 'batchDone', count: msg.tasks.length, bytes, failed });
  }
};

import zlib from 'node:zlib';
import { CsEngine } from '../src/lib/csengine';
import { methodsOf } from '../src/lib/cslinks';
import { CsReader, type CsList } from '../src/lib/csreader';
import { BUILTIN } from '../src/lib/namesources';
import { Archives } from '../src/lib/open';
import { entryName } from '../src/lib/tree';
import type { ArchiveRef } from '../src/lib/types';
import packed from '../src/wasm/rpfcs.wasm.gz?url&inline';
import { newEngine, type Game } from './game';
import { download } from './lists';
import type { Fn } from './scripts';

const SCRIPT = 89;
const KINDS = ['csharp', 'types', 'natives'];
const MOST_MEMORY = 1 << 30;

let wasm: WebAssembly.Module | null = null;

function moduleOf(): WebAssembly.Module {
  wasm ??= new WebAssembly.Module(zlib.gunzipSync(Buffer.from(packed.slice(packed.indexOf(',') + 1), 'base64')));
  return wasm;
}

export function csFunctions(code: string): Fn[] {
  return methodsOf(code).map(({ from, to, at }) => {
    const text = code.slice(from, to);
    return { name: `f_${at.toString(16)}`, head: text.slice(0, text.indexOf('\n') < 0 ? undefined : text.indexOf('\n')).trim(), text };
  });
}

// the scripts of one archive as C#
export class CsScripts {
  readonly warnings: string[] = [];
  private reader: CsReader | null = null;
  private starting: Promise<void> | null = null;
  private texts = new Map<number, Buffer>();

  constructor(
    private game: Game,
    private ref: ArchiveRef,
  ) {}

  start(): Promise<void> {
    if (this.reader) return Promise.resolve();
    this.starting ??= this.prepare().finally(() => (this.starting = null));
    return this.starting;
  }

  private async prepare() {
    const lists: CsList[] = [];
    this.warnings.length = 0;
    const jobs = BUILTIN.filter((x) => x.kind && KINDS.includes(x.kind)).flatMap((x) => x.urls.map((url) => ({ x, url, data: download(url).catch((e: Error) => e) })));
    for (const { x, url, data } of jobs) {
      const bytes = await data;
      if (bytes instanceof Error) this.warnings.push(`The list "${x.label}" could not be loaded (${bytes.message}), so some names in the code are missing.`);
      else lists.push({ label: x.label, file: url.split('/').pop()!, kind: x.kind!, bytes });
    }
    const engine = await newEngine();
    this.game.loadKeys(engine);
    const f = this.game.fileOf(this.ref);
    engine.setFile(f.id, f.blob);
    const h = new Archives(engine, new Map([[f.id, f]])).open(this.ref).h;
    const rows = this.game.rows(this.ref).filter((r) => r[4] === SCRIPT && !r[14]);
    const reader = new CsReader(engine, await CsEngine.create(moduleOf()), h, rows.map((r) => [r[0], r[2]]));
    const words = rows.map((r) => entryName(r).replace(/\.zscript$/i, '')).filter((x) => /^[a-z]\w*$/i.test(x) && !/^[0-9a-f]{16}$/i.test(x));
    if (words.length) lists.push({ label: 'the names of the scripts', file: 'names of the scripts', kind: 'csharp', bytes: new TextEncoder().encode(words.join('\n')) });
    for (const label of reader.addLists(lists)) this.warnings.push(`The list "${label}" could not be read, so some names in the code are missing.`);
    this.reader = reader;
  }

  code(entry: number): string {
    const known = this.texts.get(entry);
    if (known) return zlib.inflateRawSync(known).toString('utf8');
    const { reader } = this;
    if (!reader) throw new Error('The scripts are not read yet, call this again.');
    try {
      const { index, ready } = reader.gather(entry);
      if (!ready) reader.connect();
      const { data, memory } = reader.text(index, this.game.engine.hashNames([...new Set([...reader.numbers(entry), ...reader.members(index)])]));
      if (memory > MOST_MEMORY) this.reader = null;
      const text = Buffer.from(data);
      this.texts.set(entry, zlib.deflateRawSync(text, { level: 1 }));
      return text.toString('utf8');
    } catch (e) {
      // the WebAssembly code cannot be used again after a crash
      if (e instanceof WebAssembly.RuntimeError || e instanceof RangeError) this.reader = null;
      throw e;
    }
  }
}

import './shims';
import path from 'node:path';
import { parentPort, workerData, Worker } from 'node:worker_threads';
import zlib from 'node:zlib';
import { CsEngine } from '../src/lib/csengine';
import { CsReader, type CsList } from '../src/lib/csreader';
import { Engine } from '../src/lib/engine';
import type { HashKey } from '../src/lib/hash';
import { Archives } from '../src/lib/open';
import type { ArchiveRef } from '../src/lib/types';
import packed from '../src/wasm/rpfcs.wasm.gz?url&inline';
import plain from '../src/wasm/rpfweb.wasm?url&inline';
import { DiskFile } from './disk';

export interface CsInit {
  root: string;
  file: { id: number; name: string };
  ref: ArchiveRef;
  key: Uint8Array;
  scripts: [entry: number, hash: string][];
  lists: CsList[];
}

export interface CsReady {
  index: number;
  hashes: HashKey[];
}

type Ask = { cmd: 'connect' } | { cmd: 'gather'; entry: number } | { cmd: 'text'; index: number; names: Record<string, string> };
type Answer = { id: number; data?: unknown; error?: string; fatal?: boolean };

// the side of the thread: writing C# can take minutes, and the server has to answer in the meantime
export async function work() {
  const { root, file, ref, key, scripts, lists } = workerData as CsInit;
  const setUp = async () => {
    const engine = await Engine.create(plain);
    engine.keyImport(key);
    const { blob, size } = new DiskFile(path.join(root, file.name));
    engine.setFile(file.id, blob);
    const h = new Archives(engine, new Map([[file.id, { size, name: file.name }]])).open(ref).h;
    const wasm = new WebAssembly.Module(zlib.gunzipSync(Buffer.from(packed.slice(packed.indexOf(',') + 1), 'base64')));
    const reader = new CsReader(engine, await CsEngine.create(wasm), h, scripts);
    return { reader, refused: reader.addLists(lists) };
  };
  const ready = setUp();
  ready.catch(() => undefined);
  let isConnected = false;
  const run = async (ask: Ask | { cmd: 'start' }): Promise<unknown> => {
    const { reader, refused } = await ready;
    if (ask.cmd === 'start') return refused;
    if (ask.cmd === 'connect') {
      if (isConnected) return;
      for (const [entry] of scripts) {
        try {
          reader.addOne(entry);
        } catch {
          // the others can still be connected
        }
      }
      reader.connect();
      isConnected = true;
      return;
    }
    if (ask.cmd === 'gather') {
      const { index, ready } = reader.gather(ask.entry);
      if (!ready) reader.connect();
      return { index, hashes: [...new Set([...reader.numbers(ask.entry), ...reader.members(index)])] } satisfies CsReady;
    }
    const { data, memory } = reader.text(ask.index, ask.names);
    return { text: zlib.deflateRawSync(data, { level: 1 }), memory };
  };
  let queue = Promise.resolve();
  parentPort!.on('message', ({ id, ...ask }: { id: number } & Ask) => {
    queue = queue.then(async () => {
      try {
        parentPort!.postMessage({ id, data: await run(ask) } satisfies Answer);
      } catch (e) {
        parentPort!.postMessage({ id, error: (e as Error).message, fatal: e instanceof WebAssembly.RuntimeError || e instanceof RangeError } satisfies Answer);
      }
    });
  });
}

// the side of the server
export class CsThread {
  // it stopped, or it cannot be used again after a crash
  dead = false;
  private worker: Worker;
  private next = 1;
  private waiting = new Map<number, { resolve: (x: never) => void; reject: (e: Error) => void }>();

  constructor(init: CsInit) {
    this.worker = new Worker(new URL(import.meta.url), { workerData: init, argv: process.argv.slice(2) });
    this.worker.unref();
    this.worker.on('message', ({ id, data, error, fatal }: Answer) => {
      const w = this.waiting.get(id);
      this.waiting.delete(id);
      if (error === undefined) w?.resolve(data as never);
      else w?.reject(new Error(error));
      if (fatal) this.stop('The C# decompiler crashed on this script.');
    });
    this.worker.on('error', (e) => this.stop(e.message));
    this.worker.on('exit', () => this.stop('The C# decompiler stopped.'));
  }

  call<T>(ask: Ask | { cmd: 'start' }): Promise<T> {
    if (this.dead) return Promise.reject(new Error('The C# decompiler stopped, call this again.'));
    const id = this.next++;
    return new Promise<T>((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.worker.postMessage({ id, ...ask });
    });
  }

  stop(why: string) {
    if (this.dead) return;
    this.dead = true;
    void this.worker.terminate();
    for (const w of this.waiting.values()) w.reject(new Error(why));
    this.waiting.clear();
  }
}

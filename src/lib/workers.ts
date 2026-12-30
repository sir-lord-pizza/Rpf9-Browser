import wasmUrl from '../wasm/rpfweb.wasm?url';
import csharpFile from '../wasm/rpfcs.wasm?url';
import archive from '../workers/archive.worker.ts?worker&url';
import csharp from '../workers/csharp.worker.ts?worker&url';
import script from '../workers/script.worker.ts?worker&url';
import search from '../workers/search.worker.ts?worker&url';

// has a new name when the decompiler changed
export const csharpUrl: string = csharpFile;

const urls = { archive, csharp, script, search };
let wasm: Promise<WebAssembly.Module>;
let csharpWasm: Promise<WebAssembly.Module> | null = null;

// a new version of the website removes the files of the one before, so a page that is open keeps its own
export async function loadWorkers() {
  wasm = WebAssembly.compileStreaming(fetch(new URL(wasmUrl, import.meta.url)));
  const keep = async (name: keyof typeof urls) => {
    const res = await fetch(urls[name]);
    if (!res.ok) throw new Error(`a part of the page could not be loaded (${res.status})`);
    urls[name] = URL.createObjectURL(new Blob([await res.text()], { type: 'text/javascript' }));
  };
  if (import.meta.env.PROD) await Promise.all((Object.keys(urls) as (keyof typeof urls)[]).map(keep));
  await wasm;
}

export const wasmModule = () => wasm;

// large, and only needed for the C# code
export function csharpModule(): Promise<WebAssembly.Module> {
  csharpWasm ??= WebAssembly.compileStreaming(fetch(new URL(csharpUrl, import.meta.url))).catch((e: Error) => {
    csharpWasm = null;
    throw new Error(`The C# decompiler could not be loaded. If the website was updated a moment ago, reload the page. (${e.message})`);
  });
  return csharpWasm;
}

export const startWorker = (name: keyof typeof urls) => new Worker(urls[name], { type: 'module' });

// what the Rust programs of this page have in common
export interface WasmExports {
  memory: WebAssembly.Memory;
  alloc(len: number): number;
  dealloc(p: number, len: number): void;
  out_ptr(): number;
  out_len(): number;
  out_free(): void;
}

export async function instantiate(from: string | WebAssembly.Module, imports: WebAssembly.Imports = {}): Promise<WebAssembly.Exports> {
  return typeof from === 'string' ? (await WebAssembly.instantiateStreaming(fetch(from), imports)).instance.exports : (await WebAssembly.instantiate(from, imports)).exports;
}

export class Wasm<E extends WasmExports> {
  constructor(protected w: E) {}

  get memory(): number {
    return this.w.memory.buffer.byteLength;
  }

  // what the last call gave. Every call gives 0, or something else when it failed
  protected bytes(failed: number): Uint8Array {
    const b = new Uint8Array(this.w.memory.buffer, this.w.out_ptr(), this.w.out_len()).slice();
    this.w.out_free();
    if (failed) throw new Error(new TextDecoder().decode(b));
    return b;
  }

  protected string(failed: number): string {
    return new TextDecoder().decode(this.bytes(failed));
  }

  protected json<T>(failed: number): T {
    return JSON.parse(this.string(failed)) as T;
  }

  // gives the place and the length of each of these to `work`
  protected with<T>(list: (Uint8Array | string)[], work: (...at: number[]) => T): T {
    const at = list.map((x) => {
      const b = typeof x === 'string' ? new TextEncoder().encode(x) : x;
      const p = this.w.alloc(b.length);
      new Uint8Array(this.w.memory.buffer, p, b.length).set(b);
      return [p, b.length];
    });
    try {
      return work(...at.flat());
    } finally {
      for (const [p, len] of at) this.w.dealloc(p, len);
    }
  }
}

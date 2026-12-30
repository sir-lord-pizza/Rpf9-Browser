interface Exports {
  memory: WebAssembly.Memory;
  alloc(len: number): number;
  dealloc(p: number, len: number): void;
  out_ptr(): number;
  out_len(): number;
  out_free(): void;
  cs_init(exact: number): number;
  cs_list(kind: number, label: number, labelLen: number, p: number, len: number): number;
  cs_program(file: bigint, p: number, len: number): number;
  cs_closure(program: number): number;
  cs_tables(): number;
  cs_text(i: number, names: number, namesLen: number): number;
  cs_links(): number;
  cs_about(): number;
  cs_stats(): number;
}

export enum ListKind {
  Names = 0,
  Natives = 1,
  Labels = 2,
}

export interface CsStats {
  functions: number;
  failed: number;
  gotos: number;
  nativeCalls: number;
  nativesNamed: number;
}

// other scripts and their types, by the name in the code, with the program that has them
export interface CsLinks {
  modules: Record<string, number>;
  types: Record<string, number>;
}

export interface Closure {
  index: number;
  kept: number[];
  missing: number[];
  ready: boolean;
}

export class CsEngine {
  private w!: Exports;

  static async create(module: WebAssembly.Module): Promise<CsEngine> {
    const e = new CsEngine();
    e.w = (await WebAssembly.instantiate(module, {})).exports as unknown as Exports;
    e.json(e.w.cs_init(0));
    return e;
  }

  get memory(): number {
    return this.w.memory.buffer.byteLength;
  }

  private bytes(code: number): Uint8Array {
    const b = new Uint8Array(this.w.memory.buffer, this.w.out_ptr(), this.w.out_len()).slice();
    this.w.out_free();
    if (code) throw new Error(new TextDecoder().decode(b));
    return b;
  }

  private json<T>(code: number): T {
    return JSON.parse(new TextDecoder().decode(this.bytes(code))) as T;
  }

  private with<T>(list: Uint8Array[], work: (...at: number[]) => T): T {
    const at = list.map((b) => {
      const p = this.w.alloc(b.length);
      new Uint8Array(this.w.memory.buffer, p, b.length).set(b);
      return [p, b.length] as [number, number];
    });
    const out = work(...at.flat());
    for (const [p, len] of at) this.w.dealloc(p, len);
    return out;
  }

  addList(kind: ListKind, label: string, bytes: Uint8Array) {
    this.json(this.with([new TextEncoder().encode(label), bytes], (a, al, b, bl) => this.w.cs_list(kind, a, al, b, bl)));
  }

  // file is the hash of the name of the file, or 0
  addProgram(file: bigint, bytes: Uint8Array): { index: number; program: number } {
    return this.json(this.with([bytes], (p, len) => this.w.cs_program(file, p, len)));
  }

  closure(program: number): Closure {
    return this.json(this.w.cs_closure(program));
  }

  tables(): string[] {
    return this.json<{ refused: string[] }>(this.w.cs_tables()).refused;
  }

  text(i: number, names: Record<string, string>): { data: Uint8Array; about: string; stats: CsStats; links: CsLinks } {
    const data = this.bytes(this.with([new TextEncoder().encode(JSON.stringify(names))], (p, len) => this.w.cs_text(i, p, len)));
    return { data, links: this.json(this.w.cs_links()), about: new TextDecoder().decode(this.bytes(this.w.cs_about())), stats: this.json(this.w.cs_stats()) };
  }
}

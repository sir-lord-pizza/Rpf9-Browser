import { instantiate, Wasm, type WasmExports } from './wasm';

interface Exports extends WasmExports {
  cs_init(exact: number): number;
  cs_reserve(len: number): void;
  cs_list(kind: number, label: number, labelLen: number, p: number, len: number): number;
  cs_natives(): number;
  cs_program(file: bigint, p: number, len: number): number;
  cs_closure(program: number): number;
  cs_tables(): number;
  cs_library(readings: number): number;
  cs_save(): number;
  cs_keep(p: number, len: number): number;
  cs_better(): number;
  cs_imports(p: number, len: number): number;
  cs_shared(p: number, len: number): number;
  cs_calls(p: number, len: number): number;
  cs_text(i: number, names: number, namesLen: number): number;
  cs_members(i: number): number;
  cs_links(): number;
  cs_about(): number;
  cs_stats(): number;
}

// how much memory the work needs, because to get it in small steps is slow
const QUICK = 300 << 20;
const BETTER = 1300 << 20;
const LIBRARY = 1800 << 20;

export enum ListKind {
  Names = 0,
  Natives = 1,
  Labels = 2,
  LongNames = 3,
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
  better: boolean;
}

export class CsEngine extends Wasm<Exports> {
  static async create(module: WebAssembly.Module): Promise<CsEngine> {
    const e = new CsEngine((await instantiate(module)) as unknown as Exports);
    e.reserve(QUICK);
    e.json(e.w.cs_init(0));
    return e;
  }

  private reserve(total: number) {
    if (this.memory < total) this.w.cs_reserve(total - this.memory);
  }

  addList(kind: ListKind, label: string, bytes: Uint8Array) {
    this.json(this.with([label, bytes], (a, al, b, bl) => this.w.cs_list(kind, a, al, b, bl)));
  }

  // after the last list of natives
  joinNatives() {
    this.json(this.w.cs_natives());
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

  // the program of a script, those it uses and the places it calls there, without adding it
  imports(bytes: Uint8Array): { program: number; imports: number[]; calls: Record<number, number[]> } {
    return this.json(this.with([bytes], (p, len) => this.w.cs_imports(p, len)));
  }

  // the programs that many scripts use, from what each program uses
  shared(imports: Record<number, number[]>): number[] {
    return this.json(this.with([JSON.stringify(imports)], (p, len) => this.w.cs_shared(p, len)));
  }

  // which functions other scripts call, for the library
  setCalls(calls: Record<number, number[]>) {
    this.json(this.with([JSON.stringify(calls)], (p, len) => this.w.cs_calls(p, len)));
  }

  // slow, reads the code of every script that was added
  library(): Uint8Array {
    this.reserve(LIBRARY);
    this.json(this.w.cs_library(1));
    return this.bytes(this.w.cs_save());
  }

  keep(library: Uint8Array) {
    this.reserve(BETTER);
    this.json(this.with([library], (p, len) => this.w.cs_keep(p, len)));
  }

  better(): string[] {
    return this.json<{ refused: string[] }>(this.w.cs_better()).refused;
  }

  // hashes that are not in the code, like the members of an enum
  members(i: number): number[] {
    return this.json(this.w.cs_members(i));
  }

  // names of 64 bits have a key that starts with 0x. The texts are the English ones of the game
  text(i: number, names: Record<string, string>, texts: Record<string, string>): { data: Uint8Array; about: string[]; stats: CsStats; links: CsLinks } {
    const data = this.bytes(this.with([JSON.stringify({ names, texts })], (p, len) => this.w.cs_text(i, p, len)));
    return { data, links: this.json(this.w.cs_links()), about: this.json(this.w.cs_about()), stats: this.json(this.w.cs_stats()) };
  }
}

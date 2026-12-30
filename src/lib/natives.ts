interface Native {
  id?: string;
  rva?: string;
  name?: string;
  namespace?: string;
  params?: unknown[];
  confidence?: string;
  estimate?: string;
  estimate_confidence?: string;
}

export interface OtherName {
  source: string;
  name: string;
  sure: string;
}

export interface NativeRow {
  hash: string;
  // the place in the game, or 0
  at: number;
  space: string;
  name: string;
  all: OtherName[];
}

type Row = NativeRow & { native: Native };

const unnamed = (name: string) => name.startsWith('_0x');
const bare = (name: string) => name.replace(/^.*(?:::|\.)/, '').replace(/^_/, '');

function howSure(confidence = ''): string {
  if (confidence.includes('conflict')) return 'probably wrong';
  if (/verified|behaviour|official|consensus|adjudicated/.test(confidence)) return 'checked in the game';
  if (/corroborated|high/.test(confidence)) return 'very likely';
  if (/inferred|medium|layout|exe|model/.test(confidence)) return 'likely';
  return 'not checked';
}

// ViceHook has one list with a namespace in each native, OpenRage has a list for each namespace
function* rowsIn(text: string, source: string): Generator<Row> {
  const all = JSON.parse(text) as Record<string, unknown>;
  const own = all.natives as Record<string, Native> | undefined;
  const list: [space: string, name: string, hash: string, native: Native][] = own
    ? Object.entries(own).map(([name, n]) => [n.namespace ?? '', name, n.id ?? '', n])
    : Object.entries(all).flatMap(([space, m]) => (m && typeof m === 'object' ? Object.entries(m as Record<string, Native>).map(([hash, n]): [string, string, string, Native] => [space, n?.name ?? '', hash, n]) : []));
  for (const [space, name, hash, native] of list) {
    if (!name) continue;
    const names = unnamed(name) ? [] : [{ source, name: space ? `${space}::${name}` : name, sure: howSure(native.confidence) }];
    if (unnamed(name) && native.estimate) names.push({ source, name: native.estimate, sure: 'a guess' });
    yield { hash: hash.toLowerCase(), at: parseInt(native.rva ?? '', 16) || 0, space, name, all: names, native };
  }
}

// joins lists of natives. The first list goes first, except where it only has a made up number
export class NativeNames {
  private rows = new Map<string, Row>();
  private shown: Map<string, Row> | null = null;

  add(text: string, source: string) {
    this.shown = null;
    for (const row of rowsIn(text, source)) {
      if (!/^0x[0-9a-f]{1,16}$/.test(row.hash)) continue;
      const old = this.rows.get(row.hash);
      if (!old) {
        this.rows.set(row.hash, row);
        continue;
      }
      if (unnamed(old.name) && !unnamed(row.name)) [old.name, old.space] = [row.name, row.space];
      // only OpenRage has parameters that are objects, with a type and a name
      if (typeof old.native.params?.[0] !== 'object' && typeof row.native.params?.[0] === 'object') old.native = row.native;
      old.at ||= row.at;
      old.all.push(...row.all);
    }
  }

  get size(): number {
    return this.rows.size;
  }

  all(): Iterable<NativeRow> {
    return this.rows.values();
  }

  // by the name as the code writes it, with the namespace
  find(space: string, name: string): NativeRow | undefined {
    if (!this.shown) {
      this.shown = new Map();
      for (const r of this.rows.values()) this.shown.set(`${r.space || 'UNKNOWN'}.${r.name}`, r);
    }
    return this.shown.get(`${space}.${name}`);
  }

  // one list for the C# decompiler, in the form of OpenRage
  get text(): string {
    const out: Record<string, Record<string, Native>> = {};
    for (const r of this.rows.values()) {
      const { params, ...native } = r.native;
      (out[r.space || 'UNKNOWN'] ??= {})[r.hash] = { ...native, name: r.name, ...(typeof params?.[0] === 'object' ? { params } : {}) };
    }
    return this.rows.size ? JSON.stringify(out) : '';
  }
}

export function otherNames(row: NativeRow): OtherName[] {
  const seen = new Set([bare(row.name)]);
  return row.all.filter((x) => !seen.has(bare(x.name)) && seen.add(bare(x.name)));
}

// the types of the arguments in the list of OpenRage belong to its own names, so for C# that list goes first
export const openRageFirst = <T extends { file: string }>(lists: T[]): T[] => [...lists].sort((a, b) => Number(b.file.includes('merged')) - Number(a.file.includes('merged')));

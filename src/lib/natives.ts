interface Native {
  id?: string;
  rva?: string;
  name?: string;
  namespace?: string;
  params?: unknown[];
}

interface Row {
  hash: string;
  space: string;
  name: string;
  native: Native;
}

// ViceHook has one list with a namespace in each native, OpenRage has a list for each namespace
export function* nativeRows(text: string): Generator<Row> {
  const all = JSON.parse(text) as Record<string, unknown>;
  const own = all.natives as Record<string, Native> | undefined;
  if (own) {
    for (const [name, native] of Object.entries(own)) yield { hash: native.id ?? '', space: native.namespace ?? '', name, native };
    return;
  }
  for (const [space, list] of Object.entries(all)) {
    if (!list || typeof list !== 'object') continue;
    for (const [hash, native] of Object.entries(list as Record<string, Native>)) yield { hash, space, name: native?.name ?? '', native };
  }
}

// one list for the C# decompiler, in the form of OpenRage. The first list goes first, except where it only has a made up number
export class NativeNames {
  private rows = new Map<string, Row>();

  add(text: string) {
    for (const row of nativeRows(text)) {
      const key = row.hash.toLowerCase();
      if (!/^0x[0-9a-f]{1,16}$/.test(key) || !row.name) continue;
      // only OpenRage has parameters that are objects, with a type and a name
      if (typeof row.native.params?.[0] !== 'object') row.native = {};
      const old = this.rows.get(key);
      if (!old) this.rows.set(key, row);
      else {
        if (old.name.startsWith('_0x')) [old.name, old.space] = [row.name, row.space];
        if (!old.native.params) old.native = row.native;
      }
    }
  }

  get text(): string {
    const out: Record<string, Record<string, Native>> = {};
    for (const [hash, r] of this.rows) (out[r.space || 'UNKNOWN'] ??= {})[hash] = { ...r.native, name: r.name };
    return this.rows.size ? JSON.stringify(out) : '';
  }
}

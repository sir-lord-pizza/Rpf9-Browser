import { BUILTIN } from '../src/lib/namesources';
import { openRageFirst } from '../src/lib/natives';
import { download } from './lists';

export interface Native {
  name: string;
  id: string;
  params: string[];
  returns: string;
  sources: string[];
}

interface Entry {
  name?: string;
  id?: string;
  rva?: string;
  namespace?: string;
  params?: (string | { type: string; name: string })[];
  ret?: string | null;
  return_type?: string;
  confidence?: string;
}

const unnamed = (n: string) => /(^|\.)_0x/.test(n);

// both lists have every native: the first one that has a name for it gives the name
export async function natives(): Promise<Native[]> {
  const out = new Map<number | string, Native>();
  // the same order as in the C# code
  for (const x of openRageFirst(BUILTIN.filter((x) => x.kind === 'natives').map((x) => ({ ...x, file: x.urls[0] })))) {
    const table = JSON.parse(new TextDecoder().decode(await download(x.urls[0]))) as Record<string, Record<string, Entry>>;
    const list: Entry[] = table.natives
      ? Object.entries(table.natives).map(([name, e]) => ({ ...e, name: `${e.namespace}.${name}` }))
      : Object.entries(table).flatMap(([ns, m]) => (typeof m === 'object' ? Object.entries(m).map(([id, e]) => ({ ...e, id, name: `${ns}.${e.name}` })) : []));
    for (const e of list) {
      // the place in the game is the same in every list, but not every native has one
      const at = e.rva ? parseInt(e.rva, 16) : e.id!;
      const old = out.get(at);
      const params = (e.params ?? []).map((p) => (typeof p === 'string' ? p : `${p.type} ${p.name}`));
      const source = `${x.label.split(':')[0]}: ${unnamed(e.name!) ? 'no name' : e.name} (${e.confidence ?? 'unknown'})`;
      const n = old ?? { name: e.name!, id: e.id!, params, returns: '', sources: [] };
      if (unnamed(n.name) && !unnamed(e.name!)) n.name = e.name!;
      // names of parameters say more than their types alone
      if (params.length && params.every((p) => p.includes(' '))) n.params = params;
      n.returns = e.return_type ?? n.returns ?? '';
      if (!n.returns) n.returns = e.ret ?? '';
      n.sources.push(source);
      out.set(at, n);
    }
  }
  return [...out.values()];
}

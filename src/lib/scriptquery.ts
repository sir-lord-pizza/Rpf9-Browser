import { joaat, name64 } from './hash';
import { buildRegex } from './match';
import type { NativeNames } from './natives';
import type { ScriptQuery, SearchQuery } from './types';
import { viewer } from './viewer';

export const hashIn = (q: SearchQuery) => (q.regex ? null : viewer().hashText(q.text));

// what a search has to look for in the instructions of a script, where natives are only an address
export function scriptQuery(q: SearchQuery, natives: NativeNames | null): ScriptQuery {
  const text = q.text.trim();
  const hash = hashIn(q);
  const name = hash || q.regex ? undefined : /^(?:Hash(?:64)?\(")?([\w@.:-]{3,})(?:"\))?$/.exec(text)?.[1];
  // scripts have models by the long hash, and most other things by the short one
  const hashes = hash?.size === 4 ? hash.values.map(Number) : name ? [joaat(name)] : [];
  const hashes64 = hash?.size === 8 ? hash.values : name ? [String(name64(name))] : [];
  const out: ScriptQuery = { hashes, hashes64, natives: [], text: q.regex ? '' : q.matchCase ? text : text.toLowerCase(), exact: q.matchCase, table: '' };
  const re = buildRegex({ ...q, text });
  const fits = (x: string) => {
    re.lastIndex = 0;
    return re.test(x);
  };
  for (const n of natives?.all ?? []) {
    if (!n.at) continue;
    const shown = n.space ? `${n.space}.${n.name}` : n.name;
    // the other lists write the name with ::
    if (text.length > 2 && (fits(shown) || n.all.some((x) => fits(x.name) || fits(x.name.replace('::', '.'))))) out.natives.push(n.at);
    out.table += `${n.at.toString(16)}\t${shown}\n`;
  }
  return out;
}

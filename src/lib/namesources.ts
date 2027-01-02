import { get, set } from 'idb-keyval';
import lists from '../../shared/names.json';

export enum Format {
  Paths = 0,
  Words = 1,
  Table = 2,
  Json = 3,
  Auto = 9,
}

// lists that only the script decompilers use, the last two are only for C#
export type ScriptNames = 'natives' | 'types' | 'csharp' | 'labels';

export interface NameSource {
  id: string;
  label: string;
  description: string;
  homepage: string;
  urls: string[];
  format: Format;
  size: string;
  custom?: boolean;
  unconfirmed?: boolean;
  kind?: ScriptNames;
  // off until someone turns it on
  optional?: boolean;
}

// shared with the desktop app. The lists of OpenRage for C# are of the same version as the decompiler in crates/rpfcs,
// because it has to be able to read them
export const BUILTIN: NameSource[] = (lists as NameSource[]).map((x) => ({ ...x, urls: x.urls.map((url) => new URL(url, document.baseURI).href) }));

export interface CustomFile {
  name: string;
  text: Uint8Array;
}

const isOptional = (id: string) => BUILTIN.some((x) => x.id === id && x.optional);

// the optional lists that are on, or the other lists that are off
function changed(optional: boolean): string[] {
  try {
    return JSON.parse(localStorage.getItem(optional ? 'nameSourcesOn' : 'nameSourcesOff') ?? '[]') as string[];
  } catch {
    return [];
  }
}

const CACHE_MS = 60 * 60 * 1000;

export const sources = {
  custom(): NameSource[] {
    try {
      return JSON.parse(localStorage.getItem('nameSourcesCustom') ?? '[]') as NameSource[];
    } catch {
      return [];
    }
  },
  all(): NameSource[] {
    return [...BUILTIN, ...this.custom()];
  },
  // gives what is wrong with the address, or nothing
  addUrl(url: string): string {
    if (!/^https:\/\/./.test(url)) return 'The address has to start with https://.';
    const list = this.custom();
    if (list.some((s) => s.urls.includes(url))) return 'This address is in the list already.';
    const name = url.split('/').pop() || url;
    list.push({ id: `url:${url}`, label: name, description: url, homepage: url, urls: [url], format: Format.Auto, size: '', custom: true });
    localStorage.setItem('nameSourcesCustom', JSON.stringify(list));
    return '';
  },
  remove(id: string) {
    localStorage.setItem('nameSourcesCustom', JSON.stringify(this.custom().filter((s) => s.id !== id)));
  },
  enabled(id: string): boolean {
    const optional = isOptional(id);
    return changed(optional).includes(id) === optional;
  },
  setEnabled(id: string, on: boolean) {
    const optional = isOptional(id);
    const list = changed(optional).filter((x) => x !== id);
    if (on === optional) list.push(id);
    localStorage.setItem(optional ? 'nameSourcesOn' : 'nameSourcesOff', JSON.stringify(list));
  },
  files: async () => (await get<CustomFile[]>('customNames')) ?? [],
  setFiles: (list: CustomFile[]) => set('customNames', list),
};

// within the hour this browser's copy is used, after that the browser asks the server if the file changed
export async function fetchSource(url: string): Promise<Uint8Array> {
  const key = `src:${url}`;
  const cached = await get<{ data: Uint8Array; at: number }>(key).catch(() => undefined);
  if (cached && Date.now() - cached.at < CACHE_MS) return cached.data;
  try {
    const res = await fetch(url, { cache: 'no-cache', credentials: 'omit', referrerPolicy: 'no-referrer' });
    if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
    const data = new Uint8Array(await res.arrayBuffer());
    await set(key, { data, at: Date.now() }).catch(() => undefined);
    return data;
  } catch (e) {
    if (cached) return cached.data;
    throw e;
  }
}

export interface ScriptList {
  label: string;
  file: string;
  kind: ScriptNames;
  bytes: Uint8Array | null;
  problem: string;
}

export function scriptLists(...kinds: ScriptNames[]): Promise<ScriptList[]> {
  return Promise.all(
    sources
      .all()
      .filter((x) => x.kind && kinds.includes(x.kind) && sources.enabled(x.id))
      .flatMap((x) => x.urls.map((url) => ({ label: x.label, kind: x.kind!, file: url.split('/').pop()!, url })))
      .map(async ({ url, ...x }) => {
        try {
          return { ...x, bytes: await fetchSource(url), problem: '' };
        } catch (e) {
          return { ...x, bytes: null, problem: `could not be downloaded (${(e as Error).message})` };
        }
      }),
  );
}

export function detect(text: Uint8Array): Format[] {
  const head = new TextDecoder().decode(text.subarray(0, 2048)).trimStart();
  if (head.startsWith('{')) return [Format.Json];
  const first = head.split('\n').find((l) => l.trim() && !l.startsWith('#')) ?? '';
  const second = head.split('\n').filter((l) => l.trim() && !l.startsWith('#'))[1] ?? '';
  if ([first, second].some((l) => /^(0x)?[0-9a-fA-F]{8}\t/.test(l))) return [Format.Table];
  return [Format.Paths, Format.Words];
}

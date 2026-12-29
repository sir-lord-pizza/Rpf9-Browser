import { get, set } from 'idb-keyval';

export enum Format {
  Paths = 0,
  Words = 1,
  Table = 2,
  Json = 3,
  Auto = 9,
}

// lists that only the script decompiler uses
export type ScriptNames = 'natives' | 'types';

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
}

const RAW = 'https://raw.githubusercontent.com';

export const BUILTIN: NameSource[] = [
  {
    id: 'rpf9-browser',
    label: 'RPF9 Browser finds',
    description: 'Names found and checked by this project. Kept in this repository.',
    homepage: 'https://github.com/sir-lord-pizza/Rpf9-Browser/blob/main/public/names/rpf9-browser-names.txt',
    urls: [new URL('names/rpf9-browser-names.txt', document.baseURI).href],
    format: Format.Auto,
    size: '10 KB',
  },
  {
    id: 'rpf9-browser-unsure',
    label: 'RPF9 Browser finds: not confirmed',
    description: 'Names whose hash matches, but whose meaning the data does not confirm. They may be random matches.',
    homepage: 'https://github.com/sir-lord-pizza/Rpf9-Browser/blob/main/public/names/rpf9-browser-names-unsure.txt',
    urls: [new URL('names/rpf9-browser-names-unsure.txt', document.baseURI).href],
    format: Format.Auto,
    size: '1 KB',
    unconfirmed: true,
  },
  {
    id: 'vicerpf',
    label: 'vicerpf file names',
    description: 'The main list of archive file names, found in the game files by the vicerpf project.',
    homepage: 'https://github.com/0x000NULL/vicerpf',
    urls: [`${RAW}/0x000NULL/vicerpf/main/names/vicerpf-names.tsv.gz`],
    format: Format.Paths,
    size: '4 MB',
  },
  {
    id: 'tarekmania-confirmed',
    label: 'gta6-namehash: confirmed',
    description: 'Names that GTA VI projects matched to real hashes of the game.',
    homepage: 'https://github.com/tarekmania/gta6-namehash',
    urls: [`${RAW}/tarekmania/gta6-namehash/main/confirmed.json`],
    format: Format.Json,
    size: '0.2 MB',
  },
  {
    id: 'tarekmania-exe',
    label: 'gta6-namehash: game parser',
    description: 'Field and structure names matched to the parser table of the game executable.',
    homepage: 'https://github.com/tarekmania/gta6-namehash',
    urls: [`${RAW}/tarekmania/gta6-namehash/main/exe.json`],
    format: Format.Json,
    size: '0.1 MB',
  },
  {
    id: 'tarekmania-dictionary',
    label: 'gta6-namehash: GTA V candidates',
    description: 'Names from GTA V lists. Many of them are used in GTA VI too.',
    homepage: 'https://github.com/tarekmania/gta6-namehash',
    urls: [`${RAW}/tarekmania/gta6-namehash/main/dictionary.json`],
    format: Format.Json,
    size: '16 MB',
  },
  {
    id: 'sixng',
    label: 'SixNG: meta field names',
    description: 'Field, structure and enum names of meta data, with their exact upper and lower case.',
    homepage: 'https://github.com/holdmysocks/SixNG',
    urls: [`${RAW}/holdmysocks/SixNG/master/crates/sixng-core/src/names_exe.txt`],
    format: Format.Words,
    size: '0.05 MB',
  },
  {
    id: 'rage-tools-vi',
    label: 'rage-tools-vi names',
    description: 'Hash names collected by the rage-tools-vi project.',
    homepage: 'https://github.com/lynxnathan/rage-tools-vi',
    urls: [`${RAW}/lynxnathan/rage-tools-vi/main/handoff/names.tsv`],
    format: Format.Table,
    size: '2.5 MB',
  },
  {
    id: 'nothgm',
    label: 'gta6-hash-database',
    description: 'A large community database of 1.7 million hashes and their names, from many sources.',
    homepage: 'https://github.com/NotHGM/gta6-hash-database',
    urls: [...'0123456789abcdef'].map((x) => `${RAW}/NotHGM/gta6-hash-database/main/data/community/hashes_${x}.tsv`),
    format: Format.Table,
    size: '87 MB',
  },
  {
    id: 'vicehook-natives',
    label: 'ViceHook: native names',
    description: 'Names of natives, the functions of the game that scripts call. Only downloaded when you open a script.',
    homepage: 'https://github.com/0x000NULL/vicehook',
    urls: [`${RAW}/0x000NULL/vicehook/main/data/natives-1794606036.json`],
    format: Format.Json,
    size: '1.2 MB',
    kind: 'natives',
  },
  {
    id: 'openrage-natives',
    label: 'OpenRage: native names',
    description: 'More names of natives, for those that ViceHook has no name for. Most are made up from what the native does, so they are not the names of the game. Only downloaded when you open a script.',
    homepage: 'https://github.com/ragetools/openrage',
    urls: [`${RAW}/ragetools/openrage/main/assets/gta6_script_names/natives-gta6-merged.json`],
    format: Format.Json,
    size: '3.8 MB',
    kind: 'natives',
  },
  {
    id: 'openrage-types',
    label: 'OpenRage: script type and method names',
    description: 'Names of types and methods inside scripts. Each name has the hash that the script stores. Only downloaded when you open a script.',
    homepage: 'https://github.com/ragetools/openrage',
    urls: ['names-types', 'names-methods'].map((x) => `${RAW}/ragetools/openrage/main/assets/gta6_script_names/${x}.tsv`),
    format: Format.Table,
    size: '0.2 MB',
    kind: 'types',
  },
];

export interface CustomFile {
  name: string;
  text: Uint8Array;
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
  addUrl(url: string) {
    const list = this.custom();
    const name = url.split('/').pop() || url;
    list.push({ id: `url:${url}`, label: name, description: url, homepage: url, urls: [url], format: Format.Auto, size: '', custom: true });
    localStorage.setItem('nameSourcesCustom', JSON.stringify(list));
  },
  remove(id: string) {
    localStorage.setItem('nameSourcesCustom', JSON.stringify(this.custom().filter((s) => s.id !== id)));
  },
  enabled(id: string): boolean {
    try {
      return (JSON.parse(localStorage.getItem('nameSourcesOff') ?? '[]') as string[]).indexOf(id) < 0;
    } catch {
      return true;
    }
  },
  setEnabled(id: string, on: boolean) {
    let off: string[] = [];
    try {
      off = JSON.parse(localStorage.getItem('nameSourcesOff') ?? '[]');
    } catch {
      off = [];
    }
    off = off.filter((x) => x !== id);
    if (!on) off.push(id);
    localStorage.setItem('nameSourcesOff', JSON.stringify(off));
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

export function detect(text: Uint8Array): Format[] {
  const head = new TextDecoder().decode(text.subarray(0, 2048)).trimStart();
  if (head.startsWith('{')) return [Format.Json];
  const first = head.split('\n').find((l) => l.trim() && !l.startsWith('#')) ?? '';
  const second = head.split('\n').filter((l) => l.trim() && !l.startsWith('#'))[1] ?? '';
  if ([first, second].some((l) => /^(0x)?[0-9a-fA-F]{8}\t/.test(l))) return [Format.Table];
  return [Format.Paths, Format.Words];
}

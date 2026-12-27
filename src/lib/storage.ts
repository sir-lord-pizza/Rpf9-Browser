import { del, get, set } from 'idb-keyval';

export const DEFAULT_NAMES_URL = 'https://raw.githubusercontent.com/0x000NULL/vicerpf/main/names/vicerpf-names.tsv.gz';

export interface CustomNames {
  name: string;
  text: Uint8Array;
}

export const storage = {
  getKey: () => get<Uint8Array>('keyfile'),
  setKey: (b: Uint8Array) => set('keyfile', b),
  clearKey: () => Promise.all([del('keyfile'), del('fieldNames')]),
  getFieldNames: () => get<Uint8Array>('fieldNames'),
  setFieldNames: (b: Uint8Array) => set('fieldNames', b),
  getNamesCache: () => get<{ url: string; data: Uint8Array; at: number }>('namesCache'),
  setNamesCache: (url: string, data: Uint8Array) => set('namesCache', { url, data, at: Date.now() }),
  clearNamesCache: () => del('namesCache'),
  getCustomNames: async () => (await get<CustomNames[]>('customNames')) ?? [],
  setCustomNames: (list: CustomNames[]) => set('customNames', list),
  get namesUrl(): string {
    return localStorage.getItem('namesUrl') || DEFAULT_NAMES_URL;
  },
  set namesUrl(v: string) {
    if (v && v !== DEFAULT_NAMES_URL) localStorage.setItem('namesUrl', v);
    else localStorage.removeItem('namesUrl');
  },
  get namesEnabled(): boolean {
    return localStorage.getItem('namesEnabled') !== '0';
  },
  set namesEnabled(v: boolean) {
    localStorage.setItem('namesEnabled', v ? '1' : '0');
  },
};

export async function gunzipIfNeeded(data: Uint8Array): Promise<Uint8Array> {
  if (data[0] !== 0x1f || data[1] !== 0x8b) return data;
  const stream = new Blob([data as BlobPart]).stream().pipeThrough(new DecompressionStream('gzip'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

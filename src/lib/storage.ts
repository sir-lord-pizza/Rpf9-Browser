import { del, get, set } from 'idb-keyval';

export const storage = {
  getKey: () => get<Uint8Array>('keyfile'),
  setKey: (b: Uint8Array) => set('keyfile', b),
  clearKey: () => Promise.all([del('keyfile'), del('fieldNames')]),
  getFieldNames: () => get<Uint8Array>('fieldNames'),
  setFieldNames: (b: Uint8Array) => set('fieldNames', b),
};

export async function gunzipIfNeeded(data: Uint8Array): Promise<Uint8Array> {
  if (data[0] !== 0x1f || data[1] !== 0x8b) return data;
  const stream = new Blob([data as BlobPart]).stream().pipeThrough(new DecompressionStream('gzip'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

export async function gzip(data: Uint8Array): Promise<Uint8Array> {
  const stream = new Blob([data as BlobPart]).stream().pipeThrough(new CompressionStream('gzip'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

import { del, get, set } from 'idb-keyval';
import type { CsList } from './csreader';
import { csharpUrl } from './workers';

// the finished work on the scripts that many others use, kept in this browser
const INDEX = 'csharp-shared';
const MOST_SAVED = 4;

interface Saved {
  key: string;
  size: number;
  used: number;
}

const list = async () => (await get<Saved[]>(INDEX)) ?? [];
const place = (key: string) => `${INDEX}:${key}`;
const hex = (b: ArrayBuffer) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, '0')).join('');

// other scripts, other lists or another decompiler give other work
export async function sharedKey(lists: CsList[], scripts: [hash: string, size: number][]): Promise<string | null> {
  if (!crypto.subtle) return null;
  const digest = (b: Uint8Array) => crypto.subtle.digest('SHA-256', b as BufferSource).then(hex);
  const parts = await Promise.all(lists.map(async (x) => [x.kind, x.label, x.file, await digest(x.bytes)]));
  return digest(new TextEncoder().encode(JSON.stringify([csharpUrl, parts, scripts])));
}

// a full or blocked storage only means that the work is done again next time
async function quietly<T>(work: () => Promise<T>, instead: T): Promise<T> {
  try {
    return await work();
  } catch (e) {
    console.warn('C# decompiler: the storage of the browser', e);
    return instead;
  }
}

export const savedWork = {
  read: (key: string) =>
    quietly(async () => {
      const data = await get<Uint8Array>(place(key));
      if (data) await set(INDEX, (await list()).map((x) => (x.key === key ? { ...x, used: Date.now() } : x)));
      return data ?? null;
    }, null),

  write: (key: string, data: Uint8Array) =>
    quietly(async () => {
      const all = [{ key, size: data.length, used: Date.now() }, ...(await list()).filter((x) => x.key !== key)].sort((a, b) => b.used - a.used);
      await Promise.all(all.slice(MOST_SAVED).map((x) => del(place(x.key))));
      await set(place(key), data);
      await set(INDEX, all.slice(0, MOST_SAVED));
    }, undefined),

  forget: (key: string) =>
    quietly(async () => {
      await del(place(key));
      await set(INDEX, (await list()).filter((x) => x.key !== key));
    }, undefined),

  size: () => quietly(async () => (await list()).reduce((n, x) => n + x.size, 0), 0),

  clear: () =>
    quietly(async () => {
      await Promise.all((await list()).map((x) => del(place(x.key))));
      await del(INDEX);
    }, undefined),
};

import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';

const DAY = 24 * 60 * 60 * 1000;
const DIR = path.join(process.env.LOCALAPPDATA ?? process.env.XDG_CACHE_HOME ?? path.join(os.homedir(), '.cache'), 'rpf9-mcp');

// a day old copy is good enough, and an old one is better than none
export async function download(url: string): Promise<Uint8Array> {
  const file = path.join(DIR, crypto.createHash('sha1').update(url).digest('hex'));
  const age = fs.existsSync(file) ? Date.now() - fs.statSync(file).mtimeMs : Infinity;
  if (age < DAY) return unzip(fs.readFileSync(file));
  try {
    const res = await fetch(url, { signal: AbortSignal.timeout(30_000) });
    if (!res.ok) throw new Error(`${res.status} ${res.statusText}`);
    const data = new Uint8Array(await res.arrayBuffer());
    try {
      fs.mkdirSync(DIR, { recursive: true });
      const part = `${file}.${process.pid}`;
      fs.writeFileSync(part, data);
      fs.renameSync(part, file);
    } catch {
      // without a cache it is downloaded again next time
    }
    return unzip(data);
  } catch (e) {
    if (age < Infinity) return unzip(fs.readFileSync(file));
    throw e;
  }
}

function unzip(b: Uint8Array): Uint8Array {
  return b[0] === 0x1f && b[1] === 0x8b ? zlib.gunzipSync(b) : new Uint8Array(b);
}

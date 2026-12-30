const M = (1n << 64n) - 1n;
const rot = (x: bigint, r: bigint) => ((x << r) | (x >> (64n - r))) & M;

// a hash of 32 bits as a number, or one of 64 bits as 0x and 16 digits, because a number here is not that exact
export type HashKey = number | string;

export const long = (hash: bigint): string => `0x${hash.toString(16).toUpperCase().padStart(16, '0')}`;

export function joaat(s: string): number {
  let h = 0;
  for (const c of new TextEncoder().encode(s.toLowerCase())) {
    h = (h + c) >>> 0;
    h = (h + (h << 10)) >>> 0;
    h = (h ^ (h >>> 6)) >>> 0;
  }
  h = (h + (h << 3)) >>> 0;
  h = (h ^ (h >>> 11)) >>> 0;
  return (h + (h << 15)) >>> 0;
}

// the low half of MurmurHash3 x64 128 with seed 0, which names files in archives
export function name64(s: string): bigint {
  const d = new TextEncoder().encode(s.toLowerCase());
  const u64 = (at: number, n = 8) => {
    let v = 0n;
    for (let i = Math.min(n, d.length - at) - 1; i >= 0; i--) v = (v << 8n) | BigInt(d[at + i]);
    return v;
  };
  const mix = (k: bigint) => {
    k ^= k >> 33n;
    k = (k * 0xff51afd7ed558ccdn) & M;
    k ^= k >> 33n;
    k = (k * 0xc4ceb9fe1a85ec53n) & M;
    return k ^ (k >> 33n);
  };
  const c1 = 0x87c37b91114253d5n;
  const c2 = 0x4cf5ad432745937fn;
  const one = (k: bigint) => (rot((k * c1) & M, 31n) * c2) & M;
  const two = (k: bigint) => (rot((k * c2) & M, 33n) * c1) & M;
  let h1 = 0n;
  let h2 = 0n;
  const end = d.length - (d.length % 16);
  for (let i = 0; i < end; i += 16) {
    h1 ^= one(u64(i));
    h1 = ((rot(h1, 27n) + h2) * 5n + 0x52dce729n) & M;
    h2 ^= two(u64(i + 8));
    h2 = ((rot(h2, 31n) + h1) * 5n + 0x38495ab5n) & M;
  }
  if (d.length > end + 8) h2 ^= two(u64(end + 8));
  if (d.length > end) h1 ^= one(u64(end));
  const n = BigInt(d.length);
  h1 ^= n;
  h2 ^= n;
  h1 = (h1 + h2) & M;
  h2 = (h2 + h1) & M;
  h1 = mix(h1);
  h2 = mix(h2);
  return (h1 + h2) & M;
}

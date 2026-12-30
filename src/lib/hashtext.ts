import { long, type HashKey } from './hash';

export interface HashText {
  // 4 or 8 bytes
  size: number;
  // a number of 8 digits can be a hash in hex, but also a normal number
  values: bigint[];
}

const hexOf = (v: bigint, size: number) => v.toString(16).padStart(size * 2, '0');
const signed = (v: bigint, size: number) => BigInt.asIntN(size * 8, v);

// reads a hash in every way that people and the game files write one: 0x0EE2DFB2, 0ee2dfb2, 249749426, -1718321218
export function hashText(text: string): HashText | null {
  const t = text.trim();
  const hex = /^_?(0x)?([0-9a-f]{8}|[0-9a-f]{16})$/i.exec(t) ?? /^_?(0x)([0-9a-f]{5,16})$/i.exec(t);
  const number = /^-?\d{7,20}$/.test(t) ? BigInt(t) : null;
  const values: bigint[] = [];
  let size = 4;
  if (hex) {
    values.push(BigInt(`0x${hex[2]}`));
    size = hex[2].length > 8 ? 8 : 4;
  }
  if (number !== null && number < 2n ** 64n && number >= -(2n ** 63n)) {
    if (!hex) size = number < 2n ** 32n && number >= -(2n ** 31n) ? 4 : 8;
    values.push(BigInt.asUintN(size * 8, number));
  }
  return values.length ? { size, values } : null;
}

export const keysOf = (h: HashText): HashKey[] => h.values.map((v) => (h.size === 4 ? Number(v) : long(v)));

const bytesOf = (hex: string) => hex.match(/../g)!;

// the bytes in both orders, because both are used in the game files
export function hashBytes(h: HashText): Uint8Array {
  return Uint8Array.from(
    h.values.flatMap((v) => {
      const b = bytesOf(hexOf(v, h.size)).map((x) => parseInt(x, 16));
      return [...[...b].reverse(), ...b];
    }),
  );
}

// a regular expression for all ways to write the hash, never as a part of something longer
export function hashPattern(h: HashText, names: string[] = []): string {
  const hex = h.values.flatMap((v) => {
    const full = hexOf(v, h.size);
    return [`(?:0x)?${full}`, `0x0*${v.toString(16)}`, bytesOf(full).reverse().join('')];
  });
  const numbers = h.values.flatMap((v) => [...new Set([v, signed(v, h.size)])].map(String));
  const words = names.map((n) => n.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  return [`(?<![0-9a-f])(?:${hex.join('|')})(?![0-9a-f])`, `(?<![0-9a-z_.-])(?:${numbers.join('|')})(?![0-9a-z_.])`, ...(words.length ? [`(?<!\\w)(?:${words.join('|')})(?!\\w)`] : [])].join('|');
}

// the other common way to write it, to show what is searched for too
export function hashOther(h: HashText, text: string): string {
  const v = h.values[0];
  const hex = `0x${hexOf(v, h.size).toUpperCase()}`;
  return /^-?\d+$/.test(text.trim()) && h.values.length === 1 ? hex : String(signed(v, h.size));
}

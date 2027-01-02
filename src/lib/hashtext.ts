import type { HashKey } from './hash';

// a hash in every way that people and the game files write one. The Rust code makes this, see `viewer().hashText`
export interface HashText {
  // 4 or 8 bytes
  size: number;
  // as normal numbers. A number of 8 digits can be a hash in hex too, so there can be more than one
  values: string[];
  keys: HashKey[];
  // a regular expression for all ways to write it, never as a part of something longer
  pattern: string;
  // in both orders, because both are used in the game files
  bytes: number[];
  // the other common way to write it, to show what is searched for too
  other: string;
}

// the same for its names
export function withNames(h: HashText, names: string[]): string {
  const words = names.map((n) => n.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
  return words.length ? `${h.pattern}|(?<!\\w)(?:${words.join('|')})(?!\\w)` : h.pattern;
}

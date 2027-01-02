import { viewer } from './viewer';

export interface OtherName {
  source: string;
  name: string;
  sure: string;
}

export interface NativeRow {
  // the place in the game, or 0
  at: number;
  space: string;
  name: string;
  all: OtherName[];
  // the names that are really different from its own
  others: OtherName[];
}

// lists of natives, joined to one
export class NativeNames {
  readonly all: NativeRow[];
  private shown: Map<string, NativeRow>;

  constructor(lists: { label: string; file: string; bytes: Uint8Array }[]) {
    this.all = viewer().natives(openRageFirst(lists.map((x) => ({ ...x, label: x.label.split(':')[0] }))));
    this.shown = new Map(this.all.map((r) => [`${r.space || 'UNKNOWN'}.${r.name}`, r]));
  }

  // by the name as the code writes it, with the namespace
  find(space: string, name: string): NativeRow | undefined {
    return this.shown.get(`${space}.${name}`);
  }
}

// the types of the arguments in the list of OpenRage belong to its own names, so for C# that list goes first
export const openRageFirst = <T extends { file: string }>(lists: T[]): T[] => [...lists].sort((a, b) => Number(b.file.includes('merged')) - Number(a.file.includes('merged')));

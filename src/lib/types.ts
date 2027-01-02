export type ModelGroup = 'vehicles' | 'peds' | 'weapons' | 'attachments' | 'objects';

export interface KeyInfo {
  platform: string;
  ivs: number;
}

export interface ArchiveInfo {
  h: number;
  label: string;
  id: string;
  entries: number;
  crypt: number;
  encrypted: boolean;
  platform: string;
  columns: number;
  tocSize: number;
  tocEnd: number;
  signed: boolean;
  size: number;
  base: number;
}

export type EntryRow = [
  index: number,
  name: string | null,
  hash: string,
  joaat: number | null,
  type: number | null,
  ext: string | null,
  offset: number,
  stored: number,
  size: number,
  virt: number,
  chunks: number,
  chunkFormat: number,
  codec: string,
  encrypted: boolean,
  nested: boolean,
];

export interface TextureInfo {
  name: string;
  width: number;
  height: number;
  depth: number;
  kind: number;
  levels: number;
  dxgi: number;
  format: string;
  tileMode: number;
  bytes: number;
}

export interface StoreTexture {
  i: number;
  hash: string;
  name: string | null;
  width: number;
  height: number;
  levels: number;
  dxgi: number;
  format: string;
  arraySize: number;
  tileMode: number;
  cube: boolean;
  volume: boolean;
}

export interface ArchiveRef {
  file: number;
  chain: number[];
}

export function refKey(r: ArchiveRef): string {
  return `${r.file}:${r.chain.join('/')}`;
}

export interface SearchTask {
  id: number;
  ref?: ArchiveRef;
  entry: number;
  isScript?: boolean;
  // a file that is not in an archive
  file?: File;
}

export interface SearchQuery {
  text: string;
  regex: boolean;
  matchCase: boolean;
  maxMatchesPerFile: number;
}

export interface SearchMatch {
  line: number;
  column: number;
  preview: string;
  start: number;
  end: number;
  // a hash, as it is written in the converted file
  find?: string;
  // a place in the code of a script
  code?: CodePlace;
}

export interface ScriptQuery {
  hashes: number[];
  hashes64: string[];
  // addresses of the natives whose name has the text
  natives: number[];
  text: string;
  exact: boolean;
  // address, tab and name of every native, one on each line
  table: string;
}

export interface ScriptFound {
  at: number;
  kind: 'number' | 'native' | 'text';
  what: string;
  does: string;
}

export type ExactPlace = { pos: number } | { fn: number } | { value: string } | { type: string };

export interface CodePlace {
  at: number;
  text: string;
  // all places with the same text, to know which one in a function this is
  all: number[];
}

export interface SearchHit {
  task: number;
  matches: SearchMatch[];
  more: boolean;
  // only the bytes of a hash are the same, which can be a coincidence
  raw?: boolean;
}

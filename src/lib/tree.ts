import type { ArchiveInfo, ArchiveRef, EntryRow, StoreTexture } from './types';

export type NodeKind = 'dir' | 'archive' | 'store' | 'file' | 'texture';

export interface TreeNode {
  id: number;
  name: string;
  kind: NodeKind;
  parent: TreeNode | null;
  children: TreeNode[] | null;
  size: number;
  fileId?: number;
  ref?: ArchiveRef;
  row?: EntryRow;
  info?: ArchiveInfo;
  storeTexture?: StoreTexture;
  disk?: File;
  loading?: boolean;
  error?: string;
  unnamed?: boolean;
}

export interface ExtractItem {
  node: TreeNode;
  path: string;
}

export interface ExtractTarget {
  name: string;
  label: string;
  items: ExtractItem[];
  skip?: (path: string) => boolean;
}

let nextId = 1;

export function node(partial: Omit<TreeNode, 'id' | 'children' | 'size'> & Partial<Pick<TreeNode, 'children' | 'size'>>): TreeNode {
  return { id: nextId++, children: null, size: 0, ...partial };
}

export function isContainer(n: TreeNode): boolean {
  return n.kind === 'dir' || n.kind === 'archive' || n.kind === 'store';
}

export function pathOf(n: TreeNode, stop: TreeNode | null = null): string {
  const parts: string[] = [];
  for (let c: TreeNode | null = n; c && c !== stop; c = c.parent) parts.push(c.name);
  return parts.reverse().join('/');
}

export function ancestors(n: TreeNode): TreeNode[] {
  const list: TreeNode[] = [];
  for (let c: TreeNode | null = n; c; c = c.parent) list.push(c);
  return list.reverse();
}

export function entryName(row: EntryRow): string {
  const [, name, hash, , , ext] = row;
  const base = name ?? hash;
  return ext ? `${base}.${ext}` : base;
}

function sortChildren(n: TreeNode) {
  if (!n.children) return;
  n.children.sort((a, b) => {
    const ca = isContainer(a) ? 0 : 1;
    const cb = isContainer(b) ? 0 : 1;
    if (ca !== cb) return ca - cb;
    if (!!a.unnamed !== !!b.unnamed) return a.unnamed ? 1 : -1;
    return a.name.localeCompare(b.name, undefined, { numeric: true });
  });
  for (const c of n.children) if (c.kind === 'dir') sortChildren(c);
}

function dirIn(parent: TreeNode, dirs: Map<TreeNode, Map<string, TreeNode>>, name: string): TreeNode {
  let map = dirs.get(parent);
  if (!map) {
    map = new Map();
    dirs.set(parent, map);
  }
  let d = map.get(name);
  if (!d) {
    d = node({ name, kind: 'dir', parent, children: [] });
    parent.children!.push(d);
    map.set(name, d);
  }
  return d;
}

export function fillArchive(archive: TreeNode, rows: EntryRow[], info: ArchiveInfo) {
  const ref = archive.ref!;
  archive.info = info;
  archive.children = [];
  const dirs = new Map<TreeNode, Map<string, TreeNode>>();
  for (const row of rows) {
    const full = entryName(row);
    const named = row[1] !== null;
    let parent = archive;
    let leaf = full;
    if (named) {
      const parts = full.split('/').filter(Boolean);
      leaf = parts.pop() ?? full;
      for (const p of parts) parent = dirIn(parent, dirs, p);
    }
    const nested = row[14];
    parent.children!.push(
      node({
        name: leaf,
        kind: nested ? 'archive' : 'file',
        parent,
        size: row[8],
        row,
        unnamed: !named,
        ref: nested ? { file: ref.file, chain: [...ref.chain, row[0]] } : ref,
      }),
    );
  }
  sortChildren(archive);
  for (const c of archive.children) computeSizes(c);
}

export function computeSizes(n: TreeNode): number {
  if (n.kind === 'dir' && n.children) n.size = n.children.reduce((s, c) => s + computeSizes(c), 0);
  return n.size;
}

export function fillStore(store: TreeNode, textures: StoreTexture[]) {
  store.children = textures.map((t) =>
    node({
      name: `${t.name ?? t.hash}.dds`,
      kind: 'texture',
      parent: store,
      size: 0,
      fileId: store.fileId,
      storeTexture: t,
    }),
  );
  sortChildren(store);
}

export function walk(n: TreeNode, f: (n: TreeNode) => boolean | void) {
  if (f(n) === false) return;
  if (n.children) for (const c of n.children) walk(c, f);
}

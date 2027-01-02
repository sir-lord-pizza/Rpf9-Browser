import { walk, type TreeNode } from './tree';

// the type of a script in an archive
export const SCRIPT = 89;

export function isScript(n: TreeNode): boolean {
  return n.disk ? n.name.toLowerCase().endsWith('.zscript') : n.row?.[4] === SCRIPT && !n.row[14];
}

// another script of the same archive
export function scriptNode(from: TreeNode, entry: number): TreeNode | null {
  if (from.disk) return null;
  let archive = from.parent;
  while (archive && archive.kind === 'dir') archive = archive.parent;
  let found: TreeNode | null = null;
  if (archive) walk(archive, (n) => (found || (n !== archive && n.kind === 'archive') ? false : void (n.row?.[0] === entry && n.kind === 'file' && (found = n))));
  return found;
}

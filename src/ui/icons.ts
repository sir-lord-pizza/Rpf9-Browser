import { extOf, viewKindByName } from '../lib/kinds';
import type { TreeNode } from '../lib/tree';

export function iconFor(n: TreeNode): string {
  if (n.kind === 'dir') return 'folder';
  if (n.kind === 'archive') return 'archive';
  if (n.kind === 'store') return 'store';
  if (n.kind === 'texture') return 'texture';
  const k = viewKindByName(n.name);
  if (k === 'texture') return 'texture';
  if (k === 'image') return 'image';
  if (k === 'text' || extOf(n.name) === 'zmt') return 'code';
  return 'file';
}

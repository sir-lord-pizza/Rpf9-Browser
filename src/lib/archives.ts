import { app } from './app.svelte';
import { pathOf, type TreeNode } from './tree';

// an open archive by its path in the game folder, also when only the archive itself is open
export function openArchive(path: string): TreeNode | null {
  const name = path.slice(path.lastIndexOf('/') + 1);
  const found: { node: TreeNode; at: string }[] = [];
  const look = (list: TreeNode[]) => {
    for (const n of list) {
      if (n.kind === 'archive' && n.name.toLowerCase() === name) found.push({ node: n, at: `/${pathOf(n).toLowerCase()}` });
      else if (n.kind === 'dir' && n.children) look(n.children);
    }
  };
  look(app.roots);
  // a folder can also hold a copy, such as a backup: the right one has the right path and is the least deep
  const depth = (at: string) => at.split('/').length + (at.endsWith(`/${path}`) ? 0 : 1000);
  return found.sort((a, b) => depth(a.at) - depth(b.at))[0]?.node ?? null;
}

export async function childrenOf(n: TreeNode): Promise<TreeNode[]> {
  await app.load(n);
  if (!n.children) throw new Error(`${n.name} could not be opened: ${n.error}`);
  return n.children;
}

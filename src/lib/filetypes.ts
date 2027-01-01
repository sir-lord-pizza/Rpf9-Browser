import types from '../../shared/filetypes.json';
import { extOf } from './kinds';
import type { TreeNode } from './tree';

export interface FileType {
  title: string;
  text: string;
}

const TYPES: Record<string, FileType> = types;

export function describeContent(kind: string, lang: string): FileType | null {
  if (kind === 'sounds') return TYPES.awc;
  if (lang === 'asm') return TYPES.zscript;
  if (lang === 'json') return { title: 'Game data', text: 'Binary game data that this page turned into JSON, a readable text format of names and values. Names that are not known show as their hash, like 0x0DBCF62E.' };
  if (lang === 'xml') return { title: 'Game data', text: 'Binary game data that this page turned into XML. Names that are not known show as their hash.' };
  return null;
}

export function describe(n: TreeNode): FileType | null {
  if (n.kind === 'dir') {
    return {
      title: 'Folder',
      text: n.row || n.parent?.ref ? 'Archives have no real folders. This folder comes from the paths in the names of the files inside it.' : 'A folder on your disk.',
    };
  }
  if (n.kind === 'texture') return TYPES.dds;
  if (n.kind === 'store') return TYPES.ttpf;
  if (n.kind === 'archive') return TYPES.rpf;
  if (/height_?map\w*\.dat$/i.test(n.name)) return TYPES.heightmap;
  const ext = n.row?.[5] ?? extOf(n.name);
  return TYPES[ext] ?? null;
}

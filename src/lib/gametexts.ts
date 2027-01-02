import { app } from './app.svelte';
import { childrenOf, openArchive } from './archives';
import type { HashKey } from './hash';
import type { TreeNode } from './tree';
import { refKey } from './types';

const PLACES = [
  ['data.rpf', 'american_final.rpf'],
  ['pack/story000/story000.rpf', 'american_story000.rpf'],
  ['pack/shared_minigame000/shared_minigame000.rpf', 'american_minigame000.rpf'],
];

const loaded = new Map<string, Promise<unknown>>();

// a new worker does not have them
export const forgetTexts = () => loaded.clear();

async function find(archive: string, name: string): Promise<TreeNode | null> {
  let at: TreeNode | null = openArchive(archive);
  for (const part of ['data', 'lang', name]) at = (at && (await childrenOf(at)).find((n) => n.name.toLowerCase() === part)) ?? null;
  return at;
}

// the English texts that belong to these hashes, from the game files that are open
export async function gameTexts(hashes: HashKey[]): Promise<Record<string, string>> {
  const list = hashes.filter((h) => typeof h === 'number');
  if (!list.length) return {};
  for (const [archive, name] of PLACES) {
    try {
      const ref = (await find(archive, name))?.ref;
      if (!ref) continue;
      const key = refKey(ref);
      if (!loaded.has(key)) loaded.set(key, app.call('loadTexts', { ref }));
      await loaded.get(key);
    } catch {
      // code without these texts is still good code
    }
  }
  return app.call<Record<string, string>>('textsOf', { list });
}

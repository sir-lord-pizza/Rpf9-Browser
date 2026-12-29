import { downloadZip } from 'client-zip';
import { app } from './app.svelte';
import { count, download } from './format';
import { FatalError } from './rpc';
import { archivesFor, modelList, type ListedFile, type ModelGroup, type ModelSource } from './modellists';
import { isContainer, pathOf, type TreeNode } from './tree';

function openArchive(path: string): TreeNode | null {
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

async function childrenOf(n: TreeNode): Promise<TreeNode[]> {
  while (n.loading) await new Promise((r) => setTimeout(r, 50));
  await app.load(n);
  if (!n.children) throw new Error(`${n.name} could not be opened: ${n.error ?? 'it is still being opened, try again in a moment'}`);
  return n.children;
}

class ModelExport {
  running = $state(false);
  what = $state('');
  done = $state(0);
  total = $state(0);
  error = $state('');
  private cancelled = false;
  private skipped = new Set<string>();

  missing(groups: ModelGroup[], withFiles: boolean): string[] {
    const paths = groups.flatMap((g) => archivesFor(g, withFiles));
    return [...new Set(paths)].filter((p) => !openArchive(p));
  }

  async run(groups: ModelGroup[], withFiles: boolean) {
    this.cancelled = false;
    this.running = true;
    this.error = '';
    this.skipped.clear();
    const source: ModelSource<TreeNode> = {
      files: (path) => this.files(path),
      matches: async (f, pattern) => (await this.orSkip(f.path, () => app.metaMatches(f.item, pattern))) ?? [],
      texts: async (f) => (await this.orSkip(f.path, () => this.texts(f.item))) ?? {},
      progress: (what, done, total) => {
        this.stopIfCancelled();
        this.what = what;
        this.done = done;
        this.total = total;
      },
    };
    try {
      const lists: { name: string; input: string }[] = [];
      const failed: string[] = [];
      let models = 0;
      for (const g of groups) {
        try {
          const list = await modelList(g, withFiles, source);
          const found = Object.keys(list).length;
          if (!found) throw new Error('nothing was found. The page needs the name lists for this, so check that they are on (the names button at the top).');
          models += found;
          lists.push({ name: `${g}.json`, input: JSON.stringify(list, null, 2) });
        } catch (e) {
          if (this.cancelled) return;
          failed.push(`The list of ${g} could not be made: ${(e as Error).message}`);
          if (e instanceof FatalError) break;
        }
      }
      if (lists.length === 1) download(lists[0].name, lists[0].input, 'application/json');
      else if (lists.length) download('model_lists.zip', await downloadZip(lists).blob(), 'application/zip');
      const skipped = this.skipped.size;
      if (skipped) console.warn('Skipped, could not be read:', [...this.skipped]);
      const incomplete = skipped ? ` ${count(skipped)} ${skipped === 1 ? 'file' : 'files'} could not be read, so something may be missing.` : '';
      if (lists.length) app.toast(skipped ? 'info' : 'success', `Saved ${count(models)} models in ${lists.length === 1 ? 'one list' : `${lists.length} lists`}.${incomplete}`);
      if (failed.length) this.fail(failed.join(' '));
      else if (app.dialog === 'models') app.dialog = null;
    } catch (e) {
      this.fail((e as Error).message);
    } finally {
      this.running = false;
    }
  }

  private fail(why: string) {
    this.error = why;
    if (app.dialog !== 'models') app.toast('error', why);
  }

  private async orSkip<T>(path: string, read: () => Promise<T>): Promise<T | null> {
    try {
      return await read();
    } catch (e) {
      if (this.cancelled || e instanceof FatalError) throw e;
      this.skipped.add(path);
      return null;
    }
  }

  cancel() {
    this.cancelled = true;
  }

  private stopIfCancelled() {
    if (this.cancelled) throw new Error('Stopped');
  }

  private async files(path: string): Promise<ListedFile<TreeNode>[]> {
    const cut = path.indexOf('.rpf') + 4;
    let at = openArchive(path.slice(0, cut));
    if (!at) throw new Error(`${path.slice(0, cut)} is not open.`);
    for (const part of path.slice(cut).split('/').filter(Boolean)) {
      const next: TreeNode | undefined = (await childrenOf(at)).find((n) => n.name.toLowerCase() === part);
      if (!next) throw new Error(`"${part}" is not in ${at.name}. The page finds folders by their name, so check that the name lists are on.`);
      at = next;
    }
    const out: ListedFile<TreeNode>[] = [];
    const visit = async (children: TreeNode[], where: string) => {
      for (const c of children) {
        this.stopIfCancelled();
        const p = `${where}/${c.name}`;
        if (isContainer(c)) await visit((await this.orSkip(p, () => childrenOf(c))) ?? [], p);
        else out.push({ path: p, hash: c.row![2], item: c });
      }
    };
    await visit(await childrenOf(at), path);
    return out;
  }

  private async texts(n: TreeNode): Promise<Record<string, string>> {
    const part = (await app.view(n)).find((p) => p.kind === 'text');
    if (!part) throw new Error(`${n.name} could not be read as a list of texts.`);
    return JSON.parse(new TextDecoder().decode(part.data));
  }
}

export const modelExport = new ModelExport();

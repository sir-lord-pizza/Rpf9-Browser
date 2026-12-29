import { downloadZip } from 'client-zip';
import { app } from './app.svelte';
import { count, download } from './format';
import { archivesFor, modelList, type ListedFile, type ModelGroup, type ModelSource } from './modellists';
import { isContainer, type TreeNode } from './tree';

function openArchive(path: string): TreeNode | null {
  const name = path.slice(path.lastIndexOf('/') + 1);
  const look = (list: TreeNode[]): TreeNode | null => {
    for (const n of list) {
      if (n.kind === 'archive' && n.name.toLowerCase() === name) return n;
      const inside = n.kind === 'dir' && n.children ? look(n.children) : null;
      if (inside) return inside;
    }
    return null;
  };
  return look(app.roots);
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

  missing(groups: ModelGroup[], withFiles: boolean): string[] {
    const paths = groups.flatMap((g) => archivesFor(g, withFiles));
    return [...new Set(paths)].filter((p) => !openArchive(p));
  }

  async run(groups: ModelGroup[], withFiles: boolean) {
    this.cancelled = false;
    this.running = true;
    this.error = '';
    const source: ModelSource<TreeNode> = {
      files: (path) => this.files(path),
      matches: (f, pattern) => app.metaMatches(f.item, pattern),
      texts: (f) => this.texts(f.item),
      progress: (what, done, total) => {
        this.stopIfCancelled();
        this.what = what;
        this.done = done;
        this.total = total;
      },
    };
    try {
      const lists: { name: string; input: string }[] = [];
      let models = 0;
      for (const g of groups) {
        const list = await modelList(g, withFiles, source);
        const found = Object.keys(list).length;
        if (!found) throw new Error(`No ${g} were found. The page needs the name lists for this, so check that they are on (the names button at the top).`);
        models += found;
        lists.push({ name: `${g}.json`, input: JSON.stringify(list, null, 2) });
      }
      this.stopIfCancelled();
      if (lists.length === 1) download(lists[0].name, lists[0].input, 'application/json');
      else download('model_lists.zip', await downloadZip(lists).blob(), 'application/zip');
      app.toast('success', `Saved ${count(models)} models in ${lists.length === 1 ? 'one list' : `${lists.length} lists`}.`);
      app.dialog = null;
    } catch (e) {
      if (!this.cancelled) this.error = (e as Error).message;
    } finally {
      this.running = false;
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
    const visit = async (n: TreeNode, where: string) => {
      this.stopIfCancelled();
      for (const c of await childrenOf(n)) {
        const p = `${where}/${c.name}`;
        if (isContainer(c)) await visit(c, p);
        else out.push({ path: p, hash: c.row![2], item: c });
      }
    };
    await visit(at, path);
    return out;
  }

  private async texts(n: TreeNode): Promise<Record<string, string>> {
    const part = (await app.view(n)).find((p) => p.kind === 'text');
    if (!part) throw new Error(`${n.name} could not be read as a list of texts.`);
    return JSON.parse(new TextDecoder().decode(part.data));
  }
}

export const modelExport = new ModelExport();

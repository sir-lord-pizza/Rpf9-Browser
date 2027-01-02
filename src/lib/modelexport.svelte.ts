import { downloadZip } from 'client-zip';
import { app } from './app.svelte';
import { childrenOf, openArchive } from './archives';
import { count, download } from './format';
import { FatalError } from './rpc';
import { isContainer, type TreeNode } from './tree';
import type { ModelGroup } from './types';
import { viewer } from './viewer';

interface ListedFile {
  path: string;
  node: TreeNode;
}

const archiveOf = (path: string) => path.slice(0, path.indexOf('.rpf') + 4);

class ModelExport {
  running = $state(false);
  what = $state('');
  done = $state(0);
  total = $state(0);
  error = $state('');
  private cancelled = false;
  private skipped = new Set<string>();
  private leftOut = new Set<string>();

  missing(groups: ModelGroup[], withFiles: boolean): string[] {
    const paths = groups.flatMap((g) => viewer().modelFolders(g, withFiles).map(archiveOf));
    return [...new Set(paths)].filter((p) => !openArchive(p));
  }

  async run(groups: ModelGroup[], withFiles: boolean) {
    this.cancelled = false;
    this.running = true;
    this.error = '';
    this.skipped.clear();
    this.leftOut.clear();
    try {
      const lists: { name: string; input: string }[] = [];
      const failed: string[] = [];
      let models = 0;
      for (const g of groups) {
        try {
          const list = await this.list(g, withFiles);
          models += list.models;
          for (const x of list.leftOut) this.leftOut.add(x);
          lists.push({ name: `${g}.json`, input: list.json });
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
      const unnamed = this.leftOut.size;
      const left = unnamed ? ` ${count(unnamed)} ${unnamed === 1 ? 'vehicle is' : 'vehicles are'} left out, because the page needs the name of a vehicle to calculate its hash. Check that the name lists are on.` : '';
      if (lists.length) app.toast(skipped || unnamed ? 'info' : 'success', `Saved ${count(models)} models in ${lists.length === 1 ? 'one list' : `${lists.length} lists`}.${incomplete}${left}`);
      if (failed.length) this.fail(failed.join(' '));
      else if (app.dialog === 'models') app.dialog = null;
    } catch (e) {
      this.fail((e as Error).message);
    } finally {
      this.running = false;
    }
  }

  // the Rust code says which files it needs, and makes the list of them
  private async list(group: ModelGroup, withFiles: boolean) {
    const files: ListedFile[] = [];
    const folders = viewer().modelFolders(group, withFiles);
    for (const [i, path] of folders.entries()) {
      this.progress('Looking for files', i, folders.length);
      files.push(...(await this.files(path)));
    }
    await app.call('modelsStart', { group, withFiles, files: files.map((f) => [f.path, f.node.row![2]]) });
    for (;;) {
      const batch = await app.call<{ what: string; files: number[] } | null>('modelsNext');
      if (!batch) return app.call<{ models: number; json: string; leftOut: string[] }>('modelsFinish');
      for (const [i, file] of batch.files.entries()) {
        this.progress(batch.what, i, batch.files.length);
        const { path, node } = files[file];
        await this.orSkip(path, () => app.call('modelsRead', { ref: node.ref, entry: node.row![0], file }));
      }
    }
  }

  private progress(what: string, done: number, total: number) {
    this.stopIfCancelled();
    this.what = what;
    this.done = done;
    this.total = total;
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

  private async files(path: string): Promise<ListedFile[]> {
    const cut = path.indexOf('.rpf') + 4;
    let at = openArchive(path.slice(0, cut));
    if (!at) throw new Error(`${path.slice(0, cut)} is not open.`);
    for (const part of path.slice(cut).split('/').filter(Boolean)) {
      const next: TreeNode | undefined = (await childrenOf(at)).find((n) => n.name.toLowerCase() === part);
      if (!next) throw new Error(`"${part}" is not in ${at.name}. The page finds folders by their name, so check that the name lists are on.`);
      at = next;
    }
    const out: ListedFile[] = [];
    const visit = async (children: TreeNode[], where: string) => {
      for (const c of children) {
        this.stopIfCancelled();
        const p = `${where}/${c.name}`;
        if (isContainer(c)) await visit((await this.orSkip(p, () => childrenOf(c))) ?? [], p);
        else out.push({ path: p, node: c });
      }
    };
    await visit(await childrenOf(at), path);
    return out;
  }
}

export const modelExport = new ModelExport();

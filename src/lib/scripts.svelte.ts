import { app } from './app.svelte';
import type { NativesResult, ScriptInfo } from './engine';
import { gameTexts } from './gametexts';
import { fetchSource, sources, type ScriptNames } from './namesources';
import { Client, FatalError } from './rpc';
import { entryName, walk, type TreeNode } from './tree';
import { refKey, type EntryRow } from './types';
import { startWorker, wasmModule } from './workers';

const SCRIPT = 89;

export function isScript(n: TreeNode): boolean {
  return n.disk ? n.name.toLowerCase().endsWith('.zscript') : n.row?.[4] === SCRIPT && !n.row[14];
}

interface ScriptList {
  label: string;
  kind: ScriptNames;
  bytes: Uint8Array | null;
  problem: string;
}

interface Session {
  key: string;
  node: TreeNode;
  client: Client;
  places: Map<number, number>;
  // the name of each script in the code of the others, with its entry
  shown: Map<string, number>;
  errors: Map<number, string>;
  notice: string;
  ready: Promise<void>;
  done: boolean;
  last: Promise<unknown>;
}

function entryOf(n: TreeNode): number {
  return n.disk ? -1 : n.row![0];
}

// ViceHook has one list with a namespace in each native, OpenRage has a list for each namespace
function* nativesIn(text: string): Generator<[number, string]> {
  type Native = { rva?: string; name?: string; namespace?: string };
  const all = JSON.parse(text) as Record<string, unknown>;
  const own = all.natives as Record<string, Native> | undefined;
  const list: [string, Native][] = own
    ? Object.entries(own).map(([name, n]) => [n.namespace ? `${n.namespace}::${name}` : name, n])
    : Object.entries(all).flatMap(([space, m]) => (m && typeof m === 'object' ? Object.values(m as Record<string, Native>).map((n): [string, Native] => [`${space}::${n?.name}`, n]) : []));
  for (const [name, n] of list) if (n?.rva) yield [parseInt(n.rva, 16), name];
}

export class Scripts {
  status = $state('');
  version = $state(0);
  private session: Session | null = null;
  private turn = 0;

  // null when another script was asked for in the meantime
  async code(n: TreeNode): Promise<{ data: Uint8Array; notice: string } | null> {
    const my = ++this.turn;
    const s = this.open(n);
    try {
      await s.ready;
      await s.last.catch(() => undefined);
      if (my !== this.turn) return null;
      const work = this.write(s, n);
      s.last = work;
      const data = await work;
      return my === this.turn ? { data, notice: s.notice } : null;
    } catch (e) {
      if (e instanceof FatalError) this.drop(s, e);
      if (my !== this.turn) return null;
      throw e;
    } finally {
      if (my === this.turn) this.status = '';
    }
  }

  // every script counts here, where code() only cares about the newest
  async export(n: TreeNode): Promise<{ data: Uint8Array; notice: string }> {
    const s = this.open(n);
    try {
      await s.ready;
      return { data: await this.write(s, n), notice: s.notice };
    } catch (e) {
      if (e instanceof FatalError) this.drop(s, e);
      throw e;
    }
  }

  // the script with this name in the code of another one
  named(from: TreeNode, name: string): TreeNode | null {
    const entry = this.session?.shown.get(name);
    if (entry === undefined || from.disk) return null;
    let archive = from.parent;
    while (archive && archive.kind === 'dir') archive = archive.parent;
    let found: TreeNode | null = null;
    if (archive) walk(archive, (n) => (found || (n !== archive && n.kind === 'archive') ? false : void (n.row?.[0] === entry && n.kind === 'file' && (found = n))));
    return found;
  }

  knows(name: string): boolean {
    return !!this.session?.shown.has(name);
  }

  stop() {
    this.turn++;
    if (this.session) this.drop(this.session, new Error('The script reader was stopped.'));
    this.version++;
  }

  closed(root: TreeNode) {
    if (this.session && app.isInside(this.session.node, root)) this.stop();
  }

  private drop(s: Session, why: Error) {
    s.client.close(why);
    if (this.session === s) this.session = null;
  }

  private open(n: TreeNode): Session {
    const key = n.disk ? `disk:${n.id}` : refKey(n.ref!);
    const known = this.session;
    if (known?.key === key && (!known.done || known.places.has(entryOf(n)))) return known;
    if (this.session) this.drop(this.session, new Error('Another script was opened.'));
    const client = new Client(startWorker('script'));
    const s: Session = { key, node: n, client, places: new Map(), shown: new Map(), errors: new Map(), notice: '', ready: Promise.resolve(), done: false, last: Promise.resolve() };
    client.worker.addEventListener('error', (e) => this.drop(s, new Error(e.message || 'The script reader stopped.')));
    s.ready = this.prepare(s, n).catch((e) => {
      this.drop(s, e as Error);
      throw e;
    });
    s.ready.catch(() => undefined);
    this.session = s;
    return s;
  }

  private say(s: Session, text: string) {
    if (this.session === s) this.status = text;
  }

  private async prepare(s: Session, n: TreeNode) {
    this.status = 'Reading the script';
    const lists = this.lists();
    const file = n.disk ? null : { id: n.ref!.file, ...app.files.get(n.ref!.file)! };
    await s.client.call('init', { wasm: await wasmModule(), key: await app.exportKeyBytes(), file });
    if (n.disk) {
      await s.client.call('addBytes', { bytes: new Uint8Array(await n.disk.arrayBuffer()), name: n.name });
      s.places.set(entryOf(n), 0);
    } else {
      const all = await app.call<{ rows: EntryRow[] }>('list', { ref: n.ref });
      const rows = all.rows.filter((r) => (r[4] === SCRIPT && !r[14]) || r[0] === entryOf(n));
      for (const [i, row] of rows.entries()) {
        this.say(s, `Reading scripts, ${i + 1} of ${rows.length}`);
        s.places.set(row[0], i);
        await s.client.call('add', { ref: n.ref, entry: row[0], name: entryName(row) }).catch((e) => {
          if (e instanceof FatalError || this.session !== s) throw e;
          s.errors.set(row[0], (e as Error).message);
        });
      }
    }
    this.say(s, s.places.size > 1 ? 'Connecting the scripts, this takes a moment' : 'Reading the script');
    const info = await s.client.call<ScriptInfo>('finish');
    const shown = await s.client.call<(string | null)[]>('shown');
    for (const [entry, i] of s.places) if (shown[i]) s.shown.set(shown[i], entry);
    this.say(s, 'Loading the names for scripts');
    s.notice = await this.nameAll(s, await lists, info.called > 0);
    s.done = true;
  }

  // the names of all natives by address. The first list goes first, except where it only has a made up number
  async natives(): Promise<Map<number, string>> {
    const out = new Map<number, string>();
    for (const x of await this.lists()) {
      if (!x.bytes || x.kind !== 'natives') continue;
      for (const [at, name] of nativesIn(new TextDecoder().decode(x.bytes))) if (!out.has(at) || out.get(at)!.includes('::_0x')) out.set(at, name);
    }
    return out;
  }

  private lists(): Promise<ScriptList[]> {
    return Promise.all(
      sources
        .all()
        .filter((x) => x.kind && sources.enabled(x.id))
        .flatMap((x) => x.urls.map((url) => ({ label: x.label, kind: x.kind!, url })))
        .map(async ({ label, kind, url }) => {
          try {
            return { label, kind, bytes: await fetchSource(url), problem: '' };
          } catch (e) {
            return { label, kind, bytes: null, problem: `could not be downloaded (${(e as Error).message})` };
          }
        }),
    );
  }

  // what went wrong with the names, for above the code
  private async nameAll(s: Session, lists: ScriptList[], natives: boolean): Promise<string> {
    const problems = new Set<string>();
    let used = false;
    for (const x of lists) {
      let problem = x.problem;
      if (x.bytes && x.kind === 'natives') {
        const result = await s.client.call<NativesResult>('natives', { bytes: x.bytes });
        if (result === 'used') used = true;
        problem = { used: '', invalid: 'could not be read', other: 'is made for another version of the game' }[result];
      } else if (x.bytes && !(await s.client.call<number>('names', { bytes: x.bytes }))) problem = 'could not be read';
      if (problem && (natives || x.kind !== 'natives')) problems.add(`the list "${x.label}" ${problem}`);
    }
    if (natives && !lists.some((x) => x.kind === 'natives')) return 'Natives show as addresses, because the lists of native names are switched off in the Names window.';
    if (!problems.size) return '';
    return `${natives && !used ? 'Natives show as addresses' : 'Some names are missing'}, because ${[...problems].join(' and ')}.`;
  }

  private async write(s: Session, n: TreeNode): Promise<Uint8Array> {
    const error = s.errors.get(entryOf(n));
    if (error) throw new Error(error);
    const i = s.places.get(entryOf(n));
    if (i === undefined) throw new Error('This script is not in the list of its archive.');
    if (app.names.status === 'idle' || app.names.status === 'loading') this.say(s, 'Loading the name lists');
    await app.ensureNames();
    this.say(s, 'Writing the code');
    const list = await s.client.call<number[]>('constants', { i });
    const names = await app.call<Record<string, string>>('hashNames', { list });
    const texts = await gameTexts(list);
    return s.client.call<Uint8Array>('text', { i, names, texts });
  }
}

export const scripts = new Scripts();

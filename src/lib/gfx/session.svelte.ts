import { downloadZip } from 'client-zip';
import { app } from '../app.svelte';
import { download } from '../format';
import type { TreeNode } from '../tree';
import { viewer } from '../viewer';
import { Painter, type Pictures } from './draw';
import type { Character, Info, ScriptFile } from './types';

export type Pick = { kind: 'info' } | { kind: 'stage' } | { kind: 'script'; script: ScriptFile } | { kind: 'item'; item: Character } | { kind: 'search' };

export const ITEM_NAMES: Record<Character['kind'], string> = { sprite: 'Clip', shape: 'Shape', morph: 'Morph', picture: 'Picture', text: 'Text field', font: 'Font' };

export const titleOf = (c: Character) => (c.kind === 'picture' ? c.file.replace(/\.\w+$/, '') : c.name) || `${ITEM_NAMES[c.kind]} ${c.id}`;

// everything that is known about one open menu. It stays, so that closing the window loses nothing
export class Session {
  ready = $state(false);
  error = $state('');
  step = $state('');
  picked = $state.raw<Pick>({ kind: 'info' });
  // the folder that the arrow keys are on, if they are on one
  folder = $state('');
  open = $state.raw(new Set<string>(['scripts']));
  filter = $state('');
  query = $state('');
  asInstructions = $state(false);
  // goes up when a picture arrives, so that drawings are drawn again
  drawn = $state(0);
  scripts: ScriptFile[] = [];
  movie!: Info;
  characters = new Map<number, Character>();
  painter!: Painter;
  problems: string[] = [];
  usedBy = new Map<number, number[]>();
  private pictures: Pictures = new Map();
  private asked = new Map<number, Promise<void>>();
  private textures: Promise<{ node: TreeNode; names: string[] } | null> | null = null;
  private data!: Uint8Array;

  constructor(readonly node: TreeNode) {}

  async load() {
    try {
      this.step = 'Reading the file';
      this.data = await app.read(this.node);
      this.movie = viewer().openMenu(this.data);
      for (const c of this.movie.characters) this.characters.set(c.id, c);
      this.problems = [...this.movie.problems];
      this.painter = new Painter(this.movie.handle, this.characters, this.pictures);
      for (const c of this.movie.characters) for (const u of c.uses) this.usedBy.set(u, [...(this.usedBy.get(u) ?? []), c.id]);
      this.scripts = this.movie.scripts.sort((a, b) => a.full.localeCompare(b.full));
      const main = this.scripts.find((s) => s.full === this.movie.mainClass);
      if (main) {
        this.picked = { kind: 'script', script: main };
        this.open = new Set(['scripts', `package:${main.folder}`]);
      }
      this.ready = true;
    } catch (e) {
      this.error = (e as Error).message;
    }
  }

  pick(p: Pick) {
    this.folder = '';
    this.picked = p;
  }

  pickId(id: number) {
    const item = this.characters.get(id);
    if (item) this.pick({ kind: 'item', item });
  }

  itemOf(s: ScriptFile): Character | undefined {
    return this.characters.get(this.movie.classes[s.full]);
  }

  scriptOf(c: Character): ScriptFile | undefined {
    return c.name ? this.scripts.find((s) => s.full === c.name) : undefined;
  }

  hasPicture(id: number) {
    void this.drawn;
    return this.pictures.has(id);
  }

  picture(id: number) {
    void this.drawn;
    return this.pictures.get(id);
  }

  // pictures are not in the menu itself: they are textures in the file with the same name next to it
  private findTextures() {
    this.textures ??= (async () => {
      const name = this.node.name.replace(/\.\w+$/, '.ztd').toLowerCase();
      const siblings = this.node.parent?.children ?? app.roots;
      const node = siblings.find((x) => x.name.toLowerCase() === name);
      return node?.row ? { node, names: (await app.textures(node)).map((t) => t.name.toLowerCase()) } : null;
    })();
    return this.textures;
  }

  async loadPictures(ids: Iterable<number>) {
    await Promise.all(
      [...ids].map((id) => {
        let job = this.asked.get(id);
        if (!job) {
          job = this.loadPicture(id).catch((e) => {
            this.problems.push(`Picture ${id}: ${(e as Error).message}`);
          });
          this.asked.set(id, job);
        }
        return job;
      }),
    );
  }

  private async loadPicture(id: number) {
    const c = this.characters.get(id);
    if (c?.kind !== 'picture') return;
    const found = await this.findTextures();
    if (!found) throw new Error(`the texture file ${this.node.name.replace(/\.\w+$/, '.ztd')} is not next to the menu`);
    const names = [c.file, c.name].map((x) => x.replace(/\.\w+$/, '').toLowerCase()).filter(Boolean);
    const index = found.names.findIndex((x) => names.includes(x.replace(/\.dds$/, '')));
    if (index < 0) throw new Error(`the texture "${names[0]}" is not in ${found.node.name}`);
    const r = await app.textureRgba(found.node, index, 0, 0);
    const canvas = document.createElement('canvas');
    canvas.width = r.width;
    canvas.height = r.height;
    const ctx = canvas.getContext('2d')!;
    if (r.png) ctx.drawImage(await createImageBitmap(new Blob([r.data], { type: 'image/png' })), 0, 0);
    else ctx.putImageData(new ImageData(new Uint8ClampedArray(r.data), r.width, r.height), 0, 0);
    this.pictures.set(id, canvas);
    this.drawn++;
  }

  // draws one frame at its own size, for a file
  async png(id: number | null, frame: number): Promise<Blob> {
    await this.loadPictures(this.painter.thing(id).needs);
    const own = id === null ? null : this.pictures.get(id);
    const canvas = document.createElement('canvas');
    if (own) {
      canvas.width = own.width;
      canvas.height = own.height;
      canvas.getContext('2d')!.drawImage(own, 0, 0);
    } else {
      const b = this.painter.allBounds(id);
      if (!b) throw new Error('there is nothing to draw');
      const scale = Math.min(2, 4096 / Math.max(b.w, b.h, 1));
      canvas.width = Math.max(1, Math.ceil(b.w * scale) + 4);
      canvas.height = Math.max(1, Math.ceil(b.h * scale) + 4);
      const ctx = canvas.getContext('2d')!;
      ctx.setTransform(scale, 0, 0, scale, 2 - b.x * scale, 2 - b.y * scale);
      this.painter.draw(ctx, id, frame, null);
    }
    return new Promise((resolve, reject) => canvas.toBlob((b) => (b ? resolve(b) : reject(new Error('the picture could not be made'))), 'image/png'));
  }

  saveSwf() {
    const d = this.data.slice();
    d.set(new TextEncoder().encode(d[0] === 0x43 ? 'CWS' : 'FWS'));
    download(`${this.stem}.swf`, d as BlobPart, 'application/x-shockwave-flash');
  }

  get stem() {
    return this.node.name.replace(/\.\w+$/, '');
  }

  saveScripts() {
    return this.zip('scripts', () => this.scriptFiles());
  }

  private scriptFiles() {
    return this.scripts.map((s) => ({ name: `scripts/${s.full.replaceAll('.', '/')}.as`, input: s.text }));
  }

  saveAll() {
    const self = this;
    return this.zip('everything', async function* () {
      yield* self.scriptFiles();
      for (const c of self.movie.characters) {
        const name = `${c.id}_${titleOf(c)}`.replace(/[<>:"/\\|?*]/g, '_');
        try {
          if (c.kind === 'picture') yield { name: `pictures/${name}.png`, input: await self.png(c.id, 0) };
          else if (c.kind === 'shape') {
            await self.loadPictures(self.painter.thing(c.id).needs);
            yield { name: `shapes/${name}.svg`, input: self.painter.svg(c.id) };
          } else if (c.kind === 'sprite' && self.painter.allBounds(c.id)) yield { name: `clips/${name}.png`, input: await self.png(c.id, self.painter.thing(c.id).first) };
        } catch (e) {
          yield { name: `${c.kind}_${name}_failed.txt`, input: (e as Error).message };
        }
      }
    });
  }

  private async zip(what: string, files: () => Parameters<typeof downloadZip>[0]) {
    try {
      download(`${this.stem}_${what}.zip`, await downloadZip(files()).blob(), 'application/zip');
    } catch (e) {
      app.toast('error', `The zip file could not be made: ${(e as Error).message}`);
    }
  }
}

// so many menus stay as they were, for when they open again
const MOST_MENUS = 8;
const sessions = new Map<TreeNode, Session>();

function forget(node: TreeNode) {
  const s = sessions.get(node);
  sessions.delete(node);
  if (s?.ready) viewer().closeMenu(s.movie.handle);
}

export function closeMenus(root: TreeNode) {
  for (const node of [...sessions.keys()]) if (app.isInside(node, root)) forget(node);
}

export function sessionOf(node: TreeNode): Session {
  let s = sessions.get(node);
  if (!s || s.error) {
    s = new Session(node);
    sessions.delete(node);
    sessions.set(node, s);
    for (const old of [...sessions.keys()].slice(0, -MOST_MENUS)) forget(old);
    void s.load();
  }
  return s;
}

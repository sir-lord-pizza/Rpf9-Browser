import { heads } from './cslinks';
import type { TreeNode } from './tree';

const MOST = 100;

interface Cursor {
  pos: number;
  // where it is in C# code, which can be written again in another way: the function, and the lines after its start
  fn?: { at: number; lines: number };
}

export interface Cursors {
  list: Cursor[];
  at: number;
  // the length of the text, to see that it is another one
  size: number;
}

const files = new Map<string, Cursors>();

export function cursorsOf(node: TreeNode, part: string, size: number): Cursors {
  const key = `${node.id}:${part}`;
  let c = files.get(key);
  if (!c) files.set(key, (c = { list: [{ pos: 0 }], at: 0, size }));
  return c;
}

// a new place, or with `same` the place where it is now, after a small move
export function place(c: Cursors, pos: number, same: boolean) {
  if (same) {
    c.list[c.at] = { pos };
    return;
  }
  c.list.splice(c.at + 1, Infinity, { pos });
  if (c.list.length > MOST) c.list.shift();
  c.at = c.list.length - 1;
}

const linesIn = (text: string, from: number, to: number) => text.slice(from, to).split('\n').length - 1;

// before the text goes away, for when another version of it comes back
export function keepFunctions(c: Cursors, text: string) {
  if (c.list.length === 1) return;
  const all = [...heads(text)].sort((a, b) => a.index - b.index);
  for (const x of c.list) {
    const after = all.findIndex((h) => h.index > x.pos);
    const head = all[(after < 0 ? all.length : after) - 1];
    x.fn = head && { at: head.at, lines: linesIn(text, head.index, x.pos) };
  }
}

export function moveTo(c: Cursors, text: string) {
  if (c.size === text.length || c.list.length === 1) return void (c.size = text.length);
  c.size = text.length;
  const places = new Map([...heads(text)].map((h) => [h.at, h.index]));
  for (const x of c.list) {
    let pos = x.fn && places.get(x.fn.at);
    if (pos === undefined) pos = Math.min(x.pos, text.length);
    else for (let i = 0; i < x.fn!.lines; i++) pos = text.indexOf('\n', pos) + 1 || text.length;
    x.pos = pos;
  }
}

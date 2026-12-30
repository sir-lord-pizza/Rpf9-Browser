import { StateEffect, StateField, type Extension, type Text } from '@codemirror/state';
import { Decoration, EditorView, ViewPlugin, type DecorationSet } from '@codemirror/view';

export type Link =
  | { kind: 'function'; from: number; to: number; script: string; at: number }
  // a local, an argument or a static, which can be one of another script
  | { kind: 'value'; from: number; to: number; script: string; name: string }
  | { kind: 'type'; from: number; to: number; name: string };

export type Look = (line: string, column: number) => Link | null;

const VALUE = /^(?:arg|local_|static_|t|s)[0-9a-f]+$/;
const FUNCTION = /^f_([0-9a-f]+)(?:_\w+)?$/;
const PART = /[\w@-]/;

// fields of a value look like functions, as in arg0.f_20, so what is in front of a name decides what it is
export function linkAt(line: string, column: number, isScript: (name: string) => boolean): Link | null {
  let from = column;
  let to = column;
  while (from > 0 && PART.test(line[from - 1])) from--;
  while (to < line.length && PART.test(line[to])) to++;
  const comment = line.indexOf('/*');
  if (from === to || (comment >= 0 && from > comment && line.indexOf('*/', comment) > from)) return null;
  const word = line.slice(from, to);
  // names with a minus only exist in the names of scripts
  let start = from;
  while (start > 0 && (PART.test(line[start - 1]) || line[start - 1] === '.')) start--;
  const before = line.slice(start, from).replace(/\.$/, '');
  if (line.slice(Math.max(0, start - 2), start) === '->' || /[)\]]/.test(line[start - 1] ?? '')) return null;
  const f = FUNCTION.exec(word);
  if (!before) {
    if (f) return { kind: 'function', from, to, script: '', at: parseInt(f[1], 16) };
    if (VALUE.test(word)) return { kind: 'value', from, to, script: '', name: word };
  }
  if (f && isScript(before)) return { kind: 'function', from: start, to, script: before, at: parseInt(f[1], 16) };
  if (word.startsWith('static_') && isScript(before)) return { kind: 'value', from: start, to, script: before, name: word };
  // the name of a script in front of its function
  const rest = /^\.(f_[0-9a-f]+(?:_\w+)?)/.exec(line.slice(to));
  const script = line.slice(start, to);
  if (rest && isScript(script)) return { kind: 'function', from: start, to: to + rest[0].length, script, at: parseInt(FUNCTION.exec(rest[1])![1], 16) };
  return null;
}

// where a function starts in the text, or -1
export function functionPlace(text: string, at: number): number {
  const hex = at.toString(16);
  const end = text.search(new RegExp(`  // \\+0x${hex}$`, 'm'));
  const place = end >= 0 ? end : text.search(new RegExp(`^// f_${hex}: `, 'm'));
  return place < 0 ? -1 : text.lastIndexOf('\n', place - 1) + 1;
}

function functionAround(text: string, pos: number): [number, number] {
  const head = /^(?:\S.*  \/\/ \+0x[0-9a-f]+|\/\/ f_[0-9a-f]+: .*)$/gm;
  let from = 0;
  for (let m = head.exec(text); m; m = head.exec(text)) {
    if (m.index > pos) return [from, m.index];
    from = m.index;
  }
  return [from, text.length];
}

const MOST = 200;

// the places that give a value to a name. The game does not say where a value is made, so this is the closest there is
export function valuePlaces(text: string, name: string, pos: number): number[] {
  const everywhere = name.startsWith('static_');
  const [from, to] = everywhere ? [0, text.length] : functionAround(text, pos);
  const find = (after: string, most: number) => {
    const re = new RegExp(`(?<![\\w.>])${name}(?![\\w])${after}`, 'g');
    const out: number[] = [];
    re.lastIndex = from;
    for (let m = re.exec(text); m && m.index < to && out.length < most; m = re.exec(text)) out.push(m.index);
    return out;
  };
  if (name.startsWith('arg')) return find('', 1);
  if (everywhere) {
    const sets = find('(?: [^\\w\\s=!<>]{0,3}= |\\+\\+|--)', MOST);
    return sets.length ? sets : find('', 1);
  }
  for (const after of ['(?: = )', '(?:(?:\\.|->)[\\w.>-]+ = )']) {
    const [first] = find(after, 1);
    if (first !== undefined) return [first];
  }
  return find('', 1);
}

const underline = Decoration.mark({ class: 'cm-link' });
const setLink = StateEffect.define<{ from: number; to: number } | null>();
const shown = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(old, tr) {
    for (const e of tr.effects) if (e.is(setLink)) return e.value ? Decoration.set(underline.range(e.value.from, e.value.to)) : Decoration.none;
    return old;
  },
  provide: (f) => EditorView.decorations.from(f),
});

function linkIn(doc: Text, pos: number, linkAt: Look): Link | null {
  const line = doc.lineAt(pos);
  const link = linkAt(line.text, pos - line.from);
  return link && { ...link, from: line.from + link.from, to: line.from + link.to };
}

export function codeLinks(linkAt: Look, open: (link: Link, pos: number, event: MouseEvent) => void): Extension {
  const plugin = ViewPlugin.define(
    (view) => {
      let mouse: { x: number; y: number } | null = null;
      let now: Link | null = null;
      const look = (on: boolean) => {
        const pos = on && mouse ? view.posAtCoords(mouse) : null;
        const link = pos === null ? null : linkIn(view.state.doc, pos, linkAt);
        if (link?.from === now?.from && link?.to === now?.to) return;
        now = link;
        view.dispatch({ effects: setLink.of(link && { from: link.from, to: link.to }) });
      };
      const move = (e: MouseEvent) => {
        mouse = { x: e.clientX, y: e.clientY };
        look(e.ctrlKey || e.metaKey);
      };
      const leave = () => {
        mouse = null;
        look(false);
      };
      // the keys also count when something else has the focus
      const key = (e: KeyboardEvent) => (e.key === 'Control' || e.key === 'Meta') && look(e.type === 'keydown');
      const blur = () => look(false);
      view.scrollDOM.addEventListener('mousemove', move);
      view.scrollDOM.addEventListener('mouseleave', leave);
      window.addEventListener('keydown', key);
      window.addEventListener('keyup', key);
      window.addEventListener('blur', blur);
      return {
        destroy() {
          view.scrollDOM.removeEventListener('mousemove', move);
          view.scrollDOM.removeEventListener('mouseleave', leave);
          window.removeEventListener('keydown', key);
          window.removeEventListener('keyup', key);
          window.removeEventListener('blur', blur);
        },
      };
    },
    {
      eventHandlers: {
        mousedown(e, view) {
          if (e.button !== 0 || !(e.ctrlKey || e.metaKey)) return false;
          const pos = view.posAtCoords({ x: e.clientX, y: e.clientY });
          const link = pos === null ? null : linkIn(view.state.doc, pos, linkAt);
          if (!link) return false;
          e.preventDefault();
          open(link, pos!, e);
          return true;
        },
      },
    },
  );
  return [shown, plugin];
}

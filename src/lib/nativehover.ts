import type { Extension } from '@codemirror/state';
import { Decoration, hoverTooltip, MatchDecorator, ViewPlugin, type DecorationSet, type EditorView, type ViewUpdate } from '@codemirror/view';
import { otherNames, type NativeNames, type OtherName } from './natives';

export const NATIVE_CALL = /\b([A-Z][A-Z0-9_]*)(?:\.|::)(\w+)(?=\()/g;
const mark = Decoration.mark({ class: 'cm-native' });

function box(shown: string, list: OtherName[]): HTMLElement {
  const make = (tag: string, className: string, ...children: (Node | string)[]) => {
    const el = Object.assign(document.createElement(tag), { className });
    el.append(...children);
    return el;
  };
  const none = /(?:\.|::)_0x/.test(shown);
  return make(
    'div',
    'cm-native-box',
    make('div', 'muted', none ? 'This native has no known name. It may be:' : 'Other names for this native'),
    ...list.map((x) => make('div', 'row', make('code', '', x.name), make('span', 'muted', `${x.source}, ${x.sure}`))),
  );
}

// a line under natives that have another name in another list, and those names when the mouse is on it
export function nativeHover(names: NativeNames): Extension {
  const others = (space: string, name: string) => {
    const row = names.find(space, name);
    return row ? otherNames(row) : [];
  };
  const matcher = new MatchDecorator({ regexp: NATIVE_CALL, decoration: (m) => (others(m[1], m[2]).length ? mark : null) });
  const plugin = ViewPlugin.fromClass(
    class {
      marks: DecorationSet;
      constructor(view: EditorView) {
        this.marks = matcher.createDeco(view);
      }
      update(u: ViewUpdate) {
        this.marks = matcher.updateDeco(u, this.marks);
      }
    },
    { decorations: (v) => v.marks },
  );
  const tip = hoverTooltip((view, pos) => {
    const line = view.state.doc.lineAt(pos);
    for (const m of line.text.matchAll(NATIVE_CALL)) {
      const from = line.from + m.index;
      const end = from + m[0].length;
      if (pos < from || pos > end) continue;
      const list = others(m[1], m[2]);
      return list.length ? { pos: from, end, above: true, create: () => ({ dom: box(m[0], list) }) } : null;
    }
    return null;
  });
  return [plugin, tip];
}

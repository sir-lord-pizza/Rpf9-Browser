import { StateEffect, StateField, type Extension, type Text } from '@codemirror/state';
import { Decoration, EditorView, ViewPlugin, type DecorationSet } from '@codemirror/view';

export type Link =
  | { kind: 'function'; from: number; to: number; script: string; at: number }
  // a local, an argument or a static, which can be one of another script
  | { kind: 'value'; from: number; to: number; script: string; name: string }
  | { kind: 'type'; from: number; to: number; name: string };

export type Look = (line: string, column: number) => Link | null;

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

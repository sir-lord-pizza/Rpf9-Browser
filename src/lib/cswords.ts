import type { Extension } from '@codemirror/state';
import { hoverTooltip } from '@codemirror/view';
import { viewer } from './viewer';

export function wordHover(): Extension {
  return hoverTooltip(
    (view, pos) => {
      const line = view.state.doc.lineAt(pos);
      if (line.text.slice(0, pos - line.from).includes('//')) return null;
      for (const m of line.text.matchAll(/\w+/g)) {
        const from = line.from + m.index;
        const end = from + m[0].length;
        if (pos < from || pos > end) continue;
        const text = viewer().explain(m[0]);
        if (!text) return null;
        return { pos: from, end, above: true, create: () => ({ dom: Object.assign(document.createElement('div'), { className: 'cm-native-box cm-word-box', textContent: text }) }) };
      }
      return null;
    },
    { hoverTime: 600 },
  );
}

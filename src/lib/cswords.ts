import type { Extension } from '@codemirror/state';
import { hoverTooltip } from '@codemirror/view';
import shared from '../../shared/words.json';

// what words mean that the game does not have, and that the decompiler had to make
const WORDS = shared.words.map(([pattern, text]): [RegExp, string] => [new RegExp(pattern), text]);

export function explain(word: string): string | null {
  for (const [pattern, text] of WORDS) {
    const m = pattern.exec(word);
    if (m) return text.replace('$1', m[1] ?? '');
  }
  return null;
}

export function wordHover(): Extension {
  return hoverTooltip(
    (view, pos) => {
      const line = view.state.doc.lineAt(pos);
      if (line.text.slice(0, pos - line.from).includes('//')) return null;
      for (const m of line.text.matchAll(/\w+/g)) {
        const from = line.from + m.index;
        const end = from + m[0].length;
        if (pos < from || pos > end) continue;
        const text = explain(m[0]);
        if (!text) return null;
        return { pos: from, end, above: true, create: () => ({ dom: Object.assign(document.createElement('div'), { className: 'cm-native-box cm-word-box', textContent: text }) }) };
      }
      return null;
    },
    { hoverTime: 600 },
  );
}

// our own changes to the text, for the notes of the decompiler
export const OWN_NOTES = shared.notes;

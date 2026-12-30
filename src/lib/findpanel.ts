import { closeSearchPanel, findNext, findPrevious, getSearchQuery, SearchQuery, setSearchQuery } from '@codemirror/search';
import { EditorSelection } from '@codemirror/state';
import { EditorView, runScopeHandlers, type Panel, type ViewUpdate } from '@codemirror/view';
import { count } from './format';
import type { HashKey } from './hash';
import { hashOther, hashPattern, hashText, keysOf } from './hashtext';

const MOST = 10_000;

function make<K extends keyof HTMLElementTagNameMap>(tag: K, props: Partial<HTMLElementTagNameMap[K]>, ...children: (Node | string)[]): HTMLElementTagNameMap[K] {
  const el = Object.assign(document.createElement(tag), props);
  el.append(...children);
  return el;
}

// the search bar in a file: it says how many it found, and finds hashes in every form
export function findPanel(namesOf: (hashes: HashKey[]) => Promise<string[]>) {
  return (view: EditorView): Panel => {
    let found: number[] = [];
    let more = false;
    let timer = 0;
    let turn = 0;
    // the last query that this bar made. Another one comes from the editor, for example with the selected text
    let own: SearchQuery | null = null;

    const input = make('input', { className: 'input', placeholder: 'Find in this file', spellcheck: false });
    input.setAttribute('main-field', 'true');
    const status = make('span', { className: 'find-status' });
    const hint = make('span', { className: 'muted' });
    const button = (label: string, title: string, run: () => void) => make('button', { type: 'button', className: 'btn small', title, onclick: run }, label);
    const box = (label: string, title: string) => {
      const b = make('input', { type: 'checkbox', onchange: () => apply(true) });
      return { b, el: make('label', { className: 'check', title }, b, label) };
    };
    const [upper, regex, word] = [box('Aa', 'Match upper and lower case exactly'), box('.*', 'Regular expression'), box('Whole word', 'Only whole words')];

    const place = () => {
      if (!input.value) {
        status.textContent = '';
        return;
      }
      status.classList.toggle('none', !found.length);
      if (!getSearchQuery(view.state).valid) status.textContent = 'This is not a valid regular expression';
      else if (!found.length) status.textContent = 'Nothing found';
      else {
        const at = found.indexOf(view.state.selection.main.from);
        const total = `${count(found.length)}${more ? ' or more' : ''}`;
        status.textContent = at >= 0 ? `${count(at + 1)} of ${total}` : `${total} found`;
      }
    };

    const recount = () => {
      const q = getSearchQuery(view.state);
      found = [];
      more = false;
      if (q.valid && q.search) {
        const cursor = q.getCursor(view.state.doc);
        for (let r = cursor.next(); !r.done; r = cursor.next()) {
          if (found.length === MOST) {
            more = true;
            break;
          }
          found.push(r.value.from);
        }
      }
    };

    // go is false when nothing was typed, so that the text does not move by itself
    const run = (query: SearchQuery, go: boolean) => {
      own = query;
      view.dispatch({ effects: setSearchQuery.of(query) });
      recount();
      if (go && found.length) {
        const from = view.state.selection.main.from;
        const first = found.find((x) => x >= from) ?? found[0];
        const match = query.getCursor(view.state.doc, first).next();
        if (!match.done) view.dispatch({ selection: EditorSelection.range(match.value.from, match.value.to), effects: EditorView.scrollIntoView(match.value.from, { y: 'center' }) });
      }
      place();
    };

    function apply(go: boolean) {
      const my = ++turn;
      const text = input.value;
      const hash = regex.b.checked ? null : hashText(text);
      hint.textContent = hash ? `also finds ${hashOther(hash, text)}` : '';
      if (!hash) return run(new SearchQuery({ search: text, caseSensitive: upper.b.checked, regexp: regex.b.checked, wholeWord: word.b.checked, literal: true }), go);
      const forHash = (names: string[]) => new SearchQuery({ search: hashPattern(hash, names), regexp: true });
      run(forHash([]), go);
      void namesOf(keysOf(hash)).then((names) => {
        if (my === turn && names.length) run(forHash(names), go && !found.length);
      });
    }

    input.oninput = () => {
      clearTimeout(timer);
      timer = window.setTimeout(() => apply(true), 150);
    };
    const step = (back: boolean) => {
      clearTimeout(timer);
      if (own && input.value && !found.length) apply(true);
      else (back ? findPrevious : findNext)(view);
      place();
    };
    const dom = make(
      'div',
      { className: 'find' },
      input,
      button('Previous', 'Previous (Shift+Enter)', () => step(true)),
      button('Next', 'Next (Enter)', () => step(false)),
      status,
      hint,
      make('span', { className: 'find-gap' }),
      upper.el,
      regex.el,
      word.el,
      button('Close', 'Close (Escape)', () => (closeSearchPanel(view), view.focus())),
    );
    dom.onkeydown = (e) => {
      if (runScopeHandlers(view, e, 'search-panel')) e.preventDefault();
      else if (e.key === 'Enter' && e.target === input) {
        e.preventDefault();
        step(e.shiftKey);
      }
    };

    const take = (q: SearchQuery) => {
      if (!q.search || q === own || (own && q.eq(own))) return;
      input.value = q.search;
      regex.b.checked = q.regexp;
      upper.b.checked = q.caseSensitive;
      // the editor cannot take another change while it handles this one
      queueMicrotask(() => apply(false));
    };

    return {
      dom,
      top: true,
      mount: () => {
        take(getSearchQuery(view.state));
        input.select();
      },
      update: (u: ViewUpdate) => {
        for (const t of u.transactions) for (const e of t.effects) if (e.is(setSearchQuery)) take(e.value);
        if (u.selectionSet) place();
      },
      destroy: () => clearTimeout(timer),
    };
  };
}

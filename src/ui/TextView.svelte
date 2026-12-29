<script lang="ts">
  import { defaultKeymap } from '@codemirror/commands';
  import { css } from '@codemirror/lang-css';
  import { html } from '@codemirror/lang-html';
  import { javascript } from '@codemirror/lang-javascript';
  import { json } from '@codemirror/lang-json';
  import { xml } from '@codemirror/lang-xml';
  import { bracketMatching, foldGutter, HighlightStyle, StreamLanguage, syntaxHighlighting, type LanguageSupport } from '@codemirror/language';
  import { csharp } from '@codemirror/legacy-modes/mode/clike';
  import { typescript } from '@codemirror/legacy-modes/mode/javascript';
  import { lua } from '@codemirror/legacy-modes/mode/lua';
  import { properties } from '@codemirror/legacy-modes/mode/properties';
  import { shell } from '@codemirror/legacy-modes/mode/shell';
  import { standardSQL } from '@codemirror/legacy-modes/mode/sql';
  import { yaml } from '@codemirror/legacy-modes/mode/yaml';
  import { highlightSelectionMatches, search, searchKeymap } from '@codemirror/search';
  import { EditorSelection, EditorState, type Extension } from '@codemirror/state';
  import { drawSelection, EditorView, highlightActiveLine, highlightActiveLineGutter, keymap, lineNumbers } from '@codemirror/view';
  import { tags as t } from '@lezer/highlight';
  import { onDestroy } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { findPanel } from '../lib/findpanel';
  import { languageOf } from '../lib/kinds';
  import type { TreeNode } from '../lib/tree';

  let { data, node, lang: forced = '' }: { data: Uint8Array; node: TreeNode; lang?: string } = $props();

  let host: HTMLDivElement;
  let view: EditorView | null = null;
  let wrap = $state(localStorage.getItem('wrapLines') === '1');
  let lang = $state('plain');

  const style = HighlightStyle.define([
    { tag: [t.tagName, t.keyword], color: '#ff79b4' },
    { tag: [t.attributeName, t.propertyName], color: '#4ee6cf' },
    { tag: [t.string, t.attributeValue, t.special(t.string)], color: '#ffd27d' },
    { tag: [t.number, t.bool, t.null, t.atom], color: '#b79cff' },
    { tag: [t.comment, t.meta], color: '#6f6782', fontStyle: 'italic' },
    { tag: [t.angleBracket, t.bracket, t.punctuation, t.separator], color: '#8e86a0' },
    { tag: [t.variableName, t.definition(t.variableName)], color: '#ece8f4' },
    { tag: [t.function(t.variableName), t.className, t.typeName], color: '#7fc8ff' },
    { tag: t.heading, color: '#ff79b4', fontWeight: '600' },
  ]);

  const theme = EditorView.theme(
    {
      '&': { height: '100%', backgroundColor: 'var(--bg-1)', color: 'var(--fg)', fontSize: '12.5px' },
      '.cm-scroller': { fontFamily: 'var(--mono)', lineHeight: '1.55' },
      '.cm-gutters': { backgroundColor: 'var(--bg-1)', color: 'var(--fg-3)', border: 'none', borderRight: '1px solid var(--line)' },
      '.cm-activeLine': { backgroundColor: 'rgba(255,255,255,0.03)' },
      '.cm-activeLineGutter': { backgroundColor: 'rgba(255,255,255,0.03)', color: 'var(--fg-1)' },
      '.cm-selectionBackground, &.cm-focused .cm-selectionBackground': { backgroundColor: 'rgba(255,95,162,0.28) !important' },
      '.cm-searchMatch': { backgroundColor: 'rgba(255,192,105,0.25)', outline: '1px solid rgba(255,192,105,0.5)' },
      '.cm-searchMatch-selected': { backgroundColor: 'rgba(255,95,162,0.45)' },
      '.cm-panels': { backgroundColor: 'var(--bg-2)', color: 'var(--fg)', borderColor: 'var(--line)' },
      '.find': { display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: '8px', padding: '6px 12px', fontSize: '12px', fontFamily: 'var(--font)', borderBottom: '1px solid var(--line)' },
      '.find .input': { height: '26px', width: '230px' },
      '.find-status': { fontWeight: '600', fontVariantNumeric: 'tabular-nums' },
      '.find-status.none': { color: 'var(--red)' },
      '.find-gap': { flex: '1' },
      '.cm-foldGutter span': { color: 'var(--fg-3)' },
      '.cm-cursor': { borderLeftColor: 'var(--accent)' },
    },
    { dark: true },
  );

  function language(name: string): Extension {
    const map: Record<string, () => LanguageSupport | StreamLanguage<unknown>> = {
      xml: () => xml(),
      json: () => json(),
      html: () => html(),
      javascript: () => javascript(),
      css: () => css(),
      c: () => StreamLanguage.define(csharp),
      actionscript: () => StreamLanguage.define(typescript),
      lua: () => StreamLanguage.define(lua),
      ini: () => StreamLanguage.define(properties),
      yaml: () => StreamLanguage.define(yaml),
      sql: () => StreamLanguage.define(standardSQL),
      shell: () => StreamLanguage.define(shell),
    };
    return map[name]?.() ?? [];
  }

  function build(text: string) {
    view?.destroy();
    lang = forced || languageOf(node.name, data);
    view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: text,
        extensions: [
          EditorState.readOnly.of(true),
          EditorView.editable.of(false),
          lineNumbers(),
          foldGutter(),
          highlightActiveLine(),
          highlightActiveLineGutter(),
          drawSelection(),
          bracketMatching(),
          highlightSelectionMatches(),
          search({ top: true, createPanel: findPanel((list) => app.namesOf(list)) }),
          keymap.of([...searchKeymap, ...defaultKeymap]),
          syntaxHighlighting(style),
          theme,
          language(lang),
          wrap ? EditorView.lineWrapping : [],
        ],
      }),
    });
    view.contentDOM.tabIndex = 0;
  }

  function decode(): string {
    let b = data;
    if (b[0] === 0xef && b[1] === 0xbb && b[2] === 0xbf) b = b.subarray(3);
    if ((b[0] === 0xff && b[1] === 0xfe) || (b.length > 3 && b[1] === 0 && b[3] === 0)) return new TextDecoder('utf-16le').decode(b);
    return new TextDecoder('utf-8').decode(b);
  }

  onDestroy(() => view?.destroy());

  let built = $state.raw<Uint8Array | null>(null);
  // for a moment after another file is picked, this still shows the text of the one before
  let owner = $state.raw<TreeNode | null>(null);
  $effect(() => {
    if (!host) return;
    if (built !== data) {
      built = data;
      owner = node;
      build(decode());
    }
  });

  $effect(() => {
    const j = app.jumpTo;
    if (!j || j.node !== node || owner !== node || !view || built !== data || j.line < 1) return;
    const { doc } = view.state;
    let line = doc.line(Math.min(j.line, doc.lines));
    let from = Math.min(line.from + j.column - 1, line.to);
    let { length } = j;
    if (j.find) {
      let text = doc.toString().toLowerCase();
      let skip = j.find.nth;
      let start = 0;
      if (j.code) {
        // the instructions have their place at the start of the line, the code has the place of each function
        const own = new RegExp(`^ +${j.code.at.toString(16)}  `, 'm').exec(text);
        const heads = own ? [] : [...text.matchAll(/^.*(?:\/\/ \+0x|^\/\/ f_)([0-9a-f]+)\b.*$/gm)];
        const k = heads.reduce((k, h, i) => (parseInt(h[1], 16) <= j.code!.at ? i : k), -1);
        const first = parseInt(heads[k]?.[1] ?? '0', 16);
        start = own?.index ?? heads[k]?.index ?? 0;
        text = text.slice(start, own ? text.indexOf('\n', start) : heads[k + 1]?.index);
        skip = own ? 0 : j.code.all.filter((a) => a >= first && a < j.code!.at).length;
        line = doc.lineAt(start);
        from = line.from;
        length = 0;
      }
      const word = j.find.texts.map((x) => x.toLowerCase()).find((x) => text.includes(x));
      if (word) {
        let at = text.indexOf(word);
        for (let i = 0, next = at; i < skip && next >= 0; i++) if ((next = text.indexOf(word, next + 1)) >= 0) at = next;
        from = start + at;
        line = doc.lineAt(from);
        ({ length } = word);
      }
    }
    view.dispatch({
      selection: EditorSelection.range(from, Math.min(from + length, line.to)),
      effects: EditorView.scrollIntoView(from, { y: 'center' }),
    });
    app.jumpTo = null;
  });

  function toggleWrap() {
    wrap = !wrap;
    localStorage.setItem('wrapLines', wrap ? '1' : '0');
    build(view?.state.doc.toString() ?? decode());
  }
</script>

<div class="text">
  <div class="bar">
    <span class="badge accent">{lang === 'plain' ? 'Text' : lang.toUpperCase()}</span>
    <span class="muted">Press <kbd>Ctrl</kbd>+<kbd>F</kbd> in the text to search it</span>
    <span class="grow"></span>
    <label class="check"><input type="checkbox" checked={wrap} onchange={toggleWrap} />Wrap lines</label>
  </div>
  <div class="cm" bind:this={host}></div>
</div>

<style>
  .text {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--line);
    font-size: 12px;
  }
  .grow {
    flex: 1;
  }
  .cm {
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
  .cm :global(.cm-editor) {
    height: 100%;
  }
  .cm :global(.cm-editor.cm-focused) {
    outline: none;
  }
</style>

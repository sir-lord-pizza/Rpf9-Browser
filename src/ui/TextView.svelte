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
  import { Compartment, EditorSelection, EditorState, type Extension } from '@codemirror/state';
  import { drawSelection, EditorView, highlightActiveLine, highlightActiveLineGutter, keymap, lineNumbers } from '@codemirror/view';
  import { tags as t } from '@lezer/highlight';
  import { onDestroy } from 'svelte';
  import { app } from '../lib/app.svelte';
  import { codeBack } from '../lib/codeback.svelte';
  import * as cLinks from '../lib/codelinks';
  import { codeLinks, type Link } from '../lib/codelinks';
  import { csharp as csharpCode } from '../lib/csharp.svelte';
  import * as csLinks from '../lib/cslinks';
  import { findPanel } from '../lib/findpanel';
  import { wordHover } from '../lib/cswords';
  import type { HashKey } from '../lib/hash';
  import { hashPattern, hashText, keysOf } from '../lib/hashtext';
  import { languageOf } from '../lib/kinds';
  import { nativeHover } from '../lib/nativehover';
  import { nativeNames } from '../lib/nativelists';
  import { scripts } from '../lib/scripts.svelte';
  import type { TreeNode } from '../lib/tree';
  import type { CodeTab } from '../lib/types';

  let { data, node, lang: forced = '', code }: { data: Uint8Array; node: TreeNode; lang?: string; code?: CodeTab } = $props();

  let links = $derived(!!code);
  let isCs = $derived(code === 'cs');

  let host: HTMLDivElement;
  let view: EditorView | null = null;
  let wrap = $state(localStorage.getItem('wrapLines') === '1');
  let lang = $state('plain');
  let linksOn = $state(localStorage.getItem('codeLinks') !== '0');
  let choices = $state.raw<{ x: number; y: number; name: string; from: number; list: { pos: number; line: number; text: string }[] } | null>(null);
  const wrapping = new Compartment();
  const linking = new Compartment();
  const hovering = new Compartment();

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
      '.cm-link, .cm-link *': { textDecoration: 'underline', color: 'var(--accent-2) !important', cursor: 'pointer' },
      '.cm-native': { textDecoration: 'underline wavy #6cb6ff', textDecorationThickness: '1px', textUnderlineOffset: '3px' },
      '.cm-tooltip': { backgroundColor: 'var(--bg-2)', color: 'var(--fg)', border: '1px solid var(--line-2)', borderRadius: '8px', boxShadow: '0 12px 40px rgba(0, 0, 0, 0.5)' },
      '.cm-native-box': { padding: '8px 12px', fontSize: '12px', fontFamily: 'var(--font)', lineHeight: '1.6' },
      '.cm-word-box': { maxWidth: '360px' },
      '.cm-native-box .row': { display: 'flex', gap: '12px', justifyContent: 'space-between' },
      '.cm-native-box code': { fontFamily: 'var(--mono)' },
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
      'c#': () => StreamLanguage.define(csharp),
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
          search({ top: true, createPanel: findPanel(namesOf) }),
          keymap.of([...searchKeymap, ...defaultKeymap]),
          syntaxHighlighting(style),
          theme,
          language(lang),
          wrapping.of(wrap ? EditorView.lineWrapping : []),
          linking.of(linkExtension()),
          hovering.of([]), isCs ? wordHover() : [],
        ],
      }),
    });
    view.contentDOM.tabIndex = 0;
    if (code) void showNatives(view, code);
  }

  async function showNatives(to: EditorView, tab: CodeTab) {
    const names = await nativeNames(tab === 'cs' ? 'cs' : 'c');
    if (view === to) to.dispatch({ effects: hovering.reconfigure(nativeHover(names)) });
  }

  async function namesOf(list: HashKey[]): Promise<string[]> {
    const names = await app.namesOf(list);
    return isCs && view ? [...new Set([...names, ...csLinks.wordsOf(view.state.doc.toString(), list)])] : names;
  }

  // everything that the C# code can write for what the search found
  async function csPattern(texts: string[]): Promise<RegExp> {
    const h = hashText(texts[0]);
    if (h) return new RegExp(hashPattern(h, [...texts.slice(1), ...csLinks.wordsOf(view!.state.doc.toString(), keysOf(h))]), 'gi');
    const [space, name] = texts[0].split('::');
    const row = name ? (await nativeNames('c')).find(space, name) : undefined;
    const words = row ? [row.name, ...row.all.map((x) => x.name.split('::').pop()!)] : texts;
    return new RegExp(words.map((x) => x.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('|'), 'gi');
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
    if (!j || j.node !== node || owner !== node || !view || built !== data || j.line < 1 || (j.tab && j.tab !== code)) return;
    const { doc } = view.state;
    let line = doc.line(Math.min(j.line, doc.lines));
    let from = Math.min(line.from + j.column - 1, line.to);
    let { length } = j;
    if (j.exact) {
      const x = j.exact;
      const { functionPlace, valuePlaces } = isCs ? csLinks : cLinks;
      const text = doc.toString();
      const place = 'pos' in x ? x.pos : 'fn' in x ? functionPlace(text, x.fn) : 'type' in x ? csLinks.typePlace(text, x.type) : (valuePlaces(text, x.value, 0)[0] ?? -1);
      if (place < 0) app.toast('info', `${'value' in x ? 'This value' : 'type' in x ? 'This type' : 'This function'} is not in the code of this script.`);
      from = Math.min(Math.max(place, 0), doc.length);
      line = doc.lineAt(from);
    }
    if (j.find && j.code && isCs) {
      const { find, code: place } = j;
      app.jumpTo = null;
      const at = view;
      void csPattern(find.texts).then((what) => {
        if (view !== at) return;
        const found = csLinks.codePlace(doc.toString(), place, what);
        if (!found) return app.toast('info', 'This place is not in the C# code of this script.');
        at.dispatch({ selection: EditorSelection.range(found.from, found.from + found.length), effects: EditorView.scrollIntoView(found.from, { y: 'center' }) });
      });
      return;
    }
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
    view?.dispatch({ effects: wrapping.reconfigure(wrap ? EditorView.lineWrapping : []) });
  }

  function linkExtension(): Extension {
    if (!links || !linksOn) return [];
    if (isCs) return codeLinks((line, column) => csLinks.linkAt(line, column, (name) => csharpCode.knows(name), (name) => csharpCode.isType(name)), follow);
    return codeLinks((line, column) => cLinks.linkAt(line, column, (name) => scripts.knows(name)), follow);
  }

  function toggleLinks() {
    linksOn = !linksOn;
    localStorage.setItem('codeLinks', linksOn ? '1' : '0');
    choices = null;
    view?.dispatch({ effects: linking.reconfigure(linkExtension()) });
  }

  function follow(link: Link, pos: number, e: MouseEvent) {
    choices = null;
    const text = view!.state.doc.toString();
    if (link.kind === 'type') {
      const place = csLinks.typePlace(text, link.name);
      if (place >= 0) return goTo(pos, place);
      const target = csharpCode.withType(node, link.name);
      if (!target) return app.toast('info', `The code of ${link.name} is not in this script or in the scripts it uses.`);
      codeBack.leave(node, pos, code!);
      return app.openAt(target, { type: link.name }, code);
    }
    if (link.kind === 'function' || link.script) {
      const target = link.script ? (isCs ? csharpCode : scripts).named(node, link.script) : node;
      if (!target) return app.toast('info', `The script "${link.script}" is not in this archive.`);
      if (target === node && link.kind === 'function' && (isCs ? csLinks : cLinks).functionPlace(text, link.at) < 0) return app.toast('info', 'This function is not in the code of this script.');
      codeBack.leave(node, pos, code!);
      return app.openAt(target, link.kind === 'function' ? { fn: link.at } : { value: link.name }, code);
    }
    const { doc } = view!.state;
    const places = (isCs ? csLinks : cLinks).valuePlaces(text, link.name, pos).filter((x) => x !== link.from);
    if (!places.length) return app.toast('info', `This is the only place that shows where ${link.name} comes from.`);
    if (places.length === 1) return goTo(pos, places[0]);
    const list = places.map((at) => {
      const line = doc.lineAt(at);
      return { pos: at, line: line.number, text: line.text.trim().slice(0, 160) };
    });
    choices = { x: Math.min(e.clientX, innerWidth - 520), y: Math.min(e.clientY + 14, innerHeight - 320), name: link.name, from: pos, list };
  }

  function goTo(from: number, to: number) {
    choices = null;
    codeBack.leave(node, from, code!);
    app.openAt(node, { pos: to }, code);
  }

  function keydown(e: KeyboardEvent) {
    if (choices && e.key === 'Escape') {
      choices = null;
      e.preventDefault();
      e.stopPropagation();
    } else if (links && linksOn && e.altKey && e.key === 'ArrowLeft' && codeBack.places.length) {
      e.preventDefault();
      codeBack.go();
    }
  }
</script>

<svelte:window onkeydowncapture={keydown} />

<div class="text">
  <div class="bar">
    <span class="badge accent">{lang === 'plain' ? 'Text' : lang.toUpperCase()}</span>
    {#if links && linksOn && codeBack.places.length}<button class="btn small" onclick={() => codeBack.go()} title="Back to where you followed a link (Alt+Left)">Back</button>{/if}
    <span class="muted">Press <kbd>Ctrl</kbd>+<kbd>F</kbd> in the text to search it</span>
    <span class="grow"></span>
    {#if links}<label class="check" title="Hold Ctrl and click a function or a value to go to where it comes from"><input type="checkbox" checked={linksOn} onchange={toggleLinks} />Links</label>{/if}
    <label class="check"><input type="checkbox" checked={wrap} onchange={toggleWrap} />Wrap lines</label>
  </div>
  <div class="cm" bind:this={host}></div>
</div>

{#if choices}
  <div class="behind" role="presentation" onclick={() => (choices = null)}></div>
  <div class="choices" style="left:{choices.x}px; top:{choices.y}px">
    <div class="muted">Places that give {choices.name} a value</div>
    {#each choices.list as c (c.pos)}
      <button onclick={() => goTo(choices!.from, c.pos)}><span class="ln">{c.line}</span><code>{c.text}</code></button>
    {/each}
  </div>
{/if}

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
  .behind {
    position: fixed;
    inset: 0;
    z-index: 48;
  }
  .choices {
    position: fixed;
    z-index: 49;
    width: 500px;
    max-height: 300px;
    overflow: auto;
    padding: 6px;
    border: 1px solid var(--line-2);
    border-radius: 8px;
    background: var(--bg-2);
    box-shadow: 0 12px 40px rgba(0, 0, 0, 0.5);
    font-size: 12px;
  }
  .choices .muted {
    padding: 4px 8px;
  }
  .choices button {
    display: flex;
    gap: 10px;
    width: 100%;
    padding: 4px 8px;
    border: 0;
    border-radius: 5px;
    background: none;
    text-align: left;
  }
  .choices button:hover {
    background: var(--hover);
  }
  .choices .ln {
    min-width: 48px;
    text-align: right;
    color: var(--fg-3);
  }
  .choices code {
    font-family: var(--mono);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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

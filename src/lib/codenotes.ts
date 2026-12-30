import { explain } from './cswords';
import { NATIVE_CALL } from './nativehover';
import { nativeNames } from './nativelists';
import { otherNames } from './natives';

const EXAMPLES = 3;

// one line for all sizes together
const SIZES: Record<string, string> = {
  Cells: 'Values of 8 bytes next to each other. The number says how many. It is not known what they are.',
  Bytes: 'A field. The number says how many bytes it has. It is not known what kind of value it is.',
};

// what the mouse shows on words and natives in the editor, as a comment for the top of a file
export async function codeNotes(code: string, language: 'c' | 'cs'): Promise<string> {
  const lines: string[] = [];
  if (language === 'cs') {
    const meanings = new Map<string, { words: string[]; more: number }>();
    for (const word of new Set(code.replace(/\/\/.*$/gm, '').match(/\w+/g))) {
      const text = SIZES[/^(Cells|Bytes)\d+$/.exec(word)?.[1] ?? ''] ?? explain(word);
      if (!text) continue;
      const known = meanings.get(text);
      if (!known) meanings.set(text, { words: [word], more: 0 });
      else if (known.words.length < EXAMPLES) known.words.push(word);
      else known.more++;
    }
    if (meanings.size) lines.push('', 'WORDS');
    for (const [text, { words, more }] of meanings) lines.push(`  ${words.join(', ')}${more ? ` and ${more} more` : ''}`, `      ${text}`);
  }
  const names = await nativeNames(language);
  const natives: string[] = [];
  for (const call of new Set(Array.from(code.matchAll(NATIVE_CALL), (m) => m[0]))) {
    const [space, name] = call.split(/\.|::/);
    const row = names.find(space, name);
    const others = row ? otherNames(row) : [];
    if (others.length) natives.push([`  ${call}${name.startsWith('_0x') ? ' has no known name, but may be' : ''}`, ...others.map((x) => `      ${x.name} (${x.source}, ${x.sure})`)].join('\n'));
  }
  if (natives.length) lines.push('', 'OTHER NAMES FOR NATIVES', ...natives.sort());
  if (!lines.length) return '';
  const text = ['NOTES', 'The website shows these when you hold the mouse on a word in the code.', ...lines].join('\n').replace(/\*\//g, '* /');
  return `/*\n${text.replace(/^(?=.)/gm, ' * ').replace(/^$/gm, ' *')}\n */\n\n`;
}

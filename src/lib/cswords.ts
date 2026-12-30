import type { Extension } from '@codemirror/state';
import { hoverTooltip } from '@codemirror/view';

// what words mean that the game does not have, and that the decompiler had to make
const WORDS: [RegExp, string][] = [
  [/^Cell$/, 'One value of 8 bytes. It is not known if it is a number, an object or something else.'],
  [/^Cells(\d+)$/, '$1 values of 8 bytes next to each other. It is not known what they are.'],
  [/^Bytes(\d+)$/, 'A field of $1 bytes. It is not known what kind of value it is.'],
  [/^func_([0-9A-F]{6})$/, 'A function without a known name. The number is its place in the script.'],
  [/^f_([0-9A-F]+)$/, 'A field without a known name. The number is its place in the object, in bytes and hexadecimal.'],
  [/^(?:Global|Static)_[0-9A-F]+$/, 'A value that the whole script can use. Its name is not known, so the number is its place.'],
  [/^local_\w+$/, 'A variable of this function. The game does not keep the names of variables.'],
  [/^p\d+$/, 'An argument of the function around it. The game does not keep the names of arguments.'],
  [/^Method_\d+$/, 'A method that other classes can replace. Its name is not known, so the number is its place in the class.'],
  [/^inlined_\d+$/, 'The decompiler made this small function, because the compiler most likely copied a function into this place.'],
  [/^enum_[0-9A-F]{16}$/, 'A list of fixed values (enum). The name is not known, so you see the hash of it.'],
  [/^struct_[0-9A-F]{16}$/, 'A group of values (struct). The name is not known, so you see the hash of it.'],
  [/^interface_[0-9A-F]{16}$/, 'A list of methods that a class must have (interface). The name is not known, so you see the hash of it.'],
  [/^delegate_[0-9A-F]{16}$/, 'A type for a value that is a function (delegate). The name is not known, so you see the hash of it.'],
  [/^closure_[0-9A-F]{16}$/, 'The compiler made this class. It holds the variables that a small function shares with the function around it.'],
  [/^iterator_[0-9A-F]{16}$/, 'The compiler made this class from a function with "yield return". It gives its results one by one.'],
  [/^async_[0-9A-F]{16}$/, 'The compiler made this type from a function with "await". It remembers where the function has to go on.'],
  [/^(?:class|type)_[0-9A-F]{16}$/, 'A class. The name is not known, so you see the hash of it.'],
  [/^([A-Za-z]\w*)_[0-9A-F]{16}$/, 'A class that is based on $1. Its own name is not known, so you see the hash of it.'],
  [/^Hash$/, 'The short number (32 bits, joaat) that the game makes from this text. The game only keeps the number.'],
  [/^Hash64$/, 'The long number (64 bits, MurmurHash3) that the game makes from this text, for example for a model. The game only keeps the number.'],
  [/^load_bytes$/, 'Reads bytes from memory: the place, how far from there, and how many bytes.'],
  [/^store_bytes$/, 'Writes bytes to memory: the place, how far from there, how many bytes, and the value.'],
  [/^zero_bytes$/, 'Makes a part of the memory empty: the place, and how many bytes.'],
  [/^extract_bytes$/, 'Takes bytes out of a larger value: the value, from which byte, and how many.'],
  [/^bytes_equal_\d+$/, 'Compares two places in memory, byte by byte.'],
  [/^as_f32$/, 'Reads the same bits as a number with a decimal point (float).'],
  [/^as_i32$/, 'Reads the same bits as a whole number (int).'],
  [/^initialize_from_constant$/, 'Fills the list with values that are stored in the script. The number says which ones.'],
  [/^make_delegate$/, 'Makes a value from a function, together with the object that the function belongs to.'],
];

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
export const OWN_NOTES = [
  'This page makes the text of the decompiler shorter to read. It leaves out words that are only there for the compiler, like unsafe, and it writes small helpers as the operation that they do',
  'x.f_10 can also be a part of a value that has no field there. The word in front of it, like (uint), then says how many bytes are read',
  'The word in front of the hash of a type, like enum_ or class_, is made by this page. It is not a part of the real name',
  'Hold the mouse on a word to see what it means',
];

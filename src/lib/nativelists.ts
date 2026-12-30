import { scriptLists } from './namesources';
import { NativeNames, openRageFirst } from './natives';

const known: { c?: Promise<NativeNames>; cs?: Promise<NativeNames> } = {};

export function nativeNames(code: 'c' | 'cs'): Promise<NativeNames> {
  return (known[code] ??= scriptLists('natives').then((lists) => {
    const out = new NativeNames();
    for (const x of code === 'cs' ? openRageFirst(lists) : lists) {
      try {
        if (x.bytes) out.add(new TextDecoder().decode(x.bytes), x.label.split(':')[0]);
      } catch {
        // the notice above the code already says that this list could not be read
      }
    }
    if (lists.some((x) => !x.bytes)) delete known[code];
    return out;
  }));
}

export function forgetNatives() {
  delete known.c;
  delete known.cs;
}

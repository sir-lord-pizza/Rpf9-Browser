import { scriptLists } from './namesources';
import { NativeNames, openRageFirst } from './natives';

let known: Promise<NativeNames> | null = null;

export function nativeNames(): Promise<NativeNames> {
  return (known ??= scriptLists('natives').then((lists) => {
    const out = new NativeNames();
    for (const x of openRageFirst(lists)) {
      try {
        if (x.bytes) out.add(new TextDecoder().decode(x.bytes), x.label.split(':')[0]);
      } catch {
        // the notice above the code already says that this list could not be read
      }
    }
    if (lists.some((x) => !x.bytes)) known = null;
    return out;
  }));
}

export function forgetNatives() {
  known = null;
}

import { scriptLists } from './namesources';
import { NativeNames } from './natives';

let known: Promise<NativeNames> | null = null;

export function nativeNames(): Promise<NativeNames> {
  return (known ??= scriptLists('natives').then((lists) => {
    if (lists.some((x) => !x.bytes)) known = null;
    return new NativeNames(lists.flatMap((x) => (x.bytes ? [{ ...x, bytes: x.bytes }] : [])));
  }));
}

export function forgetNatives() {
  known = null;
}

import type { Engine } from './engine';
import { refKey, type ArchiveInfo, type ArchiveRef } from './types';

export class Archives {
  private handles = new Map<string, ArchiveInfo>();

  constructor(private engine: Engine, private sizes: Map<number, { size: number; name: string }>) {}

  open(ref: ArchiveRef): ArchiveInfo {
    const key = refKey(ref);
    const known = this.handles.get(key);
    if (known) return known;
    let info: ArchiveInfo;
    if (ref.chain.length === 0) {
      const f = this.sizes.get(ref.file);
      if (!f) throw new Error('this file is no longer open');
      info = this.engine.openArchive(ref.file, f.size, f.name);
    } else {
      const parent = this.open({ file: ref.file, chain: ref.chain.slice(0, -1) });
      info = this.engine.openNested(parent.h, ref.chain[ref.chain.length - 1]);
    }
    this.handles.set(key, info);
    return info;
  }

  closeFile(file: number) {
    for (const [key, info] of this.handles) {
      if (key.startsWith(`${file}:`)) {
        this.engine.closeArchive(info.h);
        this.handles.delete(key);
      }
    }
  }
}

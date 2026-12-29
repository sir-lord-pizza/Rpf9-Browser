import fs from 'node:fs';
import type { Readable } from './shims';

export class DiskFile {
  readonly size: number;
  private fd: number;

  constructor(path: string) {
    this.fd = fs.openSync(path, 'r');
    this.size = fs.fstatSync(this.fd).size;
  }

  slice(from: number, to: number): Readable {
    return {
      read: () => {
        const b = new Uint8Array(Math.max(0, Math.min(to, this.size) - from));
        let done = 0;
        while (done < b.length) {
          const n = fs.readSync(this.fd, b, done, b.length - done, from + done);
          if (!n) break;
          done += n;
        }
        return b.buffer.slice(0, done);
      },
    };
  }

  // the engine only uses the size and the slices of a Blob
  get blob(): Blob {
    return this as unknown as Blob;
  }

  close() {
    fs.closeSync(this.fd);
  }
}

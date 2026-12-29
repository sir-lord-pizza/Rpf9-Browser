type Handler = (args: any) => unknown | Promise<unknown>;

function transferables(v: unknown): Transferable[] {
  if (v instanceof ArrayBuffer) return [v];
  if (ArrayBuffer.isView(v) && v.buffer instanceof ArrayBuffer && v.byteOffset === 0 && v.byteLength === v.buffer.byteLength) return [v.buffer];
  return [];
}

// the WebAssembly code cannot be used again after one of these
export class FatalError extends Error {}

export function serve(handlers: Record<string, Handler>) {
  let queue: Promise<void> = Promise.resolve();
  self.onmessage = (e: MessageEvent) => {
    const { id, cmd, args } = e.data;
    if (id === undefined) return;
    queue = queue.then(async () => {
      try {
        const handler = handlers[cmd];
        if (!handler) throw new Error(`unknown command ${cmd}`);
        const data = await handler(args);
        (self as unknown as Worker).postMessage({ id, ok: true, data }, transferables(data));
      } catch (err) {
        (self as unknown as Worker).postMessage({ id, ok: false, error: String((err as Error)?.message ?? err), fatal: err instanceof WebAssembly.RuntimeError || err instanceof RangeError });
      }
    });
  };
}

export class Client {
  private next = 1;
  private closed: Error | null = null;
  private pending = new Map<number, { resolve: (v: any) => void; reject: (e: Error) => void }>();

  constructor(readonly worker: Worker) {
    worker.addEventListener('message', (e: MessageEvent) => {
      const { id, ok, data, error, fatal } = e.data;
      const p = this.pending.get(id);
      if (!p) return;
      this.pending.delete(id);
      if (ok) p.resolve(data);
      else p.reject(fatal ? new FatalError(error) : new Error(error));
    });
  }

  call<T>(cmd: string, args: unknown = {}, transfer: Transferable[] = []): Promise<T> {
    if (this.closed) return Promise.reject(this.closed);
    const id = this.next++;
    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.worker.postMessage({ id, cmd, args }, transfer);
    });
  }

  close(why: Error) {
    this.closed = why;
    this.worker.terminate();
    for (const p of this.pending.values()) p.reject(why);
    this.pending.clear();
  }
}

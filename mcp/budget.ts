// programs that use this server stop waiting after a minute, so long work answers in between and goes on at the next call
export class BusyError extends Error {}

export class Budget {
  private end: number;

  constructor(ms = 35_000) {
    this.end = Date.now() + ms;
  }

  get over(): boolean {
    return Date.now() > this.end;
  }

  async wait<T>(work: Promise<T>, what: string): Promise<T> {
    let timer: NodeJS.Timeout | undefined;
    const late = new Promise<never>((_, reject) => {
      timer = setTimeout(() => reject(new BusyError(`Still busy: ${what}. The work goes on, so call this tool again in a few seconds.`)), Math.max(0, this.end - Date.now()));
    });
    try {
      return await Promise.race([work, late]);
    } finally {
      clearTimeout(timer);
    }
  }
}

export const breathe = () => new Promise<void>((r) => setImmediate(r));

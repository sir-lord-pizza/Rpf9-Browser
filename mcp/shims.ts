// the website's code expects a browser: these are the two parts of one that Node does not have
export const SITE = 'https://rpf9.devtesting.pizza/';

export interface Readable {
  read(): ArrayBuffer;
}

class FileReaderSync {
  readAsArrayBuffer(part: Readable): ArrayBuffer {
    return part.read();
  }
}

Object.assign(globalThis, { FileReaderSync, document: { baseURI: SITE } });

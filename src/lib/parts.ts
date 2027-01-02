export interface ViewPart {
  label: string;
  kind: 'text' | 'image' | 'audio' | 'sounds' | 'model' | 'file';
  lang: string;
  mime: string;
  data: Uint8Array;
}

// what a file holds, from the Rust code: the length of a list of parts, that list, and then the data of each part
export function unpackParts(b: Uint8Array): ViewPart[] {
  let at = 4 + new DataView(b.buffer, b.byteOffset).getUint32(0, true);
  const list = JSON.parse(new TextDecoder().decode(b.subarray(4, at))) as (Omit<ViewPart, 'data'> & { len: number })[];
  return list.map(({ len, ...p }) => ({ ...p, data: b.subarray(at, (at += len)) }));
}

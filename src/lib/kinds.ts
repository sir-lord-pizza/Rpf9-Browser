export type ViewKind = 'text' | 'image' | 'texture' | 'model' | 'video' | 'menu' | 'view' | 'hex';

const MODEL = new Set(['zdr', 'zft', 'zdd', 'zvert']);

const TEXT = new Set([
  'xml', 'meta', 'json', 'txt', 'ini', 'lua', 'csv', 'tsv', 'cfg', 'conf', 'log', 'html', 'htm', 'js', 'mjs', 'ts', 'css',
  'yaml', 'yml', 'toml', 'sql', 'md', 'dat', 'ide', 'ipl', 'sc', 'sch', 'c', 'h', 'cpp', 'hpp', 'cs', 'py', 'sh', 'bat',
  'ps1', 'manifest', 'config', 'props', 'vcxproj', 'nametable', 'list', 'lst', 'srt', 'vtt', 'svg', 'fx', 'hlsl', 'glsl',
]);
const IMAGE = new Set(['png', 'jpg', 'jpeg', 'gif', 'webp', 'bmp', 'avif', 'ico']);

export function extOf(name: string): string {
  const slash = name.lastIndexOf('/');
  const dot = name.lastIndexOf('.');
  return dot > slash ? name.slice(dot + 1).toLowerCase() : '';
}

export const isMenu = (name: string) => ['gfx', 'swf'].includes(extOf(name));

export function viewKindByName(name: string): ViewKind | null {
  const ext = extOf(name);
  if (ext === 'ztd') return 'texture';
  if (MODEL.has(ext)) return 'model';
  if (ext === 'bk2') return 'video';
  if (isMenu(name)) return 'menu';
  if (IMAGE.has(ext)) return 'image';
  if (TEXT.has(ext)) return 'text';
  return null;
}

export function looksLikeText(b: Uint8Array): boolean {
  const n = Math.min(b.length, 8192);
  if (n === 0) return true;
  let bad = 0;
  for (let i = 0; i < n; i++) {
    const c = b[i];
    if (c === 0) return false;
    if (c < 9 || (c > 13 && c < 32)) bad++;
  }
  return bad / n < 0.02;
}

export function languageOf(name: string, b?: Uint8Array): string {
  const ext = extOf(name);
  if (['xml', 'meta', 'svg', 'manifest', 'config', 'props', 'vcxproj'].includes(ext)) return 'xml';
  if (ext === 'json') return 'json';
  if (['html', 'htm'].includes(ext)) return 'html';
  if (['js', 'mjs', 'ts'].includes(ext)) return 'javascript';
  if (ext === 'css') return 'css';
  if (ext === 'lua') return 'lua';
  if (['ini', 'cfg', 'conf', 'toml'].includes(ext)) return 'ini';
  if (['yaml', 'yml'].includes(ext)) return 'yaml';
  if (ext === 'sql') return 'sql';
  if (['sh', 'bat', 'ps1'].includes(ext)) return 'shell';
  if (b) {
    const head = new TextDecoder().decode(b.subarray(0, 256)).trimStart();
    if (head.startsWith('<')) return 'xml';
    if (head.startsWith('{') || head.startsWith('[')) return 'json';
  }
  return 'plain';
}

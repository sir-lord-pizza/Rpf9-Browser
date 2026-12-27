function globToRegex(glob: string): RegExp {
  let re = '';
  for (let i = 0; i < glob.length; i++) {
    const c = glob[i];
    if (c === '*') {
      if (glob[i + 1] === '*') {
        re += '.*';
        i++;
        if (glob[i + 1] === '/') i++;
      } else re += '[^/]*';
    } else if (c === '?') re += '[^/]';
    else re += c.replace(/[.+^${}()|[\]\\]/g, '\\$&');
  }
  return new RegExp(`^${re}$`, 'i');
}

export interface Matcher {
  test(path: string): boolean;
  empty: boolean;
}

export function patterns(text: string): Matcher {
  const list = text
    .split(/[,\n;]/)
    .map((s) => s.trim().replace(/\\/g, '/'))
    .filter(Boolean)
    .map((p) => ({ deep: p.includes('/'), re: globToRegex(p.replace(/^\/+/, '')) }));
  return {
    empty: list.length === 0,
    test(path: string) {
      const base = path.slice(path.lastIndexOf('/') + 1);
      return list.some((p) => (p.deep ? p.re.test(path) || path.split('/').some((_, i, a) => p.re.test(a.slice(i).join('/'))) : p.re.test(base)));
    },
  };
}

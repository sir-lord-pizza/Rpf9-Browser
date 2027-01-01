export const RELEASES = 'https://github.com/sir-lord-pizza/Rpf9-Browser/releases';

// the files that .github/workflows/pages.yml puts in a release
export function fileFor(agent: string): { system: string; file: string } | null {
  if (/android|iphone|ipad|mobile|cros/i.test(agent)) return null;
  if (/windows/i.test(agent)) return { system: 'Windows', file: 'rpf9-browser-windows-x64.exe' };
  if (/linux/i.test(agent) && !/aarch64|arm/i.test(agent)) return { system: 'Linux', file: 'rpf9-browser-linux-x64' };
  return null;
}

export const appFile = fileFor(navigator.userAgent);

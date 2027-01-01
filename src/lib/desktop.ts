export const RELEASES = 'https://github.com/sir-lord-pizza/Rpf9-Browser/releases';

// the files that .github/workflows/pages.yml puts in a release
export function fileFor(agent: string, touchPoints = 0, graphicsCard = ''): { system: string; file: string; note?: string } | null {
  if (/android|iphone|ipad|mobile|cros/i.test(agent)) return null;
  if (/windows/i.test(agent)) return { system: 'Windows', file: 'rpf9-browser-windows-x64.exe' };
  if (/linux/i.test(agent) && !/aarch64|arm/i.test(agent)) return { system: 'Linux', file: 'rpf9-browser-linux-x64' };
  // an iPad says that it is a Mac, and only its touch screen gives it away. Every Mac says "Intel", so only the graphics card tells the truth, and Safari hides that too
  if (/macintosh/i.test(agent) && touchPoints < 2 && !/intel|amd|radeon|nvidia|geforce/i.test(graphicsCard)) {
    return { system: 'Mac', file: 'rpf9-browser-macos-arm64.zip', note: 'This is for a Mac with an Apple chip (M1 or newer). It does not work on a Mac with an Intel processor. To see which one you have, open the Apple menu and click About This Mac.' };
  }
  return null;
}

function graphicsCard(): string {
  const gl = document.createElement('canvas').getContext('webgl');
  const info = gl?.getExtension('WEBGL_debug_renderer_info');
  const name = gl ? String(gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER)) : '';
  gl?.getExtension('WEBGL_lose_context')?.loseContext();
  return name;
}

const isMac = /macintosh/i.test(navigator.userAgent);
export const appFile = fileFor(navigator.userAgent, navigator.maxTouchPoints, isMac ? graphicsCard() : '');

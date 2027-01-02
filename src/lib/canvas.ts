import type { RgbaImage } from './app.svelte';

// a texture as the Rust code gives it, which is a PNG when it has a high dynamic range
export async function canvasOf(r: RgbaImage): Promise<HTMLCanvasElement> {
  const canvas = Object.assign(document.createElement('canvas'), { width: r.width, height: r.height });
  const ctx = canvas.getContext('2d')!;
  if (r.png) ctx.drawImage(await createImageBitmap(new Blob([r.data], { type: 'image/png' })), 0, 0);
  else ctx.putImageData(new ImageData(new Uint8ClampedArray(r.data), r.width, r.height), 0, 0);
  return canvas;
}

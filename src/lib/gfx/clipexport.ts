import { applyPalette, GIFEncoder, quantize } from 'gifenc';
import { BufferTarget, CanvasSource, Mp4OutputFormat, Output, QUALITY_HIGH } from 'mediabunny';
import { videoCodec } from '../videoexport';

export interface ClipJob {
  frames: number;
  rate: number;
  // everything is drawn on this one
  canvas: HTMLCanvasElement;
  draw: (frame: number) => void;
  progress: (done: number) => void;
  cancelled: () => boolean;
}

const breathe = () => new Promise((r) => setTimeout(r));

export async function saveGif(job: ClipJob): Promise<Blob | null> {
  const { width, height } = job.canvas;
  const ctx = job.canvas.getContext('2d', { willReadFrequently: true })!;
  const gif = GIFEncoder();
  // programs play a GIF that is faster than 50 frames a second much too slow
  const step = Math.ceil(job.rate / 50);
  let time = 0;
  for (let f = 0; f < job.frames; f += step) {
    if (job.cancelled()) return null;
    job.draw(f);
    const { data } = ctx.getImageData(0, 0, width, height);
    const pixels = new Uint32Array(data.buffer);
    const seen = new Uint32Array(pixels.length);
    let n = 0;
    // a pixel of a GIF is there or not, nothing in between
    for (let i = 0; i < pixels.length; i++) if (data[i * 4 + 3] > 127) seen[n++] = pixels[i];
    const palette = n ? quantize(new Uint8Array(seen.buffer, 0, n * 4).slice(), 255, { format: 'rgb565' }) : [[0, 0, 0]];
    const index = applyPalette(new Uint8Array(data.buffer), palette, 'rgb565');
    const clear = palette.length;
    const holes = n < pixels.length;
    if (holes) {
      palette.push([0, 0, 0]);
      for (let i = 0; i < pixels.length; i++) if (data[i * 4 + 3] <= 127) index[i] = clear;
    }
    // a GIF counts in hundredths of a second, so the rounding is spread over the frames
    const next = Math.round((Math.min(f + step, job.frames) / job.rate) * 100);
    gif.writeFrame(index, width, height, { palette, delay: (next - time) * 10, transparent: holes, transparentIndex: holes ? clear : 0, dispose: 2 });
    time = next;
    job.progress(f + 1);
    await breathe();
  }
  gif.finish();
  return new Blob([gif.bytes() as BlobPart], { type: 'image/gif' });
}

export async function saveMp4(job: ClipJob): Promise<Blob | null> {
  const codec = await videoCodec(job.canvas.width, job.canvas.height, job.rate);
  const output = new Output({ format: new Mp4OutputFormat({ fastStart: 'in-memory' }), target: new BufferTarget() });
  const video = new CanvasSource(job.canvas, { codec, quality: QUALITY_HIGH });
  output.addVideoTrack(video, { frameRate: job.rate });
  await output.start();
  try {
    for (let f = 0; f < job.frames; f++) {
      if (job.cancelled()) {
        await output.cancel();
        return null;
      }
      job.draw(f);
      await video.add(f / job.rate, 1 / job.rate);
      job.progress(f + 1);
      if (f % 10 === 0) await breathe();
    }
    await output.finalize();
  } catch (e) {
    await output.cancel().catch(() => undefined);
    throw e;
  }
  return new Blob([(output.target as BufferTarget).buffer!], { type: 'video/mp4' });
}

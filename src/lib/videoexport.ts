import {
  AudioSample,
  AudioSampleSource,
  BufferTarget,
  getFirstEncodableAudioCodec,
  getFirstEncodableVideoCodec,
  Mp4OutputFormat,
  Output,
  QUALITY_HIGH,
  VideoSample,
  VideoSampleSource,
} from 'mediabunny';
import { parseYuv } from './yuvgl';

export interface ExportJob {
  frames: number;
  fps: number;
  width: number;
  height: number;
  frame: (n: number) => Promise<ArrayBuffer>;
  wav: ArrayBuffer | null;
  progress: (done: number) => void;
  cancelled: () => boolean;
}

export async function videoCodec(width: number, height: number, frameRate: number) {
  if (typeof VideoEncoder === 'undefined') throw new Error('This browser cannot make video files. Use Chrome, Edge or Firefox.');
  const codec = await getFirstEncodableVideoCodec(['avc', 'hevc', 'vp9', 'av1'], { width, height, quality: QUALITY_HIGH, frameRate });
  if (!codec) throw new Error(`This browser has no video encoder for ${width}×${height}.`);
  return codec;
}

export async function exportMp4(job: ExportJob): Promise<Blob | null> {
  const w = job.width & ~1;
  const h = job.height & ~1;
  const vcodec = await videoCodec(w, h, job.fps);
  const output = new Output({ format: new Mp4OutputFormat({ fastStart: 'in-memory' }), target: new BufferTarget() });
  const video = new VideoSampleSource({ codec: vcodec, quality: QUALITY_HIGH });
  output.addVideoTrack(video, { frameRate: job.fps });

  let sound: { source: AudioSampleSource; samples: Int16Array; channels: number; rate: number } | null = null;
  if (job.wav) {
    const dv = new DataView(job.wav);
    const channels = dv.getUint16(22, true);
    const rate = dv.getUint32(24, true);
    const acodec = await getFirstEncodableAudioCodec(['aac', 'opus'], { numberOfChannels: channels, sampleRate: rate, quality: QUALITY_HIGH });
    if (acodec) {
      const source = new AudioSampleSource({ codec: acodec, quality: QUALITY_HIGH });
      output.addAudioTrack(source);
      sound = { source, samples: new Int16Array(job.wav, 44), channels, rate };
    }
  }

  await output.start();
  try {
    if (sound) {
      const total = sound.samples.length / sound.channels;
      for (let off = 0; off < total; off += sound.rate) {
        const n = Math.min(sound.rate, total - off);
        const s = new AudioSample({
          data: sound.samples.subarray(off * sound.channels, (off + n) * sound.channels),
          format: 's16',
          numberOfChannels: sound.channels,
          sampleRate: sound.rate,
          timestamp: off / sound.rate,
        });
        await sound.source.add(s);
        s.close();
      }
    }
    for (let i = 0; i < job.frames; i++) {
      if (job.cancelled()) {
        await output.cancel();
        return null;
      }
      const f = parseYuv(await job.frame(i));
      const planes = new Uint8Array(f.y.buffer, f.y.byteOffset, f.y.length + f.u.length + f.v.length);
      const s = new VideoSample(planes, {
        format: 'I420',
        codedWidth: f.width,
        codedHeight: f.height,
        visibleRect: { left: 0, top: 0, width: w, height: h },
        timestamp: i / job.fps,
        duration: 1 / job.fps,
        colorSpace: { primaries: 'bt709', transfer: 'bt709', matrix: 'smpte170m', fullRange: false },
      });
      await video.add(s);
      s.close();
      job.progress(i + 1);
    }
    await output.finalize();
  } catch (e) {
    await output.cancel().catch(() => undefined);
    throw e;
  }
  return new Blob([(output.target as BufferTarget).buffer!], { type: 'video/mp4' });
}

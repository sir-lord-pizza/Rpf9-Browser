declare module 'gifenc' {
  type Palette = number[][];
  interface FrameOptions {
    palette: Palette;
    delay: number;
    transparent?: boolean;
    transparentIndex?: number;
    dispose?: number;
  }
  export function GIFEncoder(): { writeFrame(index: Uint8Array, width: number, height: number, options: FrameOptions): void; finish(): void; bytes(): Uint8Array };
  export function quantize(rgba: Uint8Array, colors: number, options?: { format?: 'rgb565' | 'rgb444' | 'rgba4444' }): Palette;
  export function applyPalette(rgba: Uint8Array, palette: Palette, format?: 'rgb565' | 'rgb444' | 'rgba4444'): Uint8Array;
}

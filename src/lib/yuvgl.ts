export interface YuvFrame {
  width: number;
  height: number;
  alpha: boolean;
  y: Uint8Array;
  u: Uint8Array;
  v: Uint8Array;
  a: Uint8Array | null;
}

export function parseYuv(buf: ArrayBuffer): YuvFrame {
  const dv = new DataView(buf);
  const width = dv.getUint32(0, true);
  const height = dv.getUint32(4, true);
  const alpha = dv.getUint32(8, true) === 1;
  const cw = Math.ceil(width / 2);
  const ch = Math.ceil(height / 2);
  let o = 12;
  const take = (n: number) => new Uint8Array(buf, (o += n) - n, n);
  const y = take(width * height);
  const u = take(cw * ch);
  const v = take(cw * ch);
  return { width, height, alpha, y, u, v, a: alpha ? take(width * height) : null };
}

const VERT = `#version 300 es
out vec2 uv;
void main() {
  vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  uv = vec2(p.x, 1.0 - p.y);
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const FRAG = `#version 300 es
precision highp float;
uniform sampler2D ty, tu, tv, ta;
uniform bool hasA;
in vec2 uv;
out vec4 o;
void main() {
  float y = texture(ty, uv).r;
  float u = texture(tu, uv).r - 128.0 / 255.0;
  float v = texture(tv, uv).r - 128.0 / 255.0;
  o = vec4(y + 1.402 * v, y - 0.344136 * u - 0.714136 * v, y + 1.772 * u, hasA ? texture(ta, uv).r : 1.0);
}`;

export class YuvRenderer {
  private gl: WebGL2RenderingContext;
  private tex: WebGLTexture[] = [];
  private hasA: WebGLUniformLocation | null;
  private size = '';

  constructor(private canvas: HTMLCanvasElement) {
    const gl = canvas.getContext('webgl2', { premultipliedAlpha: false, preserveDrawingBuffer: true, antialias: false });
    if (!gl) throw new Error('This browser cannot show the video, because WebGL 2 is not available.');
    this.gl = gl;
    const prog = gl.createProgram()!;
    for (const [type, src] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, FRAG]] as const) {
      const sh = gl.createShader(type)!;
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(sh) ?? 'shader error');
      gl.attachShader(prog, sh);
    }
    gl.linkProgram(prog);
    gl.useProgram(prog);
    ['ty', 'tu', 'tv', 'ta'].forEach((name, i) => {
      gl.uniform1i(gl.getUniformLocation(prog, name), i);
      const t = gl.createTexture()!;
      gl.activeTexture(gl.TEXTURE0 + i);
      gl.bindTexture(gl.TEXTURE_2D, t);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
      this.tex.push(t);
    });
    this.hasA = gl.getUniformLocation(prog, 'hasA');
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  }

  draw(f: YuvFrame) {
    const gl = this.gl;
    const cw = Math.ceil(f.width / 2);
    const ch = Math.ceil(f.height / 2);
    const size = `${f.width}x${f.height}`;
    const fresh = size !== this.size;
    if (fresh) {
      this.size = size;
      this.canvas.width = f.width;
      this.canvas.height = f.height;
      gl.viewport(0, 0, f.width, f.height);
    }
    const planes: [Uint8Array | null, number, number][] = [[f.y, f.width, f.height], [f.u, cw, ch], [f.v, cw, ch], [f.a, f.width, f.height]];
    planes.forEach(([data, w, h], i) => {
      if (!data) return;
      gl.activeTexture(gl.TEXTURE0 + i);
      if (fresh) gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, w, h, 0, gl.RED, gl.UNSIGNED_BYTE, data);
      else gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, w, h, gl.RED, gl.UNSIGNED_BYTE, data);
    });
    gl.uniform1i(this.hasA, f.a ? 1 : 0);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }
}

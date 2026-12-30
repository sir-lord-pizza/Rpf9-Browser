import fs from 'node:fs';
import zlib from 'node:zlib';
fs.mkdirSync('src/wasm', { recursive: true });
for (const name of ['rpfweb.wasm', 'rpfcs.wasm']) {
  fs.copyFileSync(`target/wasm32-unknown-unknown/release/${name}`, `src/wasm/${name}`);
  console.log('copied', name, fs.statSync(`src/wasm/${name}`).size, 'bytes');
}
// the MCP server is one file with everything in it
fs.writeFileSync('src/wasm/rpfcs.wasm.gz', zlib.gzipSync(fs.readFileSync('src/wasm/rpfcs.wasm'), { level: 9 }));

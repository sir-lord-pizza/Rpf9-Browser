import fs from 'node:fs';
fs.mkdirSync('src/wasm', { recursive: true });
for (const name of ['rpfweb.wasm', 'rpfcs.wasm']) {
  fs.copyFileSync(`target/wasm32-unknown-unknown/release/${name}`, `src/wasm/${name}`);
  console.log('copied', name, fs.statSync(`src/wasm/${name}`).size, 'bytes');
}

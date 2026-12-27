import fs from 'node:fs';
fs.mkdirSync('src/wasm', { recursive: true });
fs.copyFileSync('target/wasm32-unknown-unknown/release/rpfweb.wasm', 'src/wasm/rpfweb.wasm');
console.log('copied rpfweb.wasm', fs.statSync('src/wasm/rpfweb.wasm').size, 'bytes');

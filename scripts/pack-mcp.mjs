import fs from 'node:fs';
import { downloadZip } from 'client-zip';

const { version } = JSON.parse(fs.readFileSync('package.json', 'utf8'));
const manifest = {
  manifest_version: '0.3',
  name: 'rpf9-browser',
  display_name: 'RPF9 Browser',
  version,
  description: 'Look through the game files of GTA VI and read its scripts as code.',
  long_description: 'Finds and reads files in the RPF9 archives of GTA VI on your own computer, and turns the scripts of the game into readable code. It only reads, it cannot change your game files. You need the game folder, with `game_scarlett_master.exe` in it.',
  author: { name: 'RPF9 Browser', url: 'https://github.com/sir-lord-pizza/Rpf9-Browser' },
  homepage: 'https://rpf9.devtesting.pizza',
  documentation: 'https://github.com/sir-lord-pizza/Rpf9-Browser#use-it-from-an-ai-assistant',
  license: 'MIT',
  server: {
    type: 'node',
    entry_point: 'rpf9-mcp.mjs',
    mcp_config: { command: 'node', args: ['${__dirname}/rpf9-mcp.mjs', '${user_config.game_folder}'] },
  },
  user_config: {
    game_folder: { type: 'directory', title: 'Game folder', description: 'The folder that holds game_scarlett_master.exe', required: true },
  },
  compatibility: { runtimes: { node: '>=20.0.0' } },
};
const zip = downloadZip([
  { name: 'manifest.json', input: JSON.stringify(manifest, null, 2) },
  { name: 'rpf9-mcp.mjs', input: fs.readFileSync('dist/mcp/rpf9-mcp.mjs') },
]);
fs.writeFileSync('dist/mcp/rpf9-browser.mcpb', Buffer.from(await zip.arrayBuffer()));
console.log('packed rpf9-browser.mcpb', fs.statSync('dist/mcp/rpf9-browser.mcpb').size, 'bytes');

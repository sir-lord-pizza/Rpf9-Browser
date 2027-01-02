import './shims';
import { isMainThread } from 'node:worker_threads';
import { McpServer } from '@modelcontextprotocol/sdk/server/mcp.js';
import { StdioServerTransport } from '@modelcontextprotocol/sdk/server/stdio.js';
import { z } from 'zod';
import { patterns } from '../src/lib/glob';
import { version } from '../package.json';
import { Budget } from './budget';
import { work } from './csworker';
import { readable } from './files';
import { Game } from './game';
import { joaat, long, name64 } from '../src/lib/hash';
import { natives, type Native } from './natives';
import { SCRIPT } from '../src/lib/scripts';
import { viewer } from '../src/lib/viewer';
import { functionsOf, Scripts } from './scripts';

const folder = process.argv[2] ?? process.env.RPF9_GAME_FOLDER;
if (!folder && isMainThread) {
  console.error('Start this with the game folder, the one that holds game_scarlett_master.exe:\n  node rpf9-mcp.mjs "D:\\Games\\GTA6"');
  process.exit(1);
}

const game = new Game(folder ?? '');
const scripts = new Scripts(game);
let nativeList: Promise<Native[]> | null = null;

const server = new McpServer(
  { name: 'rpf9-browser', version },
  {
    instructions:
      'Reads the game archives (RPF9) of GTA VI on this computer. It cannot change anything. Paths look like pack/story000/story000_script.rpf/<nested>.rpf/acthub.zscript, and archives act like folders. ' +
      'Scripts (.zscript) are decompiled to C#: use list_functions first, since a whole script can be many megabytes, then read_script for one function. ' +
      'Most functions are named after their place in the script (func_0034AD), because the game does not store the real names. Many native names are guesses of the community, so treat them as hints. ' +
      'The first use of scripts takes up to a minute. When a tool says it is still busy, call it again with the same arguments.',
  },
);

type Reply = { content: { type: 'text'; text: string }[]; isError?: boolean };

function tool<T extends z.ZodRawShape>(name: string, title: string, description: string, inputSchema: T, run: (args: z.infer<z.ZodObject<T>>, budget: Budget) => Promise<string>) {
  const call = async (args: unknown): Promise<Reply> => {
    try {
      const budget = new Budget();
      await budget.wait(game.start(), 'the keys and the name lists are being loaded');
      return { content: [{ type: 'text', text: await run(args as z.infer<z.ZodObject<T>>, budget) }] };
    } catch (e) {
      return { content: [{ type: 'text', text: (e as Error).message }], isError: true };
    }
  };
  server.registerTool(name, { title, description, inputSchema, annotations: { readOnlyHint: true, openWorldHint: false } }, call as never);
}

const size = (n: number) => (n >= 1048576 ? `${(n / 1048576).toFixed(1)} MB` : n >= 1024 ? `${(n / 1024).toFixed(1)} KB` : `${n} bytes`);
const filePath = z.string().describe('Path from the game folder, for example common.rpf/data/version.txt');
const start = z.number().int().min(0).default(0);

// a list of names that is missing explains why a file is not found
const withWarnings = (text: string) => [text, ...game.warnings.map((w) => `[${w}]`)].join('\n\n');

function page(text: string, from: number, max: number): string {
  const part = text.slice(from, from + max);
  const end = from + part.length;
  return end < text.length ? `${part}\n\n[characters ${from} to ${end} of ${text.length}, call again with offset ${end} for more]` : part;
}

tool(
  'list_files',
  'List a folder or archive',
  'Lists what is in a folder of the game or in an archive (.rpf). Archives inside archives work like folders.',
  { path: z.string().default('').describe('Folder or archive, empty for the game folder'), offset: start, limit: z.number().int().min(1).max(1000).default(200) },
  async ({ path, offset, limit }) => {
    const order = { folder: 0, archive: 1, file: 2 };
    const all = game.list(game.find(path)).sort((a, b) => order[a.kind] - order[b.kind] || a.name.localeCompare(b.name));
    const more = offset + limit < all.length ? `\n\n[${all.length} in total, call again with offset ${offset + limit} for more]` : '';
    return withWarnings(all.slice(offset, offset + limit).map((x) => `${x.name}${x.kind === 'folder' ? '/' : ''}  (${x.kind}, ${size(x.size)})`).join('\n') + more || 'Nothing is in here.');
  },
);

tool(
  'find_files',
  'Find files by name',
  'Finds files anywhere in the game by name, also inside archives in archives. Files whose name is not known only have a hash as their name.',
  { pattern: z.string().describe('With * and ?, for example *kamacho* or *.zscript'), limit: z.number().int().min(1).max(1000).default(100) },
  async ({ pattern, limit }, budget) => {
    const done = await game.fillIndex(budget);
    const m = patterns(/[*?]/.test(pattern) ? pattern : `*${pattern}*`);
    const out: string[] = [];
    let total = 0;
    for (const f of game.names()) if (m.test(f.path)) if (++total <= limit) out.push(`${f.path}  (${size(f.size)})`);
    const notes = [total > limit ? `${total} files match, these are the first ${limit}` : '', done ? '' : `Not everything is searched yet (${game.indexed} archives and folders so far). Call again to go on`, game.skipped.length ? `${game.skipped.length} folders or archives could not be read, like ${game.skipped[0]}` : ''].filter(Boolean);
    return withWarnings([out.join('\n') || 'No file matches.', ...notes.map((n) => `[${n}]`)].join('\n\n'));
  },
);

tool(
  'read_file',
  'Read a file',
  'Reads a file as text. Game data becomes XML or JSON, a texture dictionary becomes a list of its textures, and other binary files show their first bytes. For scripts use list_functions and read_script.',
  { path: filePath, offset: start, max_characters: z.number().int().min(100).max(200_000).default(20_000) },
  async ({ path, offset, max_characters }) => {
    const place = game.find(path);
    if (place.kind !== 'file' && place.kind !== 'loose') throw new Error(`${place.path || 'The game folder'} is a folder or archive. Use list_files for it.`);
    if (place.kind === 'file' && place.row[4] === SCRIPT) throw new Error(`${place.path} is a script. Use list_functions and read_script for it.`);
    const { what, text } = readable(game, place);
    return `[${place.path}: ${what}]\n${page(text, offset, max_characters)}`;
  },
);

async function script(path: string, budget: Budget): Promise<{ code: string; warnings: string[]; path: string }> {
  const place = game.find(path);
  if (place.kind !== 'file') throw new Error(`${place.path} is not a script.`);
  const set = scripts.of(place);
  await budget.wait(set.start(), 'the C# decompiler and its lists of names are being loaded');
  return { code: await budget.wait(set.code(place.row[0]), 'the script is being written as C#, which takes a minute or more for the largest ones'), warnings: set.warnings, path: place.path };
}

const scriptPath = z.string().describe('Path of a .zscript file, as find_files gives it');

tool(
  'list_functions',
  'List the functions of a script',
  'Lists the functions of a script (.zscript) with how many lines each has. The name in front of each line is the one for read_script.',
  { path: scriptPath, offset: start, limit: z.number().int().min(1).max(2000).default(300) },
  async ({ path, offset, limit }, budget) => {
    const s = await script(path, budget);
    const all = functionsOf(s.code);
    const more = offset + limit < all.length ? `\n\n[${all.length} functions, call again with offset ${offset + limit} for more]` : '';
    return [s.code.slice(0, s.code.indexOf('\n')), ...s.warnings.map((w) => `// ${w}`), ...all.slice(offset, offset + limit).map((f) => `${f.name}: ${f.head.replace(/\s*\/\/ func_.*/, '')}  [${f.text.split('\n').length} lines]`)].join('\n') + more;
  },
);

tool(
  'read_script',
  'Read a script as code',
  'Decompiles a script (.zscript) to C#. Give a function name to read only that one, which is best: a whole script can be many megabytes.',
  { path: scriptPath, function: z.string().optional().describe('For example func_0034AD, as list_functions gives it'), offset: start, max_characters: z.number().int().min(100).max(200_000).default(20_000) },
  async ({ path, function: fn, offset, max_characters }, budget) => {
    const s = await script(path, budget);
    let text = s.code;
    if (fn) {
      const at = parseInt(/^f(?:unc)?_([0-9a-f]+)/i.exec(fn.trim())?.[1] ?? '', 16);
      const found = functionsOf(s.code).find((f) => parseInt(f.name.slice(5), 16) === at);
      if (!found) throw new Error(`${s.path} has no function ${fn}. Use list_functions to see which it has.`);
      text = found.text;
    }
    return [...s.warnings.map((w) => `// ${w}`), page(text, offset, max_characters)].join('\n');
  },
);

tool(
  'search_scripts',
  'Search the code of all scripts',
  'Searches the C# code of every script in the game: who calls a native, uses a name or a hash, or calls a function of another script. Scripts whose instructions use it are searched first, which is quick for natives, names and hashes. Gives the script, the function and the line. When not everything fits in one answer it says how to go on.',
  {
    query: z.string().min(2).describe('For example SET_ENTITY_COORDS, kamacho, Hash("weapon_unarmed") or, for a model, Hash64("kamacho")'),
    regex: z.boolean().default(false),
    match_case: z.boolean().default(false),
    from_script: start.describe('Where to go on, as the last answer said'),
    limit: z.number().int().min(1).max(500).default(60),
  },
  async ({ query, regex, match_case, from_script, limit }, budget) => {
    const r = await scripts.search({ text: query, regex, matchCase: match_case, maxMatchesPerFile: limit }, from_script, limit, budget);
    const out: string[] = [];
    let last = '';
    for (const h of r.hits) {
      if (h.path !== last) out.push(`\n${(last = h.path)}`);
      out.push(`  ${h.fn}: ${h.line}`);
    }
    const end =
      r.next === null
        ? `[all ${r.total} scripts searched, ${r.hits.length} lines found in this part]`
        : r.next === r.sure
          ? `[all ${r.sure} scripts whose instructions use this are searched. To also search the words in the code of the other ${r.total - r.sure} scripts, which takes minutes, call again with from_script ${r.next}]`
          : `[${r.next} of ${r.total} scripts searched${r.next < r.sure ? `, ${r.sure} of them use this and go first` : ''}, call again with from_script ${r.next} to go on]`;
    return `${out.join('\n').trim() || 'Nothing found in this part.'}\n\n${end}`;
  },
);

tool(
  'find_natives',
  'Find natives',
  'Finds natives, the functions of the game that scripts call, by a part of their name or by their id. Gives what they take and return, and how sure each list is of the name.',
  { query: z.string().min(2).describe('For example VEHICLE_ALARM, or 0x45D148872FEFFA2D'), limit: z.number().int().min(1).max(200).default(30) },
  async ({ query, limit }) => {
    nativeList ??= natives().catch((e) => {
      nativeList = null;
      throw e;
    });
    const words = query.toLowerCase().split(/\s+/);
    const hits = (await nativeList).filter((n) => words.every((w) => `${n.name} ${n.id} ${n.sources.join(' ')}`.toLowerCase().includes(w)));
    const more = hits.length > limit ? `\n\n[${hits.length} natives match, these are the first ${limit}]` : '';
    return hits.slice(0, limit).map((n) => `${n.returns || 'unknown'} ${n.name}(${n.params.join(', ')})\n  id ${n.id}\n  ${n.sources.join('\n  ')}`).join('\n') + more || 'No native matches.';
  },
);

tool(
  'look_up_hash',
  'Look up a hash or a name',
  'Gives the known name of a hash, as hex or as a number like scripts show it. That can be a short one of 32 bits (joaat) or a long one of 64 bits (the low half of MurmurHash3 x64 128). For any other text it gives both hashes. Scripts use the long one for models (vehicles, peds and objects), and the short one for weapons and most other things.',
  { value: z.string().min(1).describe('For example 0x1B7C6163, -1478936411, 0xF57BB1C97ED148F6 or kamacho') },
  async ({ value }) => {
    const v = value.trim();
    const hash = viewer().hashText(v);
    if (hash) {
      const names = game.engine.hashNames(hash.keys);
      return withWarnings(hash.values.map(BigInt).map((n, i) => `0x${n.toString(16).toUpperCase().padStart(hash.size * 2, '0')} (${BigInt.asIntN(hash.size * 8, n)}) is ${names[hash.keys[i]] ? `the hash of "${names[hash.keys[i]]}"` : 'not the hash of a name in the lists'}.`).join('\n'));
    }
    const h = joaat(v);
    return `"${v}"\n  joaat (32 bits): 0x${h.toString(16).toUpperCase().padStart(8, '0')} (${h | 0})\n  MurmurHash3 (64 bits): ${long(name64(v))}`;
  },
);

if (isMainThread) {
  await server.connect(new StdioServerTransport());
  console.error(`rpf9-browser ${version} is ready for ${game.root}`);
} else void work();

import { hex } from './format';
import { joaat, name64 } from './hash';

export type ModelGroup = 'vehicles' | 'peds' | 'weapons' | 'attachments' | 'objects';

export interface ModelEntry {
  ModelName: string;
  ActualName: string;
  // the short hash, for models that the game knows by the long one
  Joaat?: string;
  Variants?: Record<string, ModelEntry>;
  Files?: string[];
}

export type ModelList = Record<string, ModelEntry>;

export interface ListedFile<T> {
  path: string;
  hash: string;
  item: T;
}

export interface ModelSource<T> {
  // every file in a folder or archive, also those in the archives inside it
  files(path: string): Promise<ListedFile<T>[]>;
  // the different texts that the first group of the pattern finds in the XML of a file
  matches(file: ListedFile<T>, pattern: RegExp): Promise<string[]>;
  texts(file: ListedFile<T>): Promise<Record<string, string>>;
  // the long hash of this model can not be known
  leaveOut(model: string): void;
  // throws to stop the work
  progress(what: string, done: number, total: number): void;
}

const DATA = 'packs.rpf/packs/base/data';
const VEHICLE_DATA = `${DATA}/vehicles/vehicle_metadata.rpf`;
const WEAPON_DATA = `${DATA}/weapons/weapon_metadata.rpf`;
const PED_KITS = `${DATA}/character_kits_streamed.rpf`;
const PROPS = 'levels.rpf/levels/americas/props';
const TEXT = 'data.rpf/data/lang/american_final.rpf';
const TABLES = ['global', 'idb_vehicle', 'idb_weapon', 'idb_weapon_mod'];
const MODEL = /\.(zdr|zft|zdd)$/i;
const LOD = /(_hi|_mid|_lod|_slod|\+hi|\+lo)$/;
const NONE = '0'.repeat(16);

const MODEL_FOLDERS: Record<ModelGroup, string[]> = {
  vehicles: ['levels.rpf/levels/americas/vehicles'],
  peds: ['packs.rpf/packs/base/models', 'pack/core_restofworld/core_restofworld.rpf/characters/data'],
  weapons: ['data.rpf/models/weapons.rpf', PROPS],
  attachments: ['data.rpf/models/weapons.rpf', PROPS],
  objects: [PROPS],
};

const archiveOf = (path: string) => path.slice(0, path.indexOf('.rpf') + 4);

export function archivesFor(group: ModelGroup, withFiles: boolean): string[] {
  const paths = group === 'objects' ? [PROPS] : [DATA, TEXT];
  if (withFiles) paths.push(...MODEL_FOLDERS[group]);
  return [...new Set(paths.map(archiveOf))];
}

const known = (name: string) => !/^0x(?:[0-9a-f]{8}|[0-9a-f]{16})$/i.test(name);
const hashOf = (name: string) => (known(name) ? joaat(name) : Number(name));

// names in the XML come from lists that can change, so they are compared by hash
const tagHashes = new Map<string, number>();
function tagHash(name: string): number {
  let hash = tagHashes.get(name);
  if (hash === undefined) {
    hash = /^_0x[0-9a-f]{8}$/i.test(name) ? Number(name.slice(1)) : joaat(name);
    tagHashes.set(name, hash);
  }
  return hash;
}

const tag = (name: string) => `(?:${name}|_0x${tagHash(name).toString(16).padStart(8, '0')})`;
const records = (...types: string[]) => new RegExp(`^ {4}(<Item type="(?:${types.join('|')})">\\n[\\s\\S]*?)^ {4}</Item>`, 'gmi');
const isType = (record: string, name: string) => tagHash(/type="([^"]*)"/.exec(record)![1]) === tagHash(name);

const DRAWABLE = new RegExp(`<${tag('Drawable')}>([^<]*)<`, 'gi');
const ELEMENT = new RegExp(`<${tag('Element')}>([^<]*)<`, 'gi');
const MOD = new RegExp(`<${tag('Mod')}>([^<]*)<`, 'gi');
const OPTION = new RegExp(`<Item type="${tag('CElementProfileOption')}">([\\s\\S]*?)<${tag('Variants')}`, 'gi');
const NOT = new RegExp(`^( *)<(\\w+) type="${tag('CElementProfileConditionNot')}">[\\s\\S]*?^\\1</\\2>`, 'gmi');
const AND = new RegExp(tag('CElementProfileConditionAnd'), 'i');

function find(record: string, name: string): string | undefined {
  const want = tagHash(name);
  for (const m of record.matchAll(/^ {6}<([\w.-]+)>([^<]*)</gm)) if (tagHash(m[1]) === want) return m[2];
}

const field = (record: string, name: string) => find(record, name) ?? '';

function nameOf(record: string, name: string): string {
  const found = find(record, name);
  if (found === undefined) throw new Error(`The game data has no field "${name}" where the page expects it, so this list would be wrong.`);
  return found;
}

// a hash of 64 bits, as the archives list it
function fileHash(name: string): string {
  if (!name) return NONE;
  return known(name) ? name64(name).toString(16).padStart(16, '0') : name.slice(2).toLowerCase();
}

function listItems(record: string, name: string): string[] {
  const body = new RegExp(`^ {6}<(${tag(name)}) n="\\d+">\\n([\\s\\S]*?)^ {6}</\\1>`, 'mi').exec(record)?.[2] ?? '';
  return [...body.matchAll(/<Item>([^<]*)</g)].map((m) => m[1]);
}

const baseName = (path: string) => path.slice(path.lastIndexOf('/') + 1).replace(/\.[^.]*$/, '').toLowerCase();
const stemOf = (path: string) => baseName(path).replace(LOD, '');

class ModelFiles {
  readonly byStem = new Map<string, string[]>();
  private stems = new Map<string, string>();

  constructor(files: ListedFile<unknown>[]) {
    for (const f of files) {
      if (!MODEL.test(f.path)) continue;
      const stem = stemOf(f.path);
      this.stems.set(f.hash, stem);
      const same = this.byStem.get(stem);
      if (same) same.push(f.path);
      else this.byStem.set(stem, [f.path]);
    }
  }

  of(hashes: Iterable<string>): string[] {
    const stems = new Set<string>();
    for (const h of hashes) {
      const stem = h === NONE ? undefined : this.stems.get(h);
      if (stem !== undefined) stems.add(stem);
    }
    return [...stems].flatMap((s) => this.byStem.get(s)!).sort();
  }
}

export async function modelList<T>(group: ModelGroup, withFiles: boolean, source: ModelSource<T>): Promise<ModelList> {
  const out = new Map<string, ModelEntry>();

  const add = (hash: string, name: string, more: Omit<ModelEntry, 'ModelName'>) => {
    const entry: ModelEntry = { ModelName: known(name) ? name.toLowerCase() : '', ...more };
    out.set(hash, entry);
    return entry;
  };

  // scripts and data have models by their long hash, and only some data by the short one
  const addModel = (name: string, short: string, actual: string, files?: string[]) => add(`0x${fileHash(name).toUpperCase()}`, name, { ActualName: actual, Joaat: hex(hashOf(short), 8), ...(files && { Files: files }) });
  const addWeapon = (name: string, actual: string, files?: string[]) => add(hex(hashOf(name), 8), name, { ActualName: actual, ...(files && { Files: files }) });

  const readAll = async (what: string, files: ListedFile<T>[], pattern: RegExp, each: (found: string[], file: ListedFile<T>) => void) => {
    for (const [i, f] of files.entries()) {
      source.progress(what, i, files.length);
      each(await source.matches(f, pattern), f);
    }
  };

  const models = async () => {
    if (!withFiles) return null;
    const files: ListedFile<T>[] = [];
    for (const [i, path] of MODEL_FOLDERS[group].entries()) {
      source.progress('Looking for model files', i, MODEL_FOLDERS[group].length);
      files.push(...(await source.files(path)));
    }
    return new ModelFiles(files);
  };

  const texts = async () => {
    const all = new Map<number, string>();
    source.progress('Reading the names that players see', 0, 1);
    for (const f of await source.files(TEXT)) {
      if (!TABLES.includes(baseName(f.path))) continue;
      for (const [key, text] of Object.entries(await source.texts(f))) all.set(hashOf(key), text);
    }
    return (name: string) => (name && hashOf(name) ? (all.get(hashOf(name)) ?? '') : '');
  };

  const vehicles = async () => {
    const text = await texts();
    const files = await models();
    const types: string[] = [];
    const items = new Map<number, string[]>();
    // the combined files repeat the others, and need a lot of memory
    const data = (await source.files(VEHICLE_DATA)).filter((f) => f.path.endsWith('.zmt') && !/\/(lights|lights_and_vehicleinfo|vehiclecontent)\.zmt$/.test(f.path));
    await readAll('Reading vehicles', data, records(tag('CVehicleTypeData'), tag('CVehicleSpecData')), (found) => {
      for (const r of found) {
        if (isType(r, 'CVehicleTypeData')) types.push(r);
        else {
          const game = hashOf(field(r, 'gameName'));
          if (game) items.set(game, [...(items.get(game) ?? []), field(r, 'itemId')]);
        }
      }
    });
    const owned = new Map<string, string[]>();
    if (files) {
      const names = new Set(types.map((r) => nameOf(r, 'modelName').toLowerCase()));
      for (const [stem, paths] of files.byStem) {
        let name = stem;
        while (name && !names.has(name)) name = name.slice(0, Math.max(0, name.lastIndexOf('_')));
        if (name) owned.set(name, [...(owned.get(name) ?? []), ...paths]);
      }
    }
    for (const r of types) {
      const name = nameOf(r, 'modelName');
      const game = field(r, 'gameName');
      const labels = [game, field(r, '_0x27B00DC1'), ...(items.get(hashOf(game)) ?? [])];
      if (!known(name)) source.leaveOut(name);
      else addModel(name, name, labels.map(text).find(Boolean) ?? '', files ? (owned.get(name.toLowerCase()) ?? []).sort() : undefined);
    }
  };

  const peds = async () => {
    const text = await texts();
    const files = await models();
    const kits = new Map(withFiles ? (await source.files(PED_KITS)).map((f) => [f.hash, f]) : []);
    const list = (await source.files(DATA)).find((f) => f.path === `${DATA}/metapeds.zmt`);
    if (!list) throw new Error('The list of peds (metapeds.zmt) is not in packs.rpf.');
    source.progress('Reading peds', 0, 1);
    const found = await source.matches(list, records(tag('CPedModelInfo__InitData')));
    for (const [i, r] of found.entries()) {
      let own: string[] | undefined;
      if (files) {
        source.progress('Reading the outfits of peds', i, found.length);
        const kit = kits.get(fileHash(field(r, 'ModelName64')));
        own = kit ? files.of((await source.matches(kit, DRAWABLE)).map(fileHash)) : [];
      }
      addModel(nameOf(r, 'ModelName64'), nameOf(r, 'Name'), text(field(r, 'DiscoverableName')), own);
    }
  };

  const weaponData = async () => {
    const all = new Map<string, string[]>();
    const kinds = ['CWeaponTypeData', 'CWeaponSpecData', 'CWeaponModTypeData', 'CWeaponElementData', 'CElementProfileData'];
    const data = (await source.files(WEAPON_DATA)).filter((f) => f.path.endsWith('.zmt'));
    await readAll('Reading weapons', data, records(...kinds.map(tag)), (found) => {
      for (const r of found) {
        const kind = kinds.find((k) => isType(r, k))!;
        all.set(kind, [...(all.get(kind) ?? []), r]);
      }
    });
    const get = (kind: string) => all.get(kind) ?? [];
    return {
      types: get('CWeaponTypeData'),
      specs: get('CWeaponSpecData'),
      mods: get('CWeaponModTypeData'),
      assets: new Map(get('CWeaponElementData').map((r) => [hashOf(nameOf(r, 'Name')), fileHash(field(r, 'Asset'))])),
      profiles: new Map(get('CElementProfileData').map((r) => [hashOf(nameOf(r, 'Name')), r])),
    };
  };

  const elementsIn = (profile: string) => [...profile.matchAll(ELEMENT)].map((m) => m[1]);

  const weapons = async () => {
    const text = await texts();
    const files = await models();
    const d = await weaponData();
    const filesOf = (elements: string[], profiles: string[]) => {
      const all = [...elements, ...profiles.flatMap((p) => elementsIn(d.profiles.get(hashOf(p)) ?? ''))];
      return files?.of(all.map((e) => d.assets.get(hashOf(e)) ?? NONE));
    };
    for (const r of d.types) {
      const name = nameOf(r, 'Name');
      const specs = d.specs.filter((s) => hashOf(field(s, 'WeaponType')) === hashOf(name));
      const variants = specs.map((s) => ({ name: field(s, 'Name'), actual: text(field(s, 'Name')), profile: field(s, 'ElementProfile') }));
      const main = variants.find((v) => v.actual && /_default$/i.test(v.name)) ?? variants.find((v) => v.actual);
      const elements = listItems(r, 'Elements');
      const profile = field(r, 'ElementProfile');
      const entry = addWeapon(name, main?.actual ?? '', filesOf(elements, [profile, ...variants.map((v) => v.profile)]));
      if (variants.length < 2) continue;
      entry.Variants = {};
      for (const v of variants) {
        const variant: ModelEntry = { ModelName: known(v.name) ? v.name.toLowerCase() : '', ActualName: v.actual };
        entry.Variants[hex(hashOf(v.name), 8)] = variant;
      }
    }
  };

  const attachments = async () => {
    const text = await texts();
    const files = await models();
    const d = await weaponData();
    const alone = new Map<number, Set<string>>();
    const together = new Map<number, Set<string>>();
    for (const profile of d.profiles.values()) {
      for (const [, option] of profile.matchAll(OPTION)) {
        const condition = option.replace(NOT, '');
        // a part that needs two attachments belongs to neither of them, unless there is nothing better
        const links = AND.test(condition) ? together : alone;
        const asset = d.assets.get(hashOf(elementsIn(option)[0] ?? '')) ?? NONE;
        if (asset === NONE) continue;
        for (const [, mod] of condition.matchAll(MOD)) {
          const key = hashOf(mod);
          if (!links.has(key)) links.set(key, new Set());
          links.get(key)!.add(asset);
        }
      }
    }
    for (const r of d.mods) {
      const name = nameOf(r, 'Name');
      const parts = alone.get(hashOf(name)) ?? together.get(hashOf(name));
      if (parts) addWeapon(name, text(name), files?.of(parts));
    }
  };

  const objects = async () => {
    const files = await models();
    const data = (await source.files(PROPS)).filter((f) => f.path.endsWith('.ztyp'));
    await readAll('Reading objects', data, records('\\w*ArchetypeDef', ...['CBaseArchetypeDef', 'CTimeArchetypeDef', 'CMloArchetypeDef'].map(tag)), (found) => {
      for (const r of found) {
        const assets = ['name64', 'drawableAssetName', 'fragmentAssetName', 'drawableDictionary64'].map((x) => fileHash(field(r, x)));
        addModel(nameOf(r, 'name64'), nameOf(r, 'name'), '', files?.of(assets));
      }
    });
  };

  await { vehicles, peds, weapons, attachments, objects }[group]();
  const sorted = [...out].sort(([a, x], [b, y]) => Number(!x.ModelName) - Number(!y.ModelName) || (x.ModelName < y.ModelName ? -1 : x.ModelName > y.ModelName ? 1 : a < b ? -1 : 1));
  return Object.fromEntries(sorted);
}

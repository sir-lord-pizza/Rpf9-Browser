export interface Namespace {
  kind: number;
  name: string;
}
export interface Name {
  kind: number;
  name: string;
  ns: Namespace | null;
  // parts that the code gives while it runs
  runtimeName: boolean;
  runtimeNs: boolean;
  args: Name[];
}
export interface Method {
  index: number;
  params: Name[];
  returns: Name | null;
  flags: number;
  defaults: Constant[];
  paramNames: string[];
  body: Body | null;
}
export interface Constant {
  kind: number;
  value: string | number | boolean | null | undefined;
}
export interface Trait {
  name: Name;
  kind: number;
  attributes: number;
  slot: number;
  type: Name | null;
  value: Constant | null;
  method: Method | null;
}
export interface Class {
  name: Name;
  base: Name | null;
  flags: number;
  interfaces: Name[];
  init: Method;
  traits: Trait[];
  staticInit: Method;
  staticTraits: Trait[];
}
export interface Body {
  locals: number;
  code: Uint8Array;
  exceptions: number;
  traits: Trait[];
}
export interface Script {
  init: Method;
  traits: Trait[];
}
export interface Abc {
  ints: number[];
  uints: number[];
  doubles: number[];
  strings: string[];
  names: (Name | null)[];
  methods: Method[];
  classes: Class[];
  scripts: Script[];
}

const ANY: Name = { kind: 7, name: '*', ns: null, runtimeName: false, runtimeNs: false, args: [] };

export function readAbc(d: Uint8Array): Abc {
  const view = new DataView(d.buffer, d.byteOffset, d.byteLength);
  let at = 4;
  const u8 = () => view.getUint8(at++);
  const u30 = () => {
    let v = 0;
    for (let shift = 0; shift < 35; shift += 7) {
      const b = u8();
      v += (b & 127) * 2 ** shift;
      if (b < 128) break;
    }
    return v % 2 ** 32;
  };
  const pool = <T>(first: T, read: () => T): T[] => {
    const out = [first];
    for (let n = u30(); n > 1; n--) out.push(read());
    return out;
  };
  const many = <T>(read: (i: number) => T): T[] => {
    const out: T[] = [];
    const n = u30();
    for (let i = 0; i < n; i++) out.push(read(i));
    return out;
  };

  const ints = pool(0, () => u30() | 0);
  const uints = pool(0, () => u30() >>> 0);
  const doubles = pool(NaN, () => {
    at += 8;
    return view.getFloat64(at - 8, true);
  });
  const text = new TextDecoder();
  const strings = pool('', () => {
    const n = u30();
    at += n;
    return text.decode(d.subarray(at - n, at));
  });
  const spaces = pool<Namespace | null>(null, () => ({ kind: u8(), name: strings[u30()] }));
  const sets = pool<(Namespace | null)[]>([], () => many(() => spaces[u30()]));
  const generic: [Name, number, number[]][] = [];
  const names = pool<Name | null>(null, () => {
    const kind = u8();
    const out: Name = { kind, name: '', ns: null, runtimeName: false, runtimeNs: false, args: [] };
    const named = () => {
      const i = u30();
      out.name = i ? strings[i] : '*';
    };
    if (kind === 7 || kind === 13) {
      out.ns = spaces[u30()];
      named();
    } else if (kind === 15 || kind === 16) {
      named();
      out.runtimeNs = true;
    } else if (kind === 17 || kind === 18) out.runtimeName = out.runtimeNs = true;
    else if (kind === 9 || kind === 14) {
      named();
      const set = sets[u30()];
      out.ns = set.length === 1 ? set[0] : null;
    } else if (kind === 27 || kind === 28) {
      u30();
      out.runtimeName = true;
    } else if (kind === 29) generic.push([out, u30(), many(u30)]);
    else throw new Error(`a name of unknown kind ${kind}`);
    return out;
  });
  for (const [out, base, args] of generic) {
    Object.assign(out, { name: names[base]?.name ?? '*', ns: names[base]?.ns ?? null, args: args.map((a) => names[a] ?? ANY) });
  }

  const constant = (index: number, kind: number): Constant => {
    if (kind === 3) return { kind, value: ints[index] };
    if (kind === 4) return { kind, value: uints[index] };
    if (kind === 6) return { kind, value: doubles[index] };
    if (kind === 1) return { kind, value: strings[index] };
    if (kind === 10 || kind === 11) return { kind, value: kind === 11 };
    if (kind === 12) return { kind, value: null };
    if (kind === 0) return { kind, value: undefined };
    return { kind, value: spaces[index]?.name ?? '' };
  };

  const methods = many((index): Method => {
    const n = u30();
    const returns = names[u30()];
    const params = Array.from({ length: n }, () => names[u30()] ?? ANY);
    u30();
    const flags = u8();
    const defaults = flags & 8 ? many(() => constant(u30(), u8())) : [];
    const paramNames = flags & 128 ? params.map(() => strings[u30()]) : [];
    return { index, params, returns, flags, defaults, paramNames, body: null };
  });
  many(() => {
    u30();
    const n = u30();
    for (let i = 0; i < n * 2; i++) u30();
  });

  const traits = () =>
    many((): Trait => {
      const name = names[u30()]!;
      const k = u8();
      const out: Trait = { name, kind: k & 15, attributes: k >> 4, slot: u30(), type: null, value: null, method: null };
      const index = u30();
      if (out.kind === 0 || out.kind === 6) {
        out.type = names[index];
        const v = u30();
        if (v) out.value = constant(v, u8());
      } else if (out.kind !== 4) out.method = methods[index];
      if (out.attributes & 4) many(u30);
      return out;
    });

  const n = u30();
  const classes = Array.from({ length: n }, (): Class => {
    const name = names[u30()]!;
    const base = names[u30()];
    const flags = u8();
    if (flags & 8) u30();
    const interfaces = many(() => names[u30()]!);
    return { name, base, flags, interfaces, init: methods[u30()], traits: traits(), staticInit: methods[0], staticTraits: [] };
  });
  for (const c of classes) {
    c.staticInit = methods[u30()];
    c.staticTraits = traits();
  }
  const scripts = many((): Script => ({ init: methods[u30()], traits: traits() }));
  many(() => {
    const method = methods[u30()];
    u30();
    const locals = u30();
    u30();
    u30();
    const size = u30();
    at += size;
    const code = d.subarray(at - size, at);
    const exceptions = many(() => {
      for (let i = 0; i < 5; i++) u30();
    }).length;
    method.body = { locals, code, exceptions, traits: traits() };
  });
  return { ints, uints, doubles, strings, names, methods, classes, scripts };
}

const table =
  '01 bkpt,02 nop,03 throw,04 getsuper n,05 setsuper n,06 dxns s,07 dxnslate,08 kill u,09 label,0c ifnlt j,0d ifnle j,0e ifngt j,0f ifnge j,10 jump j,11 iftrue j,12 iffalse j,13 ifeq j,14 ifne j,15 iflt j,16 ifle j,17 ifgt j,18 ifge j,19 ifstricteq j,1a ifstrictne j,1b lookupswitch w,1c pushwith,1d popscope,1e nextname,1f hasnext,20 pushnull,21 pushundefined,23 nextvalue,24 pushbyte b,25 pushshort u,26 pushtrue,27 pushfalse,28 pushnan,29 pop,2a dup,2b swap,2c pushstring s,2d pushint i,2e pushuint U,2f pushdouble d,30 pushscope,31 pushnamespace u,32 hasnext2 u u,40 newfunction u,41 call u,42 construct u,43 callmethod u u,44 callstatic u u,45 callsuper n u,46 callproperty n u,47 returnvoid,48 returnvalue,49 constructsuper u,4a constructprop n u,4c callproplex n u,4e callsupervoid n u,4f callpropvoid n u,53 applytype u,55 newobject u,56 newarray u,57 newactivation,58 newclass u,59 getdescendants n,5a newcatch u,5d findpropstrict n,5e findproperty n,5f finddef n,60 getlex n,61 setproperty n,62 getlocal u,63 setlocal u,64 getglobalscope,65 getscopeobject b,66 getproperty n,67 getouterscope u,68 initproperty n,6a deleteproperty n,6c getslot u,6d setslot u,6e getglobalslot u,6f setglobalslot u,70 convert_s,71 esc_xelem,72 esc_xattr,73 convert_i,74 convert_u,75 convert_d,76 convert_b,77 convert_o,78 checkfilter,80 coerce n,81 coerce_b,82 coerce_a,83 coerce_i,84 coerce_d,85 coerce_s,86 astype n,87 astypelate,88 coerce_u,89 coerce_o,90 negate,91 increment,92 inclocal u,93 decrement,94 declocal u,95 typeof,96 not,97 bitnot,a0 add,a1 subtract,a2 multiply,a3 divide,a4 modulo,a5 lshift,a6 rshift,a7 urshift,a8 bitand,a9 bitor,aa bitxor,ab equals,ac strictequals,ad lessthan,ae lessequals,af greaterthan,b0 greaterequals,b1 instanceof,b2 istype n,b3 istypelate,b4 in,c0 increment_i,c1 decrement_i,c2 inclocal_i u,c3 declocal_i u,c4 negate_i,c5 add_i,c6 subtract_i,c7 multiply_i,d0 getlocal0,d1 getlocal1,d2 getlocal2,d3 getlocal3,d4 setlocal0,d5 setlocal1,d6 setlocal2,d7 setlocal3,ef debug b u b u,f0 debugline u,f1 debugfile s,f2 bkptline u';
const OPS = new Map(
  table.split(',').map((x) => {
    const [code, name, ...args] = x.split(' ');
    return [parseInt(code, 16), { name, args }] as const;
  }),
);

export interface Instruction {
  at: number;
  next: number;
  op: string;
  args: number[];
  targets: number[];
}

export function instructions(code: Uint8Array): Instruction[] {
  const out: Instruction[] = [];
  let at = 0;
  const u30 = () => {
    let v = 0;
    for (let shift = 0; shift < 35; shift += 7) {
      const b = code[at++];
      v += (b & 127) * 2 ** shift;
      if (b < 128) break;
    }
    return v;
  };
  const s24 = () => {
    at += 3;
    return ((code[at - 3] | (code[at - 2] << 8) | (code[at - 1] << 16)) << 8) >> 8;
  };
  while (at < code.length) {
    const start = at;
    const info = OPS.get(code[at++]);
    if (!info) throw new Error(`an unknown instruction 0x${code[start].toString(16)}`);
    const args: number[] = [];
    let targets: number[] = [];
    for (const a of info.args) {
      if (a === 'b') args.push((code[at++] << 24) >> 24);
      else if (a === 'j') targets = [s24()].map((x) => x + at);
      else if (a === 'w') {
        const otherwise = start + s24();
        const n = u30() + 1;
        targets = [otherwise, ...Array.from({ length: n }, () => start + s24())];
      } else args.push(u30());
    }
    out.push({ at: start, next: at, op: info.name, args, targets });
  }
  return out;
}

export function listing(abc: Abc, code: Uint8Array): string[] {
  return instructions(code).map((i) => {
    const kinds = OPS.get(code[i.at])!.args.filter((a) => a !== 'j' && a !== 'w');
    const args = i.args.map((v, k) => {
      if (kinds[k] === 'n') return nameText(abc.names[v]);
      if (kinds[k] === 's') return JSON.stringify(abc.strings[v]);
      if (kinds[k] === 'i') return String(abc.ints[v]);
      if (kinds[k] === 'U') return String(abc.uints[v]);
      if (kinds[k] === 'd') return String(abc.doubles[v]);
      return String(v);
    });
    const to = i.targets.map((t) => t.toString(16).padStart(4, '0'));
    return `${i.at.toString(16).padStart(4, '0')}  ${i.op.padEnd(15)} ${[...args, ...to].join(', ')}`.trimEnd();
  });
}

export function nameText(n: Name | null): string {
  if (!n) return '*';
  const own = n.runtimeName ? '[given by the code]' : n.name;
  return own + (n.args.length ? `.<${n.args.map(nameText).join(', ')}>` : '');
}

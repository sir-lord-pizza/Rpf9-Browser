import { instructions, listing, nameText, type Abc, type Class, type Constant, type Instruction, type Method, type Name, type Trait } from './abc';

type Expr =
  | { t: 'text'; s: string }
  | { t: 'num'; v: number }
  | { t: 'local'; i: number }
  | { t: 'temp'; i: number }
  // the object that a name was found on: a bare name in the code
  | { t: 'scope' }
  | { t: 'super' }
  | { t: 'un'; op: string; e: Expr }
  | { t: 'bin'; op: string; a: Expr; b: Expr }
  | { t: 'cond'; c: Expr; a: Expr; b: Expr }
  | { t: 'get'; o: Expr; n: string }
  | { t: 'at'; o: Expr; e: Expr }
  | { t: 'call'; f: Expr; args: Expr[] }
  | { t: 'new'; f: Expr; args: Expr[] }
  | { t: 'list'; items: Expr[]; of?: string }
  | { t: 'object'; pairs: [Expr, Expr][] }
  | { t: 'set'; op: string; to: Expr; e: Expr }
  | { t: 'step'; op: '++' | '--'; to: Expr; after: boolean }
  | { t: 'to'; type: string; e: Expr }
  | { t: 'more'; o: number; i: number }
  | { t: 'next'; what: 'name' | 'value'; o: Expr; i: Expr };

type Jump = { s: 'jump'; to: string };
type Stmt =
  | { s: 'do'; e: Expr }
  | { s: 'set'; to: Expr; e: Expr }
  | { s: 'return'; e: Expr | null }
  | { s: 'throw'; e: Expr }
  | Jump
  | { s: 'if'; c: Expr; a: Stmt[]; b: Stmt[] }
  | { s: 'block'; id: string; body: Stmt[] }
  | { s: 'loop'; id: string; kind: 'while' | 'do'; c: Expr | null; first?: Stmt; last?: Stmt; body: Stmt[] }
  | { s: 'each'; id: string; value: boolean; to: Expr; o: Expr; body: Stmt[] }
  | { s: 'switch'; id: string; e: Expr; cases: { id: string; tests: Expr[]; otherwise: boolean; body: Stmt[] }[] };

type End =
  | { k: 'go'; to: number }
  | { k: 'if'; c: Expr; yes: number; no: number }
  | { k: 'switch'; e: Expr; targets: number[] }
  | { k: 'end' };

interface Block {
  at: number;
  code: Instruction[];
  stmts: Stmt[];
  end: End;
  out: Expr[];
}

const BINARY: Record<string, string> = {
  add: '+', subtract: '-', multiply: '*', divide: '/', modulo: '%', lshift: '<<', rshift: '>>', urshift: '>>>', bitand: '&', bitor: '|', bitxor: '^', equals: '==', strictequals: '===',
  lessthan: '<', lessequals: '<=', greaterthan: '>', greaterequals: '>=', instanceof: 'instanceof', istypelate: 'is', astypelate: 'as', in: 'in', add_i: '+', subtract_i: '-', multiply_i: '*',
};
// the ones with ! jump when the comparison does not hold, which is not the same as the opposite one when a value is not a number
const BRANCH: Record<string, string> = {
  ifnlt: '!<', ifnle: '!<=', ifngt: '!>', ifnge: '!>=', ifeq: '==', ifne: '!=', iflt: '<', ifle: '<=', ifgt: '>', ifge: '>=', ifstricteq: '===', ifstrictne: '!==',
};
const LEVEL: Record<string, number> = {
  '||': 3, '&&': 4, '|': 5, '^': 6, '&': 7, '==': 8, '!=': 8, '===': 8, '!==': 8, '<': 9, '<=': 9, '>': 9, '>=': 9, in: 9, instanceof: 9, is: 9, as: 9, '<<': 10, '>>': 10, '>>>': 10, '+': 11, '-': 11, '*': 12, '/': 12, '%': 12,
};
const OPPOSITE: Record<string, string> = { '==': '!=', '!=': '==', '===': '!==', '!==': '===' };
const NATIVE: Record<string, string> = { convert_i: 'int', coerce_i: 'int', convert_u: 'uint', coerce_u: 'uint', convert_d: 'Number', coerce_d: 'Number', convert_s: 'String', coerce_s: 'String', convert_b: 'Boolean', coerce_b: 'Boolean', convert_o: 'Object', coerce_o: 'Object' };

const TRUE: Expr = { t: 'text', s: 'true' };
const FALSE: Expr = { t: 'text', s: 'false' };
const THIS: Expr = { t: 'local', i: 0 };
const text = (s: string): Expr => ({ t: 'text', s });

function children(e: Expr): Expr[] {
  switch (e.t) {
    case 'un':
    case 'to':
      return [e.e];
    case 'bin':
      return [e.a, e.b];
    case 'cond':
      return [e.c, e.a, e.b];
    case 'get':
      return [e.o];
    case 'at':
      return [e.o, e.e];
    case 'call':
    case 'new':
      return [e.f, ...e.args];
    case 'list':
      return e.items;
    case 'object':
      return e.pairs.flat();
    case 'set':
      return [e.to, e.e];
    case 'step':
      return [e.to];
    case 'next':
      return [e.o, e.i];
    default:
      return [];
  }
}

function map(e: Expr, f: (e: Expr) => Expr): Expr {
  const m = (x: Expr) => map(x, f);
  switch (e.t) {
    case 'un':
    case 'to':
      return f({ ...e, e: m(e.e) });
    case 'bin':
      return f({ ...e, a: m(e.a), b: m(e.b) });
    case 'cond':
      return f({ ...e, c: m(e.c), a: m(e.a), b: m(e.b) });
    case 'get':
      return f({ ...e, o: m(e.o) });
    case 'at':
      return f({ ...e, o: m(e.o), e: m(e.e) });
    case 'call':
    case 'new':
      return f({ ...e, f: m(e.f), args: e.args.map(m) });
    case 'list':
      return f({ ...e, items: e.items.map(m) });
    case 'object':
      return f({ ...e, pairs: e.pairs.map(([a, b]) => [m(a), m(b)] as [Expr, Expr]) });
    case 'set':
      return f({ ...e, to: m(e.to), e: m(e.e) });
    case 'step':
      return f({ ...e, to: m(e.to) });
    case 'next':
      return f({ ...e, o: m(e.o), i: m(e.i) });
    default:
      return f(e);
  }
}

const some = (e: Expr, test: (e: Expr) => boolean): boolean => test(e) || children(e).some((c) => some(c, test));
const same = (a: Expr, b: Expr): boolean => a === b || JSON.stringify(a) === JSON.stringify(b);
const acts = (e: Expr) => some(e, (x) => x.t === 'call' || x.t === 'new' || x.t === 'set' || x.t === 'step' || x.t === 'more');
const makes = (e: Expr) => some(e, (x) => x.t === 'list' || x.t === 'object');
const reads = (e: Expr) => some(e, (x) => (x.t === 'get' && x.o.t !== 'super') || x.t === 'at' || x.t === 'next');
const usesLocal = (e: Expr, i: number) => some(e, (x) => x.t === 'local' && x.i === i);

function not(e: Expr): Expr {
  if (e.t === 'un' && e.op === '!') return e.e;
  if (e.t === 'bin' && OPPOSITE[e.op]) return { ...e, op: OPPOSITE[e.op] };
  if (e === TRUE) return FALSE;
  if (e === FALSE) return TRUE;
  return { t: 'un', op: '!', e };
}

function truth(e: Expr): Expr {
  if (e.t === 'to' && e.type === 'Boolean') return truth(e.e);
  if (e.t === 'un' && e.op === '!') return not(truth(e.e));
  if (e.t === 'bin' && (e.op === '&&' || e.op === '||')) return { ...e, a: truth(e.a), b: truth(e.b) };
  if (e.t === 'cond') {
    if (same(e.a, TRUE) && same(e.b, FALSE)) return truth(e.c);
    if (same(e.a, FALSE) && same(e.b, TRUE)) return not(truth(e.c));
  }
  return e;
}

const isBoolean = (e: Expr): boolean =>
  (e.t === 'text' && (e.s === 'true' || e.s === 'false')) || (e.t === 'to' && e.type === 'Boolean') || (e.t === 'un' && e.op === '!') ||
  (e.t === 'bin' && (LEVEL[e.op] === 8 || LEVEL[e.op] === 9) && e.op !== 'as') || (e.t === 'bin' && LEVEL[e.op] < 5 && isBoolean(e.a) && isBoolean(e.b));

// a value that goes into a place with a type needs no conversion in the text
function plain(e: Expr): Expr {
  if (e.t !== 'to') return e;
  return e.type === 'Boolean' ? truth(e.e) : plain(e.e);
}

class Code {
  temps = 0;
  types = new Map<number, string>();
  private seen = new Map<number, Set<string>>();
  used = new Set<string>();
  private abc: Abc;
  private blocks = new Map<number, Block>();
  private order: Block[] = [];
  private rank = new Map<number, number>();
  private idom = new Map<number, number>();
  private kids = new Map<number, number[]>();
  private before = new Map<number, number[]>();
  private loops = new Map<number, Set<number>>();
  private holds = new Map<string, Set<string>>();

  constructor(
    private file: Decompiler,
    private method: Method,
    private inScript = false,
  ) {
    this.abc = file.abc;
  }

  run(): Stmt[] {
    const body = this.method.body!;
    if (body.exceptions) throw new Error('it uses try and catch, which this page cannot turn into code yet');
    this.split(instructions(body.code));
    this.sort();
    for (const b of this.order) this.execute(b);
    this.joinTests();
    this.sort();
    this.dominators();
    const all = this.tree(this.order[0].at, new Set());
    const out = this.polish(all);
    this.findTypes(out);
    return out;
  }

  private split(all: Instruction[]) {
    const starts = new Set<number>([0]);
    for (const i of all) {
      for (const t of i.targets) starts.add(t);
      if (i.targets.length || /^(return|throw)/.test(i.op)) starts.add(i.next);
    }
    let block: Block | null = null;
    for (const i of all) {
      if (starts.has(i.at)) {
        block = { at: i.at, code: [], stmts: [], end: { k: 'go', to: i.next }, out: [] };
        this.blocks.set(i.at, block);
      }
      block!.code.push(i);
      const [to, ...rest] = i.targets;
      if (block!.end.k === 'go') block!.end.to = i.next;
      if (i.op === 'jump') block!.end = { k: 'go', to };
      else if (i.op === 'lookupswitch') block!.end = { k: 'switch', e: TRUE, targets: [...rest, to] };
      else if (i.targets.length) block!.end = { k: 'if', c: TRUE, yes: to, no: i.next };
      else if (/^(returnv|throw)/.test(i.op)) block!.end = { k: 'end' };
    }
  }

  private after(b: Block): number[] {
    const e = b.end;
    if (e.k === 'go') return [e.to];
    if (e.k === 'if') return [...new Set([e.yes, e.no])];
    return e.k === 'switch' ? [...new Set(e.targets)] : [];
  }

  private sort() {
    const seen = new Set<number>();
    const out: Block[] = [];
    const visit = (first: number) => {
      const stack: [number, number[]][] = [];
      const enter = (at: number) => {
        const b = this.blocks.get(at);
        if (!b) throw new Error('a jump goes to a place outside the code');
        seen.add(at);
        stack.push([at, this.after(b)]);
      };
      enter(first);
      while (stack.length) {
        const [at, todo] = stack[stack.length - 1];
        const next = todo.shift();
        if (next === undefined) {
          out.push(this.blocks.get(at)!);
          stack.pop();
        } else if (!seen.has(next)) enter(next);
      }
    };
    visit(0);
    this.order = out.reverse();
    this.rank = new Map(this.order.map((b, i) => [b.at, i]));
    this.before = new Map(this.order.map((b) => [b.at, []]));
    for (const b of this.order) for (const t of this.after(b)) this.before.get(t)!.push(b.at);
  }

  private stackInto(b: Block): Expr[] {
    const from = this.before.get(b.at)!.map((at) => this.blocks.get(at)!);
    if (!from.length) return [];
    const ready = from.filter((p) => this.rank.get(p.at)! < this.rank.get(b.at)!);
    const depth = ready[0].out.length;
    if (ready.length < from.length && depth) throw new Error('a loop starts in the middle of a calculation');
    if (ready.some((p) => p.out.length !== depth)) throw new Error('two paths leave a different number of values');
    if (from.length === 1) return [...ready[0].out];
    return ready[0].out.map((first, i) => {
      if (ready.every((p) => p.out[i] === first)) return first;
      const temp: Expr = { t: 'temp', i: this.temps++ };
      for (const p of ready) {
        const value = p.out[i];
        p.stmts.push({ s: 'set', to: temp, e: value });
        if (p.end.k === 'if') p.end.c = map(p.end.c, (x) => x);
        if (p.end.k === 'if' && this.tests.get(p) === value) p.end.c = temp;
        if (p.end.k === 'if' && this.nots.has(p) && this.tests.get(p) === value) p.end.c = not(temp);
      }
      return temp;
    });
  }

  // what a block tests, to see that it is the same value that it leaves for the next one
  private tests = new Map<Block, Expr>();
  private nots = new Set<Block>();
  private doubles = new WeakSet<object>();

  private execute(b: Block) {
    const abc = this.abc;
    const st = this.stackInto(b);
    const pop = (): Expr => {
      const e = st.pop();
      if (!e) throw new Error('a value is missing');
      return e;
    };
    const take = (n: number): Expr[] => {
      if (st.length < n) throw new Error('a value is missing');
      return n ? st.splice(st.length - n) : [];
    };
    const spill = (needs: (e: Expr) => boolean) => {
      const last = st.reduce((k, e, i) => (needs(e) ? i : k), -1);
      for (let i = 0; i <= last; i++) {
        const e = st[i];
        if (e.t === 'temp' || !(acts(e) || needs(e))) continue;
        const temp: Expr = { t: 'temp', i: this.temps++ };
        b.stmts.push({ s: 'set', to: temp, e });
        for (let k = i; k < st.length; k++) if (st[k] === e) st[k] = temp;
      }
    };
    const act = (s: Stmt) => {
      spill((e) => acts(e) || reads(e));
      b.stmts.push(s);
    };
    const target = (name: Name): Expr => {
      let key: Expr | null = null;
      if (name.runtimeName) key = pop();
      if (name.runtimeNs && (name.kind === 15 || name.kind === 16 || name.kind === 17 || name.kind === 18)) pop();
      const o = pop();
      if (key) return { t: 'at', o, e: key };
      return this.member(o, name);
    };
    const assign = (to: Expr, value: Expr) => {
      const e = value;
      const top = st[st.length - 1];
      // a copy that stays behind means that the assignment is itself a value
      if (top && top === e && this.doubles.has(e)) {
        st.pop();
        if (!acts(to)) spill((x) => acts(x));
        st.push({ t: 'set', op: '=', to, e: this.kept(to, e) });
        return;
      }
      const stepped = plain(e);
      if (top && stepped.t === 'bin' && (stepped.op === '+' || stepped.op === '-') && stepped.b.t === 'num' && stepped.b.v === 1 && same(plain(stepped.a), to) && plain(stepped.a) === plain(top)) {
        st.pop();
        st.push({ t: 'step', op: stepped.op === '+' ? '++' : '--', to, after: true });
        return;
      }
      if (to.t === 'local') spill((x) => usesLocal(x, to.i));
      else spill((x) => acts(x) || some(x, (y) => y.t === 'next' || (to.t === 'get' ? y.t === 'get' && y.n === to.n : y.t === 'at')));
      b.stmts.push({ s: 'set', to, e: this.kept(to, e) });
    };
    const setLocal = (i: number) => {
      const e = pop();
      assign({ t: 'local', i }, e);
    };
    const step = (i: number, op: '++' | '--') => {
      const local: Expr = { t: 'local', i };
      if (st.length && same(st[st.length - 1], local)) {
        st.pop();
        st.push({ t: 'step', op, to: local, after: true });
        return;
      }
      spill((x) => usesLocal(x, i));
      b.stmts.push({ s: 'do', e: { t: 'step', op, to: local, after: true } });
    };

    b.code.forEach((ins, index) => {
      const { op, args } = ins;
      const [u, n2] = args;
      const name = () => abc.names[u]!;
      if (BRANCH[op]) {
        const [a, c] = take(2);
        const cmp = BRANCH[op];
        const test: Expr = { t: 'bin', op: cmp[0] === '!' && cmp[1] !== '=' ? cmp.slice(1) : cmp, a, b: c };
        if (b.end.k !== 'if') return;
        b.end.c = test;
        if (cmp[0] === '!' && cmp[1] !== '=') [b.end.yes, b.end.no] = [b.end.no, b.end.yes];
        return;
      }
      if (BINARY[op]) {
        const [a, c] = take(2);
        st.push({ t: 'bin', op: BINARY[op], a, b: c });
        return;
      }
      if (NATIVE[op]) {
        const e = pop();
        const type = NATIVE[op];
        const done = (e.t === 'to' && e.type === type) || (type === 'Boolean' && isBoolean(e)) || (type === 'String' && e.t === 'text' && e.s[0] === '"') || (type === 'int' && e.t === 'num' && Number.isInteger(e.v) && Math.abs(e.v) < 2 ** 31);
        const out: Expr = done && !this.keepsType(b, index) ? e : { t: 'to', type, e };
        if (this.doubles.has(e)) this.doubles.add(out);
        st.push(out);
        return;
      }
      switch (op) {
        case 'nop':
        case 'label':
        case 'jump':
        case 'kill':
        case 'debug':
        case 'debugline':
        case 'debugfile':
        case 'bkpt':
        case 'bkptline':
        case 'coerce_a':
        case 'checkfilter':
          break;
        case 'pushscope':
          if (pop().t !== 'local') break;
          break;
        case 'popscope':
          break;
        case 'throw':
          b.stmts.push({ s: 'throw', e: pop() });
          break;
        case 'returnvoid':
          b.stmts.push({ s: 'return', e: null });
          break;
        case 'returnvalue':
          b.stmts.push({ s: 'return', e: plain(pop()) });
          break;
        case 'iftrue':
        case 'iffalse':
          if (b.end.k === 'if') {
            const e = pop();
            this.tests.set(b, e);
            b.end.c = e;
            if (op === 'iffalse') [b.end.yes, b.end.no] = [b.end.no, b.end.yes];
          }
          break;
        case 'lookupswitch':
          if (b.end.k === 'switch') b.end.e = pop();
          break;
        case 'pushnull':
          st.push(text('null'));
          break;
        case 'pushundefined':
          st.push(text('undefined'));
          break;
        case 'pushtrue':
          st.push(TRUE);
          break;
        case 'pushfalse':
          st.push(FALSE);
          break;
        case 'pushnan':
          st.push(text('NaN'));
          break;
        case 'pushbyte':
          st.push({ t: 'num', v: u });
          break;
        case 'pushshort':
          st.push({ t: 'num', v: (u << 16) >> 16 });
          break;
        case 'pushint':
          st.push({ t: 'num', v: abc.ints[u] });
          break;
        case 'pushuint':
          st.push({ t: 'num', v: abc.uints[u] });
          break;
        case 'pushdouble':
          st.push({ t: 'num', v: abc.doubles[u] });
          break;
        case 'pushstring':
          st.push(text(JSON.stringify(abc.strings[u])));
          break;
        case 'pop': {
          const e = pop();
          if (st.includes(e) || this.doubles.has(e) || !acts(e)) break;
          act({ s: 'do', e });
          break;
        }
        case 'dup': {
          let e = pop();
          const next = b.code.slice(index + 1).find((x) => !NATIVE[x.op] && !x.op.startsWith('coerce'))?.op ?? '';
          if ((acts(e) || makes(e)) && !/^(setlocal|iftrue|iffalse)/.test(next)) {
            const temp: Expr = { t: 'temp', i: this.temps++ };
            st.push(e);
            spill((x) => x === e);
            if (st[st.length - 1] === e) {
              b.stmts.push({ s: 'set', to: temp, e });
              st[st.length - 1] = temp;
            }
            e = pop();
          }
          const copy = e.t === 'local' || e.t === 'temp' ? e : { ...e };
          if (typeof copy === 'object' && copy !== e) this.doubles.add(copy);
          st.push(copy, copy);
          break;
        }
        case 'swap': {
          const [a, c] = take(2);
          if (acts(a) && acts(c)) throw new Error('it swaps two values that both do something');
          st.push(c, a);
          break;
        }
        case 'getlocal':
          st.push({ t: 'local', i: u });
          break;
        case 'setlocal':
          setLocal(u);
          break;
        case 'inclocal':
        case 'inclocal_i':
          step(u, '++');
          break;
        case 'declocal':
        case 'declocal_i':
          step(u, '--');
          break;
        case 'increment':
        case 'increment_i':
          st.push({ t: 'bin', op: '+', a: pop(), b: { t: 'num', v: 1 } });
          break;
        case 'decrement':
        case 'decrement_i':
          st.push({ t: 'bin', op: '-', a: pop(), b: { t: 'num', v: 1 } });
          break;
        case 'negate':
        case 'negate_i':
          st.push({ t: 'un', op: '-', e: pop() });
          break;
        case 'bitnot':
          st.push({ t: 'un', op: '~', e: pop() });
          break;
        case 'typeof':
          st.push({ t: 'un', op: 'typeof ', e: pop() });
          break;
        case 'not':
          st.push(not(truth(pop())));
          break;
        case 'coerce': {
          const e = pop();
          const out: Expr = { t: 'to', type: this.type(name()), e };
          if (this.doubles.has(e)) this.doubles.add(out);
          st.push(out);
          break;
        }
        case 'astype':
        case 'istype':
          st.push({ t: 'bin', op: op.slice(0, 2), a: pop(), b: text(this.type(name())) });
          break;
        case 'getscopeobject':
        case 'getglobalscope':
        case 'getouterscope':
          st.push({ t: 'scope' });
          break;
        case 'findpropstrict':
        case 'findproperty':
        case 'finddef':
          if (name().runtimeName) pop();
          st.push({ t: 'scope' });
          break;
        case 'getlex':
          st.push(text(this.type(name())));
          break;
        case 'getproperty':
          st.push(target(name()));
          break;
        case 'getsuper':
          pop();
          st.push({ t: 'get', o: { t: 'super' }, n: name().name });
          break;
        case 'setproperty':
        case 'initproperty': {
          const e = pop();
          assign(target(name()), e);
          break;
        }
        case 'setsuper': {
          const e = pop();
          pop();
          act({ s: 'set', to: { t: 'get', o: { t: 'super' }, n: name().name }, e: plain(e) });
          break;
        }
        case 'deleteproperty':
          st.push({ t: 'call', f: text('delete'), args: [target(name())] });
          break;
        case 'getslot':
          st.push({ t: 'get', o: pop(), n: `slot${u}` });
          break;
        case 'setslot': {
          const e = pop();
          assign({ t: 'get', o: pop(), n: `slot${u}` }, e);
          break;
        }
        case 'callproperty':
        case 'callproplex':
        case 'callpropvoid':
        case 'constructprop': {
          const given = take(n2).map((e) => this.argument(e));
          const f = target(name());
          const e: Expr = { t: op === 'constructprop' ? 'new' : 'call', f, args: given };
          if (op === 'callpropvoid') act({ s: 'do', e });
          else st.push(e);
          break;
        }
        case 'callsuper':
        case 'callsupervoid': {
          const given = take(n2).map((e) => this.argument(e));
          pop();
          const e: Expr = { t: 'call', f: { t: 'get', o: { t: 'super' }, n: name().name }, args: given };
          if (op === 'callsupervoid') act({ s: 'do', e });
          else st.push(e);
          break;
        }
        case 'constructsuper': {
          const given = take(u).map((e) => this.argument(e));
          pop();
          act({ s: 'do', e: { t: 'call', f: { t: 'super' }, args: given } });
          break;
        }
        case 'call': {
          const given = take(u).map((e) => this.argument(e));
          pop();
          st.push({ t: 'call', f: pop(), args: given });
          break;
        }
        case 'construct': {
          const given = take(u).map((e) => this.argument(e));
          st.push({ t: 'new', f: pop(), args: given });
          break;
        }
        case 'applytype': {
          const types = take(u);
          const base = this.print(pop(), 20);
          st.push(text(`${base}.<${types.map((e) => (e.t === 'text' && e.s === 'null' ? '*' : this.print(e, 0))).join(', ')}>`));
          break;
        }
        case 'newarray':
          st.push({ t: 'list', items: take(u).map((e) => this.argument(e)) });
          break;
        case 'newobject': {
          const all = take(u * 2);
          st.push({ t: 'object', pairs: Array.from({ length: u }, (_, i) => [all[i * 2], this.argument(all[i * 2 + 1])] as [Expr, Expr]) });
          break;
        }
        case 'newclass':
          pop();
          st.push(text(this.type(abc.classes[u].name)));
          break;
        case 'hasnext2':
          st.push({ t: 'more', o: u, i: n2 });
          break;
        case 'nextname':
        case 'nextvalue': {
          const [o, i] = take(2);
          st.push({ t: 'next', what: op === 'nextname' ? 'name' : 'value', o, i });
          break;
        }
        default: {
          const short = /^(get|set)local(\d)$/.exec(op);
          if (!short) throw new Error(`it uses the instruction ${op}, which this page does not know yet`);
          if (short[1] === 'get') st.push({ t: 'local', i: Number(short[2]) });
          else setLocal(Number(short[2]));
        }
      }
    });
    b.out = st;
  }

  // a number that goes to a local right after says which type the local has
  private keepsType(b: Block, index: number) {
    return /^setlocal/.test(b.code[index + 1]?.op ?? '');
  }

  private kept(to: Expr, e: Expr): Expr {
    if (to.t === 'local') return e;
    return to.t === 'at' && e.t === 'to' && e.type !== 'Boolean' && e.e.t !== 'num' ? e : plain(e);
  }

  private argument(e: Expr): Expr {
    if (e.t === 'to' && (e.type === 'Boolean' || !Object.values(NATIVE).includes(e.type))) return plain(e);
    return e;
  }

  private type(n: Name | null): string {
    if (!n) return '*';
    if (n.ns?.name && n.ns.kind === 22) this.used.add(`${n.ns.name}.${n.name}`);
    for (const a of n.args) this.type(a);
    return nameText(n);
  }

  private member(o: Expr, n: Name): Expr {
    if (n.ns?.name && n.ns.kind === 22 && o.t === 'scope') this.used.add(`${n.ns.name}.${n.name}`);
    return { t: 'get', o, n: nameText(n) };
  }

  // a && b is two tests that share a way out
  private joinTests() {
    for (let again = true; again; ) {
      again = false;
      this.sort();
      for (const b of this.order) {
        if (b.end.k !== 'if') continue;
        const x = b.end;
        if (x.yes === x.no) continue;
        for (const side of ['yes', 'no'] as const) {
          const next = this.blocks.get(x[side])!;
          if (next === b || next.end.k !== 'if' || next.stmts.length || this.before.get(next.at)!.length !== 1) continue;
          const y = next.end;
          const other = side === 'yes' ? x.no : x.yes;
          if (side === 'yes' && y.no === other) b.end = { k: 'if', c: { t: 'bin', op: '&&', a: x.c, b: y.c }, yes: y.yes, no: other };
          else if (side === 'yes' && y.yes === other) b.end = { k: 'if', c: { t: 'bin', op: '||', a: not(truth(x.c)), b: y.c }, yes: other, no: y.no };
          else if (side === 'no' && y.yes === other) b.end = { k: 'if', c: { t: 'bin', op: '||', a: x.c, b: y.c }, yes: other, no: y.no };
          else if (side === 'no' && y.no === other) b.end = { k: 'if', c: { t: 'bin', op: '&&', a: not(truth(x.c)), b: y.c }, yes: y.yes, no: other };
          else continue;
          again = true;
          break;
        }
        if (again) break;
      }
    }
  }

  private dominators() {
    const { order, rank, idom } = this;
    const at = (a: number, b: number) => {
      while (a !== b) {
        while (rank.get(a)! > rank.get(b)!) a = idom.get(a)!;
        while (rank.get(b)! > rank.get(a)!) b = idom.get(b)!;
      }
      return a;
    };
    idom.set(order[0].at, order[0].at);
    for (let changed = true; changed; ) {
      changed = false;
      for (const b of order.slice(1)) {
        const known = this.before.get(b.at)!.filter((p) => idom.has(p));
        const best = known.reduce((a, c) => at(a, c));
        if (idom.get(b.at) !== best) {
          idom.set(b.at, best);
          changed = true;
        }
      }
    }
    const over = (a: number, b: number) => {
      for (let x = b; ; x = idom.get(x)!) {
        if (x === a) return true;
        if (x === order[0].at) return false;
      }
    };
    for (const b of order) {
      for (const t of this.after(b)) {
        if (rank.get(t)! > rank.get(b.at)!) continue;
        if (!over(t, b.at)) throw new Error('its jumps cannot be written as normal code');
        const inside = this.loops.get(t) ?? new Set([t]);
        const todo = [b.at];
        while (todo.length) {
          const x = todo.pop()!;
          if (inside.has(x)) continue;
          inside.add(x);
          todo.push(...this.before.get(x)!);
        }
        this.loops.set(t, inside);
      }
    }
    for (const b of order.slice(1)) {
      const up = idom.get(b.at)!;
      this.kids.set(up, [...(this.kids.get(up) ?? []), b.at]);
    }
    this.placeExits();
  }

  private exits = new Map<number, number[]>();
  private moved = new Set<number>();

  // code after a loop belongs behind it, also when only one path leads there
  private placeExits() {
    for (const [head, inside] of this.loops) {
      const out: number[] = [];
      for (const x of inside) for (const k of this.kids.get(x) ?? []) if (!inside.has(k)) out.push(k);
      const ends = (at: number) => this.blocks.get(at)!.end.k === 'end' && this.before.get(at)!.length === 1;
      const main = out.filter((k) => !ends(k));
      const first = out.filter((k) => ends(k)).sort((a, b) => Number(this.idom.get(b) === head) - Number(this.idom.get(a) === head) || this.rank.get(b)! - this.rank.get(a)!)[0];
      if (!main.length && first !== undefined) main.push(first);
      for (const k of main) {
        const outer = [...this.loops].filter(([h, s]) => s.has(this.idom.get(k)!) && !s.has(k) && h !== head && this.rank.get(h)! < this.rank.get(head)!);
        if (outer.length) continue;
        this.moved.add(k);
        this.exits.set(head, [...(this.exits.get(head) ?? []), k]);
      }
    }
  }

  private isMerge(at: number) {
    const rank = this.rank.get(at)!;
    return this.before.get(at)!.filter((p) => this.rank.get(p)! < rank).length > 1;
  }

  private tree(at: number, cases: Set<number>): Stmt[] {
    const b = this.blocks.get(at)!;
    const byRank = (a: number, c: number) => this.rank.get(a)! - this.rank.get(c)!;
    let later = (this.kids.get(at) ?? []).filter((k) => this.isMerge(k) && !this.moved.has(k));
    const isLoop = this.loops.has(at);

    let own: () => Stmt[];
    if (b.end.k === 'switch') {
      const { e, targets } = b.end;
      const otherwise = targets[targets.length - 1];
      const kids = new Set(this.kids.get(at) ?? []);
      let inside = [...new Set(targets)].filter((t) => kids.has(t) && !this.moved.has(t));
      const behind = later.filter((k) => !inside.includes(k));
      if (!behind.length && later.includes(otherwise) && targets.slice(0, -1).some((t) => t !== otherwise)) inside = inside.filter((t) => t !== otherwise);
      inside.sort((a, c) => a - c);
      later = later.filter((k) => !inside.includes(k));
      own = () => {
        const id = `s${at}`;
        const far = [...new Set(targets)].filter((t) => !inside.includes(t));
        const list = [...inside, ...far].map((t) => ({
          id: `c${t}`,
          tests: targets.slice(0, -1).flatMap((x, i): Expr[] => (x === t ? [{ t: 'num', v: i }] : [])),
          otherwise: t === otherwise,
          body: inside.includes(t) ? this.tree(t, new Set(inside)) : this.go(at, t, cases),
        }));
        return [...b.stmts, { s: 'switch', id, e, cases: list }];
      };
    } else
      own = () => {
        const x = b.end;
        if (x.k === 'if') return [...b.stmts, { s: 'if', c: truth(x.c), a: this.go(at, x.yes, cases), b: this.go(at, x.no, cases) }];
        return x.k === 'go' ? [...b.stmts, ...this.go(at, x.to, cases)] : b.stmts;
      };

    const wrap = (inner: () => Stmt[], after: number[]): Stmt[] => {
      let out = inner();
      for (const k of after.sort(byRank)) out = [{ s: 'block', id: `b${k}`, body: out }, ...this.tree(k, cases)];
      return out;
    };
    if (!isLoop) return wrap(own, later);
    return wrap(() => [{ s: 'loop', id: `l${at}`, kind: 'while', c: null, body: wrap(own, later) }], [...(this.exits.get(at) ?? [])]);
  }

  private go(from: number, to: number, cases: Set<number>): Stmt[] {
    if (this.rank.get(to)! <= this.rank.get(from)!) return [{ s: 'jump', to: `l${to}` }];
    if (cases.has(to)) return [{ s: 'jump', to: `c${to}` }];
    if (this.isMerge(to) || this.moved.has(to)) return [{ s: 'jump', to: `b${to}` }];
    return this.tree(to, cases);
  }

  // --- from here on the code is only made nicer

  // a local only shows a type when everything that goes into it has that type
  private findTypes(list: Stmt[]) {
    const add = (i: number, e: Expr) => {
      const set = this.seen.get(i) ?? new Set<string>();
      this.seen.set(i, set);
      if (e.t === 'to') set.add(e.type);
      else if (!(e.t === 'num' || (e.t === 'text' && /^(null|undefined|NaN|true|false)$/.test(e.s)) || (e.t === 'bin' && LEVEL[e.op] >= 5 && usesLocal(e, i)))) set.add('?');
    };
    const inExpr = (e: Expr) => {
      if (e.t === 'set' && e.to.t === 'local') add(e.to.i, e.e);
      children(e).forEach(inExpr);
    };
    const look = (s: Stmt): Stmt => {
      if (s.s === 'set' && s.to.t === 'local') add(s.to.i, s.e);
      if (s.s === 'each' && s.to.t === 'local') add(s.to.i, this.eachTypes.has(s.id) ? { t: 'to', type: this.eachTypes.get(s.id)!, e: TRUE } : TRUE);
      if (s.s === 'loop') [s.first, s.last].forEach((x) => x && look(x));
      if ('e' in s && s.e) inExpr(s.e);
      if ('c' in s && s.c) inExpr(s.c);
      if (s.s === 'if') [...s.a, ...s.b].forEach(look);
      else if (s.s === 'switch') s.cases.forEach((c) => c.body.forEach(look));
      else if ('body' in s) s.body.forEach(look);
      return s;
    };
    list.forEach(look);
    for (const [i, types] of this.seen) {
      const [type] = types;
      if (types.size === 1 && type !== '?') this.types.set(i, type);
    }
  }
  private eachTypes = new Map<string, string>();

  private polish(all: Stmt[]): Stmt[] {
    let list = all;
    for (let i = 0; i < 40; i++) {
      const was = JSON.stringify(list);
      list = this.tails(list, new Set(['return']));
      list = this.shapes(list);
      list = this.inline(list);
      list = this.aliases(this.copies(list), () => true);
      if (JSON.stringify(list) === was) break;
    }
    return list;
  }

  // leaves out jumps to where the code goes anyway
  private tails(list: Stmt[], next: Set<string>): Stmt[] {
    const out: Stmt[] = [];
    for (let i = 0; i < list.length; i++) {
      const s = list[i];
      let here = next;
      if (i < list.length - 1) {
        here = new Set();
        const n = list[i + 1];
        if (n.s === 'jump') here.add(n.to);
        if (n.s === 'return' && !n.e) here.add('return');
      }
      if (s.s === 'jump') {
        if (!next.has(s.to)) out.push(s);
        else if (!out.length && !list.length) out.push(s);
        break;
      }
      if (s.s === 'return' && !s.e && next.has('return')) break;
      if (s.s === 'if') out.push({ ...s, a: this.tails(s.a, here), b: this.tails(s.b, here) });
      else if (s.s === 'block') out.push({ ...s, body: this.tails(s.body, new Set([...here, s.id])) });
      else if (s.s === 'loop') {
        out.push({ ...s, body: this.tails(this.breaks(s.body, here, s.id), new Set(s.kind === 'while' && !s.last ? [s.id] : [`n${s.id}`])) });
      } else if (s.s === 'each') out.push({ ...s, body: this.tails(this.breaks(s.body, here, s.id), new Set([s.id])) });
      else if (s.s === 'switch') {
        const last = s.cases.length - 1;
        out.push({ ...s, cases: s.cases.map((c, k) => ({ ...c, body: this.tails(this.breaks(c.body, here, s.id), k < last ? new Set([s.cases[k + 1].id]) : new Set([...here, `x${s.id}`])) })) });
      }
      else out.push(s);
      if (s.s === 'return' || s.s === 'throw') break;
    }
    return out;
  }

  // a jump to what comes right after a loop is a break
  private breaks(body: Stmt[], after: Set<string>, id: string): Stmt[] {
    let out = body;
    for (const to of after) if (to !== 'return' && this.jumps(out, to)) out = this.redirect(out, to, `x${id}`);
    return out;
  }

  private jumps(list: Stmt[], to: string): number {
    let n = 0;
    for (const s of list) {
      if (s.s === 'jump') n += Number(s.to === to);
      else if (s.s === 'if') n += this.jumps(s.a, to) + this.jumps(s.b, to);
      else if (s.s === 'switch') n += s.cases.reduce((k, c) => k + this.jumps(c.body, to), 0);
      else if ('body' in s) n += this.jumps(s.body, to);
    }
    return n;
  }

  private redirect(list: Stmt[], from: string, to: string): Stmt[] {
    return list.map((s): Stmt => {
      if (s.s === 'jump') return s.to === from ? { s: 'jump', to } : s;
      if (s.s === 'if') return { ...s, a: this.redirect(s.a, from, to), b: this.redirect(s.b, from, to) };
      if (s.s === 'switch') return { ...s, cases: s.cases.map((c) => ({ ...c, body: this.redirect(c.body, from, to) })) };
      return 'body' in s ? { ...s, body: this.redirect(s.body, from, to) } : s;
    });
  }

  private leaves(list: Stmt[]): boolean {
    const last = list[list.length - 1];
    if (!last) return false;
    if (last.s === 'return' || last.s === 'throw' || last.s === 'jump') return true;
    return last.s === 'if' && this.leaves(last.a) && this.leaves(last.b);
  }

  private shapes(list: Stmt[]): Stmt[] {
    const out: Stmt[] = [];
    for (const raw of list) {
      const s = this.shape(raw);
      if (s.s === 'block') {
        const only = s.body.length === 1 ? s.body[0] : null;
        if (!this.jumps(s.body, s.id)) out.push(...s.body);
        else if (only && (only.s === 'loop' || only.s === 'switch' || only.s === 'each')) out.push(this.redirect([only], s.id, `x${only.id}`)[0]);
        else out.push(s);
        continue;
      }
      if (s.s === 'if') {
        if (!s.a.length && !s.b.length) {
          if (acts(s.c)) out.push({ s: 'do', e: s.c });
          continue;
        }
        const flat = s.a.length && s.b.length && (this.leaves(s.a) || this.leaves(s.b));
        if (!s.a.length) out.push({ s: 'if', c: not(s.c), a: s.b, b: [] });
        else if (flat && this.leaves(s.a)) out.push({ ...s, b: [] }, ...s.b);
        else if (flat) out.push({ s: 'if', c: not(s.c), a: s.b, b: [] }, ...s.a);
        else out.push(s);
        continue;
      }
      if (s.s === 'loop' && s.kind === 'while' && s.c) {
        const found = this.each(out, s) ?? this.counted(out, s);
        if (found) {
          out.push(found);
          continue;
        }
      }
      out.push(s);
    }
    return this.values(out);
  }

  private shape(s: Stmt): Stmt {
    if (s.s === 'if') return { ...s, a: this.shapes(s.a), b: this.shapes(s.b) };
    if (s.s === 'block' || s.s === 'each') return { ...s, body: this.shapes(s.body) };
    if (s.s === 'switch') return this.namedCases({ ...s, cases: s.cases.map((c) => ({ ...c, body: this.shapes(c.body) })) });
    if (s.s !== 'loop') return s;
    const body = this.shapes(s.body);
    if (s.c || s.kind === 'do') return { ...s, body };
    const out = `x${s.id}`;
    const [first] = body;
    const isExit = (l: Stmt[]) => l.length === 1 && l[0].s === 'jump' && l[0].to === out;
    if (first?.s === 'if' && isExit(first.a) && !first.b.length) return { ...s, c: not(first.c), body: body.slice(1) };
    if (first?.s === 'if' && isExit(first.b)) return { ...s, c: first.c, body: [...first.a, ...body.slice(1)] };
    if (body.length === 2 && first?.s === 'if' && isExit([body[1]]) && !first.b.length) {
      const again = first.a[first.a.length - 1];
      if (again?.s === 'jump' && again.to === s.id) return { ...s, c: first.c, body: first.a.slice(0, -1) };
      if (this.leaves(first.a)) return { ...s, c: first.c, body: first.a };
    }
    const last = body[body.length - 1];
    if (last?.s === 'if' && isExit(last.a) && !last.b.length && !this.jumps(body, s.id)) return { ...s, kind: 'do', c: not(last.c), body: body.slice(0, -1) };
    if (last && isExit([last]) && body.length > 1) {
      const test = body[body.length - 2];
      if (test.s === 'if' && !test.b.length && test.a.length === 1 && test.a[0].s === 'jump' && test.a[0].to === s.id && this.jumps(body, s.id) === 1) return { ...s, kind: 'do', c: test.c, body: body.slice(0, -2) };
    }
    return { ...s, body };
  }

  // for each and for in keep their object and their place in two locals of their own
  private each(done: Stmt[], s: Extract<Stmt, { s: 'loop' }>): Stmt | null {
    const c = s.c!;
    const [first] = s.body;
    if (c.t !== 'more' || first?.s !== 'set') return null;
    const value = plain(first.e);
    if (value.t !== 'next') return null;
    const setup = done.slice(-3);
    const o = setup.findIndex((x) => x.s === 'set' && x.to.t === 'local' && x.to.i === c.o);
    const i = setup.findIndex((x) => x.s === 'set' && x.to.t === 'local' && x.to.i === c.i);
    if (o < 0 || i < 0) return null;
    const object = (setup[o] as Extract<Stmt, { s: 'set' }>).e;
    done.splice(done.length - setup.length, setup.length, ...setup.filter((_, k) => k !== o && k !== i));
    if (first.e.t === 'to') this.eachTypes.set(s.id, first.e.type);
    return { s: 'each', id: s.id, value: value.what === 'value', to: first.to, o: object, body: s.body.slice(1) };
  }

  private counted(done: Stmt[], s: Extract<Stmt, { s: 'loop' }>): Stmt | null {
    if (s.last) return null;
    const first = done[done.length - 1];
    const last = s.body[s.body.length - 1];
    if (!last || (last.s !== 'set' && last.s !== 'do')) return null;
    const e = last.s === 'do' ? last.e : null;
    const to = last.s === 'set' ? last.to : e?.t === 'step' ? e.to : null;
    if (to?.t !== 'local' || !usesLocal(s.c!, to.i) || this.jumps(s.body, s.id)) return null;
    let body = s.body.slice(0, -1);
    const inner = body[body.length - 1];
    // a continue goes to the step at the end
    if (inner?.s === 'block') body = [...body.slice(0, -1), ...this.redirect(inner.body, inner.id, `n${s.id}`)];
    const starts = first?.s === 'set' && first.to.t === 'local' && first.to.i === to.i;
    if (starts) done.pop();
    else if (inner?.s !== 'block') return null;
    return { ...s, first: starts ? first : undefined, last, body };
  }

  // the compiler first turns the value into the number of a case, with a row of tests
  private namedCases(s: Extract<Stmt, { s: 'switch' }>): Stmt {
    const tests = new Map<number, Expr>();
    let value: Expr | null = null;
    let e = plain(s.e);
    let rest = -1;
    for (;;) {
      if (e.t === 'num') {
        rest = e.v;
        break;
      }
      if (e.t === 'cond' && e.c.t === 'bin' && e.c.op === '!==') e = { t: 'cond', c: { ...e.c, op: '===' }, a: e.b, b: e.a };
      if (e.t !== 'cond' || e.c.t !== 'bin' || e.c.op !== '===' || e.a.t !== 'num') return s;
      if (value && !same(value, e.c.b)) return s;
      value = e.c.b;
      tests.set(e.a.v, e.c.a);
      e = plain(e.b);
    }
    if (!value) return s;
    const cases = s.cases.map((c) => {
      const numbers = c.tests.map((t) => (t.t === 'num' ? t.v : -1));
      return { ...c, tests: numbers.flatMap((n) => (tests.has(n) ? [tests.get(n)!] : [])), otherwise: c.otherwise ? !numbers.length || rest < 0 || !s.cases.some((x) => x.tests.some((t) => t.t === 'num' && t.v === rest)) || numbers.includes(rest) : numbers.includes(rest) };
    });
    if (cases.filter((c) => c.otherwise).length > 1) for (const c of cases) if (c.otherwise && !s.cases.find((x) => x.id === c.id)!.tests.some((t) => t.t === 'num' && t.v === rest)) c.otherwise = false;
    return { ...s, e: value, cases };
  }

  // turns an if that only picks a value back into a ? b : c, a && b or a || b
  private values(list: Stmt[]): Stmt[] {
    const out: Stmt[] = [];
    const only = (l: Stmt[]) => (l.length === 1 && l[0].s === 'set' && l[0].to.t === 'temp' ? { i: l[0].to.i, to: l[0].to, e: l[0].e } : null);
    for (const raw of list) {
      const s = raw;
      if (s.s === 'set' && s.to.t === 'at' && s.to.o.t === 'temp' && s.to.e.t === 'num' && !some(s.e, (x) => x.t === 'temp')) {
        const last = out[out.length - 1];
        const into = last?.s === 'set' && same(last.to, s.to.o) ? last.e : null;
        const type = into?.t === 'new' && into.args.length === 1 && into.args[0].t === 'num' && into.args[0].v > 0 ? /^Vector\.<(.*)>$/.exec(this.print(into.f)) : null;
        if (last?.s === 'set' && type && s.to.e.v === 0 && this.filled(list, list.indexOf(raw), s.to.o, into!)) {
          last.e = { t: 'list', of: type[1], items: [s.e] };
          continue;
        }
        if (into?.t === 'list' && into.of !== undefined && s.to.e.v === into.items.length) {
          into.items.push(s.e);
          continue;
        }
      }
      const a = s.s === 'if' ? only(s.a) : null;
      if (s.s === 'if' && a) {
        const b = only(s.b);
        if (b && b.i === a.i) {
          const pick: Expr = { t: 'cond', c: s.c, a: a.e, b: b.e };
          const both = a.e.t === 'to' && b.e.t === 'to' && a.e.type === b.e.type && a.e.type !== 'Boolean' ? a.e.type : '';
          if (both) out.push({ s: 'set', to: a.to, e: { t: 'to', type: both, e: { ...pick, a: plain(a.e), b: plain(b.e) } } });
          else out.push({ s: 'set', to: a.to, e: isBoolean(a.e) && isBoolean(b.e) ? truth(pick) : pick });
          continue;
        }
        const last = out[out.length - 1];
        if (!s.b.length && last?.s === 'set' && last.to.t === 'temp' && last.to.i === a.i) {
          const c = truth(s.c);
          const isTemp = (e: Expr) => e.t === 'temp' && e.i === a.i;
          const op = isTemp(c) ? '&&' : c.t === 'un' && c.op === '!' && isTemp(c.e) ? '||' : '';
          if (op) {
            out[out.length - 1] = { ...last, e: { t: 'bin', op, a: last.e, b: a.e } };
            continue;
          }
        }
      }
      out.push(s);
    }
    return out;
  }

  private filled(list: Stmt[], from: number, temp: Expr, made: Expr): boolean {
    const n = made.t === 'new' && made.args[0].t === 'num' ? made.args[0].v : -1;
    for (let i = 0; i < n; i++) {
      const s = list[from + i];
      if (s?.s !== 'set' || s.to.t !== 'at' || !same(s.to.o, temp) || s.to.e.t !== 'num' || s.to.e.v !== i || some(s.e, (x) => x.t === 'temp')) return false;
    }
    return true;
  }

  private count(list: Stmt[], i: number, sets: { n: number }): number {
    let n = 0;
    const look = (e: Expr) => {
      if (e.t === 'temp' && e.i === i) n++;
      children(e).forEach(look);
    };
    for (const s of list) {
      if (s.s === 'set' && s.to.t === 'temp') {
        if (s.to.i === i) sets.n++;
      } else if ('to' in s && typeof s.to === 'object') look(s.to);
      if ('e' in s && s.e) look(s.e);
      if ('o' in s) look(s.o);
      if ('c' in s && s.c) look(s.c);
      if (s.s === 'if') n += this.count(s.a, i, sets) + this.count(s.b, i, sets);
      if (s.s === 'switch') for (const c of s.cases) n += this.count(c.body, i, sets);
      if ('body' in s) n += this.count(s.body, i, sets);
    }
    return n;
  }

  private mentions(what: Stmt | Stmt[], i: number): boolean {
    return JSON.stringify(what).includes(`{"t":"local","i":${i}}`);
  }

  // what happens first with a local in this code: it is read, it gets a new value, or neither
  private first(list: Stmt[], i: number): 'read' | 'set' | '' {
    const maybe = (x: 'read' | 'set' | ''): 'read' | '' => (x === 'read' ? 'read' : '');
    const inExpr = (e: Expr): 'read' | 'set' | '' => {
      if (e.t === 'local') return e.i === i ? 'read' : '';
      if (e.t === 'more') return e.i === i || e.o === i ? 'read' : '';
      if (e.t === 'set' && e.to.t === 'local') return inExpr(e.e) || (e.to.i === i ? 'set' : '');
      if (e.t === 'cond') return inExpr(e.c) || maybe(inExpr(e.a)) || maybe(inExpr(e.b));
      if (e.t === 'bin' && LEVEL[e.op] < 5) return inExpr(e.a) || maybe(inExpr(e.b));
      for (const c of children(e)) {
        const x = inExpr(c);
        if (x) return x;
      }
      return '';
    };
    const inStmt = (s: Stmt): 'read' | 'set' | '' => {
      switch (s.s) {
        case 'do':
        case 'throw':
          return inExpr(s.e);
        case 'return':
          return s.e ? inExpr(s.e) : '';
        case 'set':
          return s.to.t === 'local' ? inExpr(s.e) || (s.to.i === i ? 'set' : '') : inExpr(s.to) || inExpr(s.e);
        case 'if': {
          const c = inExpr(s.c);
          if (c) return c;
          const [a, b] = [this.first(s.a, i), this.first(s.b, i)];
          return a === 'read' || b === 'read' ? 'read' : a === 'set' && b === 'set' ? 'set' : '';
        }
        case 'loop':
          return (s.first && inStmt(s.first)) || maybe(s.c ? inExpr(s.c) : '') || maybe(this.first([...s.body, ...(s.last ? [s.last] : [])], i));
        case 'each':
          return inExpr(s.o) || maybe(this.first([{ s: 'set', to: s.to, e: TRUE }, ...s.body], i));
        case 'switch':
          return inExpr(s.e) || (s.cases.some((c) => c.tests.some((t) => inExpr(t) === 'read') || this.first(c.body, i) === 'read') ? 'read' : '');
        case 'block':
          return maybe(this.first(s.body, i));
        default:
          return '';
      }
    };
    for (const s of list) {
      const x = inStmt(s);
      if (x) return x;
    }
    return '';
  }

  // whether nothing reads the value that a local has after list[k]
  private dead(list: Stmt[], k: number, i: number, after: (i: number) => boolean): boolean {
    const rest = list.slice(k + 1);
    const x = this.first(rest, i);
    if (x === 'read') return false;
    return (x === 'set' && !JSON.stringify(rest).includes('"s":"jump"')) || after(i);
  }

  // the compiler copies objects and values to spare locals for things like a.b += 1 and a = b = c
  private aliases(list: Stmt[], after: (i: number) => boolean): Stmt[] {
    const out = list.map((s, k): Stmt => {
      const next = (i: number) => this.dead(list, k, i, after);
      if (s.s === 'if') return { ...s, a: this.aliases(s.a, next), b: this.aliases(s.b, next) };
      if (s.s === 'switch') return { ...s, cases: s.cases.map((c, n) => ({ ...c, body: this.aliases(c.body, (i) => next(i) && s.cases.slice(n + 1).every((x) => this.first(x.body, i) !== 'read')) })) };
      if (s.s === 'loop' || s.s === 'each') return { ...s, body: this.aliases(s.body, (i) => next(i) && this.first([{ ...s, first: undefined } as Stmt], i) !== 'read' && this.first(s.body, i) !== 'read' && !(s.s === 'loop' && s.last && this.first([s.last], i) === 'read')) };
      return s.s === 'block' ? { ...s, body: this.aliases(s.body, next) } : s;
    });
    for (let k = 0; k < out.length; k++) {
      const s = out[k];
      const next = out[k + 1];
      if (s.s !== 'set') continue;
      if (s.to.t === 'local' && same(s.to, s.e)) {
        out.splice(k--, 1);
        continue;
      }
      if (next?.s !== 'set') continue;
      const third = out[k + 2];
      const isStep = (e: Expr, of: Expr) => e.t === 'bin' && (e.op === '+' || e.op === '-') && e.b.t === 'num' && e.b.v === 1 && same(plain(e.a), of) && !acts(of);
      // x = a.b + 1; a.b = x
      if (s.to.t === 'local' && next.to.t !== 'local' && same(next.e, s.to) && isStep(plain(s.e), next.to) && !usesLocal(next.to, s.to.i) && this.dead(out, k + 1, s.to.i, after)) {
        out.splice(k, 2, { ...next, e: plain(s.e) });
        continue;
      }
      // x = a.b + 1; old = a.b; a.b = x
      if (s.to.t === 'local' && next.to.t === 'temp' && third?.s === 'set' && same(third.e, s.to) && same(plain(next.e), third.to) && isStep(plain(s.e), third.to) && !usesLocal(third.to, s.to.i) && this.dead(out, k + 2, s.to.i, after)) {
        const step = plain(s.e) as Extract<Expr, { t: 'bin' }>;
        out.splice(k, 3, { ...next, e: { t: 'step', op: step.op === '+' ? '++' : '--', to: third.to, after: true } });
        continue;
      }
      if (s.e.t === 'set' && s.e.op === '=' && s.e.to.t === 'local' && next.e.t === 'local' && next.e.i === s.e.to.i) {
        const { i } = next.e;
        if (usesLocal(next.to, i) || usesLocal(s.to, i) || !this.dead(out, k + 1, i, after)) continue;
        const value = s.e.e;
        const joined: Stmt = s.to.t === 'temp' ? { ...s, e: { t: 'set', op: '=', to: next.to, e: value } } : { ...next, e: { t: 'set', op: '=', to: s.to, e: value } };
        out.splice(k, 2, joined);
      }
    }
    return out;
  }

  // copies of this are always this
  private copies(list: Stmt[]): Stmt[] {
    const values = new Map<number, Expr[]>();
    const look = (l: Stmt[]) => {
      for (const s of l) {
        if (s.s === 'set' && s.to.t === 'local') values.set(s.to.i, [...(values.get(s.to.i) ?? []), s.e]);
        if (s.s === 'if') look([...s.a, ...s.b]);
        else if (s.s === 'switch') s.cases.forEach((c) => look(c.body));
        else if ('body' in s) look(s.body);
      }
    };
    look(list);
    const all = JSON.stringify(list);
    let out = list;
    for (const [i, from] of values) {
      if (i <= this.method.params.length || !from.every((e) => same(e, THIS))) continue;
      const other = [`{"t":"set","op":"=","to":{"t":"local","i":${i}}`, `"op":"++","to":{"t":"local","i":${i}}`, `"op":"--","to":{"t":"local","i":${i}}`, `{"t":"more","o":${i},`];
      if (other.some((x) => all.includes(x))) continue;
      out = out.map((s) => this.change(s, (e) => map(e, (x) => (x.t === 'local' && x.i === i ? THIS : x))));
    }
    return out;
  }

  private change(s: Stmt, f: (e: Expr) => Expr): Stmt {
    const list = (l: Stmt[]) => l.map((x) => this.change(x, f));
    switch (s.s) {
      case 'do':
      case 'throw':
        return { ...s, e: f(s.e) };
      case 'set':
        return { ...s, to: f(s.to), e: f(s.e) };
      case 'return':
        return { ...s, e: s.e && f(s.e) };
      case 'if':
        return { ...s, c: f(s.c), a: list(s.a), b: list(s.b) };
      case 'block':
        return { ...s, body: list(s.body) };
      case 'loop':
        return { ...s, c: s.c && f(s.c), first: s.first && this.change(s.first, f), last: s.last && this.change(s.last, f), body: list(s.body) };
      case 'each':
        return { ...s, to: f(s.to), o: f(s.o), body: list(s.body) };
      case 'switch':
        return { ...s, e: f(s.e), cases: s.cases.map((c) => ({ ...c, tests: c.tests.map(f), body: list(c.body) })) };
      default:
        return s;
    }
  }

  // a value that is used one time, right after, goes back to where it is used
  private inline(all: Stmt[]): Stmt[] {
    const walk = (list: Stmt[]): Stmt[] => {
      const out: Stmt[] = [];
      for (const raw of list) {
        let s = raw;
        for (;;) {
          const last = out[out.length - 1];
          if (last?.s !== 'set' || last.to.t !== 'temp') break;
          const { i } = last.to;
          const sets = { n: 0 };
          const uses = this.count(all, i, sets);
          if (sets.n !== 1 || uses !== 1) break;
          let done = false;
          const swap = (e: Expr) => map(e, (x) => (x.t === 'temp' && x.i === i ? ((done = true), last.e) : x));
          let next: Stmt = s;
          if (s.s === 'if') next = { ...s, c: truth(swap(s.c)) };
          else if (s.s === 'switch') next = { ...s, e: swap(s.e) };
          else if (s.s === 'set') next = { ...s, to: s.to.t === 'temp' ? s.to : swap(s.to), e: swap(s.e) };
          else if ((s.s === 'do' || s.s === 'return' || s.s === 'throw') && s.e) next = { ...s, e: swap(s.e) } as Stmt;
          else if (s.s === 'each') next = { ...s, o: swap(s.o) };
          if (!done) break;
          out.pop();
          s = next;
        }
        if (s.s === 'if') s = { ...s, a: walk(s.a), b: walk(s.b) };
        else if (s.s === 'switch') s = { ...s, cases: s.cases.map((c) => ({ ...c, body: walk(c.body) })) };
        else if ('body' in s) s = { ...s, body: walk(s.body) };
        out.push(s);
      }
      return out;
    };
    return walk(all);
  }

  // --- text

  print(e: Expr, level = 0): string {
    const wrap = (own: number, s: string) => (own < level ? `(${s})` : s);
    const list = (l: Expr[]) => l.map((x) => this.print(x, 2)).join(', ');
    switch (e.t) {
      case 'text':
        return e.s;
      case 'num':
        return wrap(e.v < 0 ? 14 : 20, String(e.v));
      case 'local':
        return this.local(e.i);
      case 'temp':
        return `temp${e.i + 1}`;
      case 'scope':
        return 'this';
      case 'super':
        return 'super';
      case 'un':
        return wrap(14, e.op + this.print(e.e, 14));
      case 'bin': {
        const own = LEVEL[e.op];
        return wrap(own, `${this.print(e.a, own)} ${e.op} ${this.print(e.b, own + 1)}`);
      }
      case 'cond':
        return wrap(2, `${this.print(e.c, 3)} ? ${this.print(e.a, 2)} : ${this.print(e.b, 2)}`);
      case 'get':
        return e.o.t === 'scope' ? e.n : `${this.object(e.o)}.${e.n}`;
      case 'at':
        return `${this.object(e.o)}[${this.print(e.e)}]`;
      case 'call':
        if (e.f.t === 'text' && e.f.s === 'delete') return wrap(14, `delete ${this.print(e.args[0], 14)}`);
        return `${this.print(e.f, 18)}(${list(e.args)})`;
      case 'new':
        return `new ${this.print(e.f, 19)}(${list(e.args)})`;
      case 'list':
        return `${e.of === undefined ? '' : `new <${e.of}>`}[${list(e.items)}]`;
      case 'object':
        return e.pairs.length ? `{ ${e.pairs.map(([k, v]) => `${this.print(k, 2)}: ${this.print(v, 2)}`).join(', ')} }` : '{}';
      case 'set':
        if (e.to.t !== 'local' && e.e.t === 'to') return this.print({ ...e, e: plain(e.e) }, level);
        if (e.to.t === 'local' && e.e.t === 'to' && this.types.get(e.to.i) === e.e.type) return this.print({ ...e, e: plain(e.e) }, level);
        if (e.e.t === 'bin' && e.e.b.t === 'num' && e.e.b.v === 1 && (e.e.op === '+' || e.e.op === '-') && same(plain(e.e.a), e.to) && !acts(e.to)) return wrap(15, `${e.e.op}${e.e.op}${this.print(e.to, 15)}`);
        return wrap(1, `${this.print(e.to, 15)} ${e.op} ${this.print(e.e, 1)}`);
      case 'step':
        return wrap(15, e.after ? this.print(e.to, 15) + e.op : e.op + this.print(e.to, 15));
      case 'to':
        return e.type !== 'Object' && Object.values(NATIVE).includes(e.type) ? `${e.type}(${this.print(e.e)})` : this.print(e.e, level);
      case 'more':
        return `hasNext(${this.local(e.o)}, ${this.local(e.i)})`;
      case 'next':
        return `next${e.what === 'name' ? 'Name' : 'Value'}(${this.print(e.o)}, ${this.print(e.i)})`;
    }
  }

  private object(e: Expr): string {
    return e.t === 'num' ? `(${this.print(e)})` : this.print(e, 18);
  }

  local(i: number): string {
    if (i === 0) return 'this';
    const { params, paramNames, flags } = this.method;
    if (i <= params.length) return paramNames[i - 1] || `arg${i}`;
    if (i === params.length + 1 && flags & 4) return 'rest';
    if (i === params.length + 1 && flags & 1) return 'arguments';
    return `loc${i}`;
  }

  write(list: Stmt[], indent: string): string[] {
    const declared = new Set<string>();
    const out: string[] = [];
    const labels = new Map<string, string>();
    const { params, flags } = this.method;
    const isOwn = (i: number) => i > params.length && !(i === params.length + 1 && flags & 5);

    const setText = (to: Expr, given: Expr): string => {
      const type = to.t === 'local' ? (to.i <= params.length ? params[to.i - 1]?.name : this.types.get(to.i)) : undefined;
      const e = type === 'Boolean' ? truth(given) : given.t === 'to' && given.type === type ? plain(given) : given;
      const place = this.print(to, 15);
      if ((to.t === 'local' && isOwn(to.i)) || to.t === 'temp') {
        if (!declared.has(place)) {
          declared.add(place);
          return `var ${place}${type ? `:${type}` : ''} = ${this.print(e, 1)}`;
        }
      }
      if (e.t === 'bin' && LEVEL[e.op] >= 5 && (LEVEL[e.op] < 8 || LEVEL[e.op] > 9) && same(plain(e.a), to) && !acts(to)) {
        if (e.b.t === 'num' && e.b.v === 1 && (e.op === '+' || e.op === '-')) return `${place}${e.op}${e.op}`;
        return `${place} ${e.op}= ${this.print(e.b, 1)}`;
      }
      return `${place} = ${this.print(e, 1)}`;
    };
    const simple = (s: Stmt): string => (s.s === 'set' ? setText(s.to, s.e) : s.s === 'do' ? this.print(s.e) : '');
    const labelOf = (id: string) => {
      if (!labels.has(id)) labels.set(id, `outer${labels.size + 1}`);
      return labels.get(id)!;
    };

    // around: what a plain break and a plain continue would mean here
    const write = (l: Stmt[], pad: string, breaks: string, continues: string) => {
      for (const s of l) {
        const open = out.length;
        const inner = pad + '    ';
        const label = (id: string) => {
          if (labels.has(id)) out.splice(open, 0, `${pad}${labels.get(id)}:`);
        };
        switch (s.s) {
          case 'do':
          case 'set':
            out.push(`${pad}${simple(s)};`);
            break;
          case 'return':
            out.push(`${pad}return${s.e ? ` ${this.print(s.e)}` : ''};`);
            break;
          case 'throw':
            out.push(`${pad}throw ${this.print(s.e)};`);
            break;
          case 'jump': {
            if (s.to === breaks) out.push(`${pad}break;`);
            else if (s.to === continues || s.to === `n${continues}`) out.push(`${pad}continue;`);
            else if (s.to[0] === 'l') out.push(`${pad}continue ${labelOf(s.to)};`);
            else if (s.to[0] === 'n') out.push(`${pad}continue ${labelOf(s.to.slice(1))};`);
            else if (s.to[0] === 'x') out.push(`${pad}break ${labelOf(s.to.slice(1))};`);
            else if (s.to[0] === 'b') out.push(`${pad}break ${labelOf(s.to)};`);
            else throw new Error('a case of its switch goes on in another one that is not the next');
            break;
          }
          case 'if': {
            out.push(`${pad}if (${this.print(s.c)}) {`);
            write(s.a, inner, breaks, continues);
            let rest = s.b;
            while (rest.length === 1 && rest[0].s === 'if') {
              out.push(`${pad}} else if (${this.print(rest[0].c)}) {`);
              write(rest[0].a, inner, breaks, continues);
              rest = rest[0].b;
            }
            if (rest.length) {
              out.push(`${pad}} else {`);
              write(rest, inner, breaks, continues);
            }
            out.push(`${pad}}`);
            break;
          }
          case 'block':
            out.push(`${pad}{`);
            write(s.body, inner, breaks, continues);
            out.push(`${pad}}`);
            label(s.id);
            break;
          case 'loop': {
            const c = s.c ? this.print(s.c) : 'true';
            if (s.kind === 'do') out.push(`${pad}do {`);
            else if (s.last) out.push('');
            else out.push(`${pad}while (${c}) {`);
            const at = out.length - 1;
            const first = s.first ? simple(s.first) : '';
            write(s.body, inner, `x${s.id}`, s.id);
            if (s.last) out[at] = `${pad}for (${first}; ${c}; ${simple(s.last)}) {`;
            out.push(s.kind === 'do' ? `${pad}} while (${c});` : `${pad}}`);
            label(s.id);
            break;
          }
          case 'each': {
            const to = this.print(s.to, 15);
            const isNew = s.to.t === 'local' && isOwn(s.to.i) && !declared.has(to);
            declared.add(to);
            const type = s.to.t === 'local' ? this.types.get(s.to.i) : undefined;
            out.push(`${pad}for ${s.value ? 'each ' : ''}(${isNew ? 'var ' : ''}${to}${isNew && type ? `:${type}` : ''} in ${this.print(s.o)}) {`);
            write(s.body, inner, `x${s.id}`, s.id);
            out.push(`${pad}}`);
            label(s.id);
            break;
          }
          case 'switch':
            out.push(`${pad}switch (${this.print(s.e)}) {`);
            s.cases.forEach((c, i) => {
              if (!c.tests.length && !c.otherwise) return;
              const isExit = c.body.length === 1 && c.body[0].s === 'jump' && c.body[0].to === `x${s.id}`;
              if (isExit && !c.tests.length) return;
              for (const t of c.tests) out.push(`${inner}case ${this.print(t)}:`);
              if (c.otherwise) out.push(`${inner}default:`);
              write(c.body, inner + '    ', `x${s.id}`, continues);
              if (i === s.cases.length - 1 && c.body.length && !this.leaves(c.body)) out.push(`${inner}    break;`);
            });
            out.push(`${pad}}`);
            label(s.id);
            break;
        }
      }
    };
    write(list, indent, '', '');
    return out;
  }
}

const VALUE = (c: Constant): string => (typeof c.value === 'string' ? JSON.stringify(c.value) : Object.is(c.value, undefined) ? 'undefined' : String(c.value));

export interface ScriptFile {
  name: string;
  folder: string;
  full: string;
  isInterface: boolean;
  base: string;
  // functions that show as instructions, because they could not be turned into code
  listed: number;
  text: string;
  instructions: string;
}

export class Decompiler {
  constructor(readonly abc: Abc) {}

  files(): (() => ScriptFile)[] {
    return this.abc.classes.map((c) => () => this.classFile(c));
  }

  functionText(m: Method): string[] {
    const code = new Code(this, m);
    return code.write(code.run(), '');
  }

  private words(t: Trait, isStatic: boolean): string {
    const kind = t.name.ns?.kind;
    const access = kind === 22 ? 'public' : kind === 24 || kind === 26 ? 'protected' : kind === 5 ? 'private' : kind === 23 ? 'internal' : kind === 8 && !t.name.ns?.name.includes('/') ? 'public' : 'internal';
    return `${t.attributes & 2 ? 'override ' : ''}${access} ${isStatic ? 'static ' : ''}${t.attributes & 1 ? 'final ' : ''}`;
  }

  private signature(m: Method, type: (n: Name | null) => string): string {
    const params = m.params.map((p, i) => {
      const d = m.defaults[i - (m.params.length - m.defaults.length)];
      return `${m.paramNames[i] || `arg${i + 1}`}:${type(p)}${d ? ` = ${VALUE(d)}` : ''}`;
    });
    if (m.flags & 4) params.push('...rest');
    return `(${params.join(', ')})`;
  }

  // the first values of fields: the compiler puts them at the start of the constructor or the class setup
  private takeValues(list: Stmt[], traits: Trait[], code: Code, isStatic: boolean): { values: Map<string, string>; rest: Stmt[] } {
    const values = new Map<string, string>();
    const fields = new Set(traits.filter((t) => t.kind === 0 || t.kind === 6).map((t) => nameText(t.name)));
    let i = 0;
    for (; i < list.length; i++) {
      const s = list[i];
      if (s.s !== 'set' || s.to.t !== 'get' || !fields.has(s.to.n) || values.has(s.to.n)) break;
      if (!(s.to.o.t === 'scope' || (s.to.o.t === 'local' && s.to.o.i === 0))) break;
      if (some(s.e, (x) => (x.t === 'local' && (x.i !== 0 || isStatic)) || x.t === 'temp')) break;
      values.set(s.to.n, code.print(s.e, 1));
    }
    const superAt = list.findIndex((s) => s.s === 'do' && s.e.t === 'call' && s.e.f.t === 'super');
    if (!isStatic && (superAt < 0 || superAt < i)) return { values: new Map(), rest: list };
    return { values, rest: list.slice(i) };
  }

  private classFile(c: Class): ScriptFile {
    const { abc } = this;
    const folder = c.name.ns?.name ?? '';
    const used = new Set<string>();
    const type = (n: Name | null): string => {
      if (n?.ns?.name && n.ns.kind === 22) used.add(`${n.ns.name}.${n.name}`);
      n?.args.forEach(type);
      return nameText(n);
    };
    const isInterface = !!(c.flags & 4);
    const raw: string[] = [];
    let listed = 0;

    const open = (m: Method, title: string): { code: Code; list: Stmt[] | null; why: string } => {
      const code = new Code(this, m);
      if (m.body) {
        raw.push(`// ${title}`);
        try {
          raw.push(...listing(abc, m.body.code), '');
        } catch (e) {
          raw.push(`// ${(e as Error).message}`, '');
        }
      }
      try {
        const list = m.body ? code.run() : [];
        code.write(list, '');
        return { code, list, why: '' };
      } catch (e) {
        listed++;
        return { code, list: null, why: (e as Error).message };
      } finally {
        for (const u of code.used) used.add(u);
      }
    };
    const bodyOf = (m: Method, x: ReturnType<typeof open>, pad: string, list = x.list): string[] => {
      if (list) return x.code.write(list, pad);
      const lines = [`${pad}// This function shows as instructions: ${x.why}.`];
      try {
        lines.push(...listing(abc, m.body!.code).map((l) => `${pad}// ${l}`));
      } catch (e) {
        lines.push(`${pad}// ${(e as Error).message}`);
      }
      return lines;
    };

    const members: string[] = [];
    const setup = open(c.staticInit, 'static setup');
    const ctor = isInterface ? null : open(c.init, `function ${c.name.name}`);
    const fixed = setup.list ? this.takeValues(setup.list, c.staticTraits, setup.code, true) : { values: new Map<string, string>(), rest: [] };
    const own = ctor?.list ? this.takeValues(ctor.list, c.traits, ctor.code, false) : { values: new Map<string, string>(), rest: [] };

    const fields = (traits: Trait[], values: Map<string, string>, isStatic: boolean) => {
      const lines: string[] = [];
      for (const t of traits) {
        if (t.kind !== 0 && t.kind !== 6) continue;
        const name = nameText(t.name);
        const value = values.get(name) ?? (t.value && t.value.value !== undefined ? VALUE(t.value) : '');
        lines.push(`        ${this.words(t, isStatic)}${t.kind === 6 ? 'const' : 'var'} ${name}:${type(t.type)}${value ? ` = ${value}` : ''};`);
      }
      if (lines.length) members.push(...lines, '');
    };
    fields(c.staticTraits, fixed.values, true);
    fields(c.traits, own.values, false);
    if (!setup.list || fixed.rest.length) members.push('        {', ...bodyOf(c.staticInit, setup, '            ', setup.list ? fixed.rest : null), '        }', '');
    if (ctor) members.push(`        public function ${c.name.name}${this.signature(c.init, type)} {`, ...bodyOf(c.init, ctor, '            ', ctor.list ? (own.values.size ? own.rest : ctor.list) : null), '        }', '');

    const functions = (traits: Trait[], isStatic: boolean) => {
      for (const t of traits) {
        if (!t.method || t.kind === 4) continue;
        const what = t.kind === 2 ? 'get ' : t.kind === 3 ? 'set ' : '';
        const head = `function ${what}${nameText(t.name)}${this.signature(t.method, type)}:${type(t.method.returns)}`;
        if (isInterface) {
          members.push(`        ${head};`);
          continue;
        }
        if (!t.method.body) {
          members.push(`        ${this.words(t, isStatic)}native ${head};`, '');
          continue;
        }
        const x = open(t.method, head);
        members.push(`        ${this.words(t, isStatic)}${head} {`, ...bodyOf(t.method, x, '            '), '        }', '');
      }
    };
    functions(c.staticTraits, true);
    functions(c.traits, false);
    while (members[members.length - 1] === '') members.pop();

    const base = c.base && c.base.name !== 'Object' ? type(c.base) : '';
    const faces = c.interfaces.map(type);
    const words = `public ${c.flags & 2 && !isInterface ? 'final ' : ''}${!(c.flags & 1) && !isInterface ? 'dynamic ' : ''}${isInterface ? 'interface' : 'class'}`;
    const extend = isInterface ? (faces.length ? ` extends ${faces.join(', ')}` : '') : `${base ? ` extends ${base}` : ''}${faces.length ? ` implements ${faces.join(', ')}` : ''}`;
    const imports = [...used].filter((u) => u.slice(0, u.lastIndexOf('.')) !== folder).sort();
    const lines = [
      `package${folder ? ` ${folder}` : ''} {`,
      ...imports.map((u) => `    import ${u};`),
      ...(imports.length ? [''] : []),
      `    ${words} ${c.name.name}${extend} {`,
      ...members,
      '    }',
      '}',
      '',
    ];
    return { name: c.name.name, folder, full: folder ? `${folder}.${c.name.name}` : c.name.name, isInterface, base: base && c.base?.ns?.name ? `${c.base.ns.name}.${c.base.name}` : base, listed, text: lines.join('\n'), instructions: raw.join('\n') };
  }
}

/**
 * The units calculator (Workings phase 5, after its `calc.js`): sums with units
 * that check and convert themselves. `5 km + 300 m` is `5.3 km`, `F = 2 kN`
 * then `M = F*3 m` is `6 kN·m`, `1 h to min` is `60 min`. The same evaluator
 * draws a graph's curves (`sin(x)`, `x^2/4 - 3`, x in a scope). Agents and the API use the copy in src-tauri/src/calc.rs:
 * a change here goes there too, with a line in `calc-cases.json`, which the tests of both read.
 *
 * Complex numbers (`i`, `3+4i`, `10∠30°`, re/im/arg/conj) and matrices
 * (`[1, 2; 3, 4]`, det/inv/transpose/trace, `Aᵀ`, `A \ b`) work too; a matrix holds plain numbers.
 *
 * Calculus, worked out numerically, as the original's calc tab: `d/dx(f)` (at the x set above, or `diff(f, x = 3)`),
 * `int(f, x, a, b)` (∫, infinite ends too), `lim(f, x = a)`, `solve(lhs = rhs, x)` (every real x in −1000…1000, or a
 * range given after it); and mean, median, std, sum, min, max of a list `[…]`.
 *
 * shortcut: no temperatures (°C needs an offset), no symbolic calculus (a derivative is a number at a point, not a
 * formula: the original has math.js for that); an answer is shown in the unit the sum was
 * written in, else a named SI unit, else base units. Implicit multiplication binds tighter than
 * `/` (`1/2 m` is 1/(2 m)); `in` converts only before a unit name, so write `to` to get inches.
 */
type Dims = [number, number, number, number, number]; // m, kg, s, A, K
interface Hint { s: string; f: number } // how the answer is written: a symbol and its size in SI
/** A quantity: `v` (plus `im`, the imaginary part, for a complex number) in units `d`; or a matrix `m` of plain numbers. */
export interface Q { v: number; d: Dims; h?: Hint; im?: number; m?: number[][]; /** solve's answers when there are several: shown "x = 30, 150"; `v` is the first */ roots?: { name: string; xs: number[]; more: number } }

const Z: Dims = [0, 0, 0, 0, 0];
const BASE = ["m", "kg", "s", "A", "K"];
const D = (m = 0, kg = 0, s = 0, A = 0, K = 0): Dims => [m, kg, s, A, K];
const UNITS: Record<string, [number, Dims]> = {
  m: [1, D(1)], g: [1e-3, D(0, 1)], s: [1, D(0, 0, 1)], A: [1, D(0, 0, 0, 1)], K: [1, D(0, 0, 0, 0, 1)],
  N: [1, D(1, 1, -2)], J: [1, D(2, 1, -2)], W: [1, D(2, 1, -3)], Pa: [1, D(-1, 1, -2)], V: [1, D(2, 1, -3, -1)],
  ohm: [1, D(2, 1, -3, -2)], "Ω": [1, D(2, 1, -3, -2)], F: [1, D(-2, -1, 4, 2)], H: [1, D(2, 1, -2, -2)],
  C: [1, D(0, 0, 1, 1)], Hz: [1, D(0, 0, -1)], T: [1, D(0, 1, -2, -1)], S: [1, D(-2, -1, 3, 2)],
  L: [1e-3, D(3)], l: [1e-3, D(3)], bar: [1e5, D(-1, 1, -2)], Wh: [3600, D(2, 1, -2)],
  min: [60, D(0, 0, 1)], h: [3600, D(0, 0, 1)], day: [86400, D(0, 0, 1)],
  in: [0.0254, D(1)], ft: [0.3048, D(1)], yd: [0.9144, D(1)], mile: [1609.344, D(1)],
  lb: [0.45359237, D(0, 1)], psi: [6894.757, D(-1, 1, -2)], atm: [101325, D(-1, 1, -2)],
  deg: [Math.PI / 180, Z], rad: [1, Z],
};
const PREFIX: Record<string, number> = { n: 1e-9, "µ": 1e-6, u: 1e-6, m: 1e-3, c: 1e-2, k: 1e3, M: 1e6, G: 1e9, T: 1e12, p: 1e-12 };
const PREFIXABLE = new Set(["m", "g", "s", "A", "K", "N", "J", "W", "Pa", "V", "ohm", "Ω", "F", "H", "C", "Hz", "T", "S", "L", "l", "bar", "Wh"]);
/** Named SI units an answer with no unit of its own falls back to. */
const NAMED: [string, Dims][] = [["N", UNITS.N![1]], ["J", UNITS.J![1]], ["W", UNITS.W![1]], ["Pa", UNITS.Pa![1]], ["V", UNITS.V![1]], ["Ω", UNITS.ohm![1]], ["F", UNITS.F![1]], ["H", UNITS.H![1]], ["C", UNITS.C![1]], ["Hz", UNITS.Hz![1]], ["T", UNITS.T![1]]];
const CONST: Record<string, number> = { pi: Math.PI, e: Math.E, tau: 2 * Math.PI, inf: Infinity };
const FN: Record<string, (x: number) => number> = { sin: Math.sin, cos: Math.cos, tan: Math.tan, asin: Math.asin, acos: Math.acos, atan: Math.atan, sqrt: Math.sqrt, abs: Math.abs, ln: Math.log, log: Math.log10, log10: Math.log10, exp: Math.exp, floor: Math.floor, ceil: Math.ceil, round: Math.round };
const TRIG = new Set(["sin", "cos", "tan"]), INVTRIG = new Set(["asin", "acos", "atan"]);

const same = (a: Dims, b: Dims) => a.every((x, i) => Math.abs(x - b[i]!) < 1e-9);
const dimStr = (d: Dims) => d.map((e, i) => (e ? BASE[i] + (e === 1 ? "" : `^${e}`) : "")).filter(Boolean).join("·") || "a plain number";
const plain = (v: number): Q => ({ v, d: Z });

/** A unit name as a quantity of 1 of it: `km`, `mm`, `kN`, or null. */
function unit(name: string): Q | null {
  const hit = (n: string, k = 1): Q | null => { const u = UNITS[n]; return u ? { v: u[0] * k, d: u[1], h: { s: name, f: u[0] * k } } : null; };
  return hit(name) ?? (name.length > 1 && PREFIX[name[0]!] && PREFIXABLE.has(name.slice(1)) ? hit(name.slice(1), PREFIX[name[0]!]) : null);
}

const join = (a: string, op: "·" | "/", b: string) => (op === "/" && /[·/]/.test(b) ? `${a}/(${b})` : `${a}${op}${b}`);

const isC = (q: Q) => !!q.im;
const cplx = (v: number, im: number, d: Dims = Z, h?: Hint): Q => (Math.abs(im) > 1e-12 * Math.max(1, Math.abs(v)) ? { v, d, h, im } : { v, d, h });
const mat = (m: number[][]): Q => ({ v: NaN, d: Z, m });
/** A matrix entry, or the scalar a matrix is multiplied by: a plain real number. */
const real = (q: Q, what = "a matrix holds plain numbers"): number => { if (q.m || isC(q) || !same(q.d, Z)) throw new Error(what); return q.v; };
const shape = (m: number[][]) => `${m.length}×${m[0]?.length ?? 0}`;
function matMul(a: number[][], b: number[][]): number[][] {
  if (a[0]!.length !== b.length) throw new Error(`can't multiply a ${shape(a)} matrix by a ${shape(b)}`);
  return a.map((r) => b[0]!.map((_, j) => r.reduce((t, x, k) => t + x * b[k]![j]!, 0)));
}
/** Gauss-Jordan on [A | B]: A⁻¹B (B the identity for the inverse), and det A along the way. */
function gauss(a: number[][], b: number[][]): { x: number[][]; det: number } {
  const n = a.length;
  if (a.some((r) => r.length !== n)) throw new Error(`a ${shape(a)} matrix is not square`);
  const A = a.map((r) => [...r]), B = b.map((r) => [...r]);
  let det = 1;
  for (let c = 0; c < n; c++) {
    let p = c;
    for (let r = c + 1; r < n; r++) if (Math.abs(A[r]![c]!) > Math.abs(A[p]![c]!)) p = r;
    if (Math.abs(A[p]![c]!) < 1e-12) return { x: [], det: 0 };
    if (p !== c) { [A[p], A[c]] = [A[c]!, A[p]!]; [B[p], B[c]] = [B[c]!, B[p]!]; det = -det; }
    const k = A[c]![c]!; det *= k;
    A[c] = A[c]!.map((x) => x / k); B[c] = B[c]!.map((x) => x / k);
    for (let r = 0; r < n; r++) if (r !== c) { const f = A[r]![c]!; A[r] = A[r]!.map((x, j) => x - f * A[c]![j]!); B[r] = B[r]!.map((x, j) => x - f * B[c]![j]!); }
  }
  return { x: B, det };
}
const eye = (n: number) => Array.from({ length: n }, (_, i) => Array.from({ length: n }, (_, j) => (i === j ? 1 : 0)));
function inv(m: number[][]): number[][] { const g = gauss(m, eye(m.length)); if (!g.x.length) throw new Error("that matrix has no inverse (its determinant is 0)"); return g.x; }
/** A \ b: the x that makes A x = b. */
function solve(a: Q, b: Q): Q {
  if (!a.m || !b.m) throw new Error("\\ solves A x = b for matrices A and b");
  if (b.m.length !== a.m.length) throw new Error(`can't solve a ${shape(a.m)} system for a ${shape(b.m)} right-hand side`);
  const g = gauss(a.m, b.m);
  if (!g.x.length) throw new Error("no single answer (the matrix's determinant is 0)");
  return mat(g.x);
}
/** z^n for a whole n, by repeated multiplying (so units carry); a matrix's -1 power is its inverse. */
function powInt(a: Q, n: number): Q {
  if (a.m && n < 0) return powInt(mat(inv(a.m)), -n);
  let out: Q = a.m ? mat(eye(a.m.length)) : { v: 1, d: Z }, base = a, k = Math.abs(n);
  while (k) { if (k % 2) out = mul(out, base); base = mul(base, base); k = Math.floor(k / 2); } // not k >> 1, which has 32 bits
  return n < 0 ? mul({ v: 1, d: Z }, out, true) : out;
}

function mul(a: Q, b: Q, div = false): Q {
  if (a.m || b.m) {
    if (a.m && b.m) { if (div) throw new Error("divide by a matrix: use inv(B), or A \\ b"); return mat(matMul(a.m, b.m)); }
    if (b.m && div) throw new Error("divide by a matrix: use inv(B)");
    const k = real(a.m ? b : a, "a matrix is multiplied by a plain number"), m = (a.m ?? b.m)!;
    return mat(m.map((r) => r.map((x) => (div ? x / k : x * k))));
  }
  if (isC(a) || isC(b)) {
    const [x, y, u, w] = [a.v, a.im ?? 0, b.v, b.im ?? 0], q = mul({ ...a, im: undefined, v: 1 }, { ...b, im: undefined, v: 1 }, div), n = u * u + w * w;
    return div ? cplx((x * u + y * w) / n, (y * u - x * w) / n, q.d, q.h) : cplx(x * u - y * w, x * w + y * u, q.d, q.h);
  }
  const d = a.d.map((x, i) => x + (div ? -1 : 1) * b.d[i]!) as Dims;
  const h = a.h && b.h ? { s: join(a.h.s, div ? "/" : "·", b.h.s), f: div ? a.h.f / b.h.f : a.h.f * b.h.f }
    : a.h ?? (b.h ? (div ? { s: join("1", "/", b.h.s), f: 1 / b.h.f } : b.h) : undefined);
  return { v: div ? a.v / b.v : a.v * b.v, d, h: same(d, Z) ? undefined : h };
}
function add(a: Q, b: Q, sub: boolean): Q {
  if (a.m || b.m) {
    if (!a.m || !b.m) throw new Error(`can't ${sub ? "subtract" : "add"} a number and a matrix`);
    if (shape(a.m) !== shape(b.m)) throw new Error(`can't ${sub ? "subtract" : "add"} a ${shape(b.m)} matrix ${sub ? "from" : "to"} a ${shape(a.m)}`);
    return mat(a.m.map((r, i) => r.map((x, j) => x + (sub ? -1 : 1) * b.m![i]![j]!)));
  }
  if (!same(a.d, b.d)) throw new Error(`can't ${sub ? "subtract" : "add"} ${dimStr(b.d)} ${sub ? "from" : "to"} ${dimStr(a.d)}`);
  return cplx(sub ? a.v - b.v : a.v + b.v, (a.im ?? 0) + (sub ? -1 : 1) * (b.im ?? 0), a.d, a.h ?? b.h);
}
const neg = (a: Q): Q => (a.m ? mat(a.m.map((r) => r.map((x) => -x))) : { ...a, v: -a.v, ...(a.im ? { im: -a.im } : {}), roots: undefined }); // of several answers, the first
/** e^z and ln z for a complex z (a plain number). */
const cexp = (z: Q): Q => { const r = Math.exp(z.v); return cplx(r * Math.cos(z.im ?? 0), r * Math.sin(z.im ?? 0)); };
const cln = (z: Q): Q => cplx(Math.log(Math.hypot(z.v, z.im ?? 0)), Math.atan2(z.im ?? 0, z.v));
function pow(a: Q, b: Q): Q {
  if (!same(b.d, Z) || b.m) throw new Error("an exponent has no unit");
  if (!isC(b) && Number.isInteger(b.v) && (a.m || isC(a))) return powInt(a, b.v);
  if (a.m) throw new Error("a matrix's power is a whole number");
  if (isC(a) || isC(b) || (a.v < 0 && !Number.isInteger(b.v))) { // complex, or a root of a negative number: through e^(b ln a)
    if (!same(a.d, Z)) throw new Error("a complex power of a unit is not a unit");
    if (!a.v && !a.im) return { v: 0, d: Z };
    const l = cln(a), e = mul(b, l);
    return cexp(e);
  }
  const d = a.d.map((x) => x * b.v) as Dims;
  if (d.some((x) => Math.abs(x * 2 - Math.round(x * 2)) > 1e-9)) throw new Error("that power of a unit is not a unit");
  return { v: a.v ** b.v, d, h: a.h && Number.isInteger(b.v) && !same(d, Z) ? { s: `${/[·/]/.test(a.h.s) ? `(${a.h.s})` : a.h.s}^${b.v}`, f: a.h.f ** b.v } : undefined };
}

type Tok = { k: "n" | "id" | "op"; s: string; n?: number };
function tokens(src: string): Tok[] {
  const out: Tok[] = [];
  src = src.replace(/\bd\/d([A-Za-z]\w*)\s*\(/g, " diff_$1(").replace(/∫/g, " int ").replace(/∞/g, " inf ").replace(/÷/g, "/").replace(/−/g, "-").replace(/π/g, " pi ").replace(/√/g, "sqrt").replace(/⁻¹/g, "^-1"); // the keypad's signs
  const re = /\s*(?:(\d+\.?\d*(?:[eE][+-]?\d+)?|\.\d+(?:[eE][+-]?\d+)?)|([A-Za-zµΩ°_][A-Za-z0-9_µΩ]*)|(->|[-+*/^(),=·×²³\[\];\\ᵀ∠]))/gy;
  let m: RegExpExecArray | null, i = 0;
  while (i < src.length && src.slice(i).trim() && (m = (re.lastIndex = i, re.exec(src)))) {
    i = re.lastIndex;
    if (m[1] !== undefined) out.push({ k: "n", s: m[1], n: parseFloat(m[1]) });
    else if (m[2] !== undefined) out.push({ k: "id", s: m[2] === "°" ? "deg" : m[2] });
    else out.push({ k: "op", s: m[3]! });
  }
  if (src.slice(i).trim()) throw new Error(`I don't understand "${src.slice(i).trim().slice(0, 12)}"`);
  return out;
}

/** What evaluating one expression needs: variables, and whether trig works in degrees. */
export interface Scope { vars: Map<string, Q>; deg?: boolean }

/** The limits calc.rs has, so that a line can't hang the window: on nesting, and on how often a line's integrals, limits, slopes and solves work out what is in them. */
const MAX_DEPTH = 100, MAX_STEPS = 500_000;
const SLOW = new Error("that takes too long to work out here");

class Parser {
  i = 0;
  t: Tok[];
  sc: Scope;
  depth: number;
  steps: { n: number };
  constructor(t: Tok[], sc: Scope, depth = 0, steps = { n: 0 }) { this.t = t; this.sc = sc; this.depth = depth; this.steps = steps; }
  private deeper(f: () => Q): Q {
    if (this.depth >= MAX_DEPTH) throw new Error("too deeply nested");
    this.depth++;
    const q = f(); // a throw ends this parser, so its depth no longer matters
    this.depth--;
    return q;
  }
  peek(o = 0) { return this.t[this.i + o]; }
  is(s: string, o = 0) { const t = this.peek(o); return t?.k === "op" && t.s === s; }
  eat(s: string) { if (this.is(s)) { this.i++; return true; } return false; }
  /** `to`, or `in` before a unit (a plain `in` is an inch). */
  keyword() {
    const t = this.peek(), n = this.peek(1);
    return t?.k === "id" && (t.s === "to" || (t.s === "in" && n?.k === "id" && n.s !== "to"));
  }
  conv(): [Q, string?] {
    let v = this.sum(), target: string | undefined;
    if (this.is("->") || this.keyword()) {
      this.i++;
      const start = this.i;
      const u = this.sum();
      target = this.t.slice(start, this.i).map((x, j, a) => (j && x.k === "id" && a[j - 1]!.k !== "op" ? "·" : "") + x.s).join("");
      if (!same(u.d, v.d)) throw new Error(`can't convert ${dimStr(v.d)} to ${dimStr(u.d)}`);
      v = { ...v, h: { s: target, f: u.v } };
    }
    return [v, target];
  }
  sum(): Q {
    let a = this.prod();
    for (;;) { if (this.eat("+")) a = add(a, this.prod(), false); else if (this.is("-")) { this.i++; a = add(a, this.prod(), true); } else return a; }
  }
  prod(): Q {
    let a = this.impl();
    for (;;) {
      if (this.eat("*") || this.eat("·") || this.eat("×")) a = mul(a, this.impl());
      else if (this.eat("/")) a = mul(a, this.impl(), true);
      else if (this.eat("\\")) a = solve(a, this.impl());
      else if (this.eat("∠")) { const t = this.impl(); const ang = real(t, "an angle is a plain number") * (this.sc.deg && !t.h ? Math.PI / 180 : 1); const r = real(a, "a phasor's size is a plain number"); a = cplx(r * Math.cos(ang), r * Math.sin(ang)); } // 10∠30°
      else return a;
    }
  }
  /** Things written side by side multiply: `2 kN m`, `3(4+5)`. */
  impl(): Q {
    let a = this.unary();
    for (;;) {
      const t = this.peek();
      const next = t && (t.k === "n" || (t.k === "id" && !this.keyword()) || (t.k === "op" && t.s === "("));
      if (!next) return a;
      a = mul(a, this.pow());
    }
  }
  unary(): Q { return this.deeper(() => this.signed()); }
  private signed(): Q {
    if (this.eat("-")) return neg(this.unary());
    if (this.eat("+")) return this.unary();
    return this.pow();
  }
  pow(): Q {
    let a = this.atom();
    for (;;) { // ², ³ and ᵀ after it
      if (this.eat("²") || this.eat("³")) a = pow(a, plain(this.t[this.i - 1]!.s === "²" ? 2 : 3));
      else if (this.eat("ᵀ")) a = transpose(a);
      else break;
    }
    return this.raised(a);
  }
  /** `a`, to the power that follows it if one does; 2^3^2 is 2^(3^2). */
  private raised(a: Q): Q {
    if (!this.eat("^")) return a;
    const minus = this.eat("-"), e = this.deeper(() => this.raised(this.atom()));
    return pow(a, minus ? neg(e) : e);
  }
  /** The arguments of a call as raw token runs, split at its top-level commas; the parser moves past its ")". */
  private rawArgs(): Tok[][] {
    this.i++; // (
    const out: Tok[][] = [[]];
    for (let depth = 0; ; this.i++) {
      const t = this.peek();
      if (!t) throw new Error("missing )");
      if (t.k === "op" && (t.s === "(" || t.s === "[")) depth++;
      if (t.k === "op" && (t.s === ")" || t.s === "]")) { if (!depth) { this.i++; return out; } depth--; }
      if (!depth && t.k === "op" && t.s === ",") { out.push([]); continue; }
      out[out.length - 1]!.push(t);
    }
  }
  private run(t: Tok[], vars = this.sc.vars): Q {
    const p = new Parser(t, { vars, deg: this.sc.deg }, this.depth + 10, this.steps), [q] = p.conv();
    if (p.i < t.length) throw new Error(`unexpected ${t[p.i]!.s}`);
    return q;
  }
  /** `x = a` as a name and a value, or null. */
  private at(t: Tok[] | undefined): [string, Q] | null { return t && t[0]?.k === "id" && t[1]?.k === "op" && t[1].s === "=" ? [t[0].s, this.run(t.slice(2))] : null; }
  /** f(x) in SI, for x in the units of `u`; and a sample answer, for f's own units. */
  private fn(body: Tok[], name: string, u: Q): Fx {
    const vars = new Map(this.sc.vars);
    return (x) => {
      if (++this.steps.n > MAX_STEPS) throw SLOW;
      vars.set(name, { v: x, d: u.d });
      try { const q = this.run(body, vars); return q.m || isC(q) ? NaN : q.v; } catch (e) { if (e === SLOW) throw e; return NaN; }
    };
  }
  private unitsOf(body: Tok[], name: string, x: Q): Dims { const vars = new Map(this.sc.vars); vars.set(name, x); return this.run(body, vars).d; }
  /** diff, int, lim and solve, worked out numerically (the original's calc tab). */
  calculus(fn: string): Q {
    const args = this.rawArgs(), body = args[0] ?? [];
    if (!body.length) throw new Error({ diff: "diff(f, x = 3): the slope of f there", int: "int(f, x, a, b): the area under f from a to b", lim: "lim(f, x = a): what f tends to", solve: "solve(lhs = rhs, x): every x that makes it true" }[fn] ?? "d/dx(f): the slope of f at the x set above");
    const named = (t: Tok[] | undefined, fallback = "x") => (t?.length === 1 && t[0]!.k === "id" ? t[0]!.s : t?.[0]?.k === "id" ? t[0]!.s : fallback);
    const dims = (a: Dims, b: Dims, sgn: number) => a.map((x, i) => x + sgn * b[i]!) as Dims;
    if (fn === "diff" || fn.startsWith("diff_")) {
      const name = fn.startsWith("diff_") ? fn.slice(5) : named(args[1]), at = this.at(fn.startsWith("diff_") ? undefined : args[1]);
      const x = at?.[1] ?? (args[2] ? this.run(args[2]) : this.sc.vars.get(name));
      if (!x) throw new Error(`set ${name} first (${name} = 3 on a line above), or write diff(f, ${name} = 3): the slope is worked out at a point`);
      if (x.m || isC(x)) throw new Error(`${name} must be a real number`);
      const f = this.fn(body, name, x), a = x.v, h = 1e-3 * Math.max(1, Math.abs(a));
      const v = (8 * (f(a + h) - f(a - h)) - (f(a + 2 * h) - f(a - 2 * h))) / (12 * h);
      // How much steeper it is on the right than on the left goes to nothing close by, unless there is a pole, a jump or a corner.
      const fa = f(a), turn = (h: number) => Math.abs(f(a + h) - 2 * fa + f(a - h)), near = turn(h / 100);
      if (!isFinite(v) || !isFinite(fa) || (near * 200 > turn(h) && near > 1e-8 * Math.abs(fa))) throw new Error(`no slope at ${name} = ${trim(a)}`);
      return { v: +v.toPrecision(10), d: dims(this.unitsOf(body, name, x), x.d, -1) };
    }
    if (fn === "int") {
      if (args.length < 4) throw new Error("int(f, x, a, b): the integral of f from x = a to b");
      const name = named(args[1]), a = this.run(args[2]!), b = this.run(args[3]!), u = isFinite(a.v) ? a : b;
      if (isFinite(a.v) && isFinite(b.v) && !same(a.d, b.d)) throw new Error("the two ends need the same unit");
      const f = this.fn(body, name, u), mid = isFinite(a.v) && isFinite(b.v) ? (a.v + b.v) / 2 : isFinite(a.v) ? a.v + 1 : isFinite(b.v) ? b.v - 1 : 0;
      return { v: integrate(f, a.v, b.v), d: dims(this.unitsOf(body, name, { v: mid, d: u.d }), u.d, 1) };
    }
    if (fn === "lim") {
      const at = this.at(args[1]) ?? (args[2] ? [named(args[1]), this.run(args[2])] as [string, Q] : null);
      if (!at) throw new Error("lim(f, x = a): where should x go?");
      const [name, a] = at, f = this.fn(body, name, a), v = round12(limit(f, a.v));
      return { v, d: isFinite(a.v) ? this.unitsOf(body, name, { v: a.v + 1e-3 * (1 + Math.abs(a.v)), d: a.d }) : Z };
    }
    // solve: lhs = rhs (or f, which is f = 0)
    const eq = body.findIndex((t, i) => t.k === "op" && t.s === "=" && body.slice(0, i).filter((x) => x.s === "(").length === body.slice(0, i).filter((x) => x.s === ")").length);
    const g = eq < 0 ? body : [{ k: "op", s: "(" } as Tok, ...body.slice(0, eq), { k: "op", s: ")" } as Tok, { k: "op", s: "-" } as Tok, { k: "op", s: "(" } as Tok, ...body.slice(eq + 1), { k: "op", s: ")" } as Tok];
    const name = named(args[1]), lo = args[2] ? this.run(args[2]) : plain(-1000), hi = args[3] ? this.run(args[3]) : plain(1000);
    const [a, b] = lo.v <= hi.v ? [lo, hi] : [hi, lo], f = this.fn(g, name, a);
    this.unitsOf(g, name, { v: a.v + (b.v - a.v) * 0.37, d: a.d }); // an unknown name or a unit that does not fit says so, rather than "no answer"
    let xs = rootsIn(f, a.v, b.v).map(round12);
    if (!xs.length) throw new Error(`no real ${name} between ${trim(a.v)} and ${trim(b.v)} makes it true`);
    let more = 0;
    if (xs.length > 8) { more = xs.length - 8; xs = [...xs].sort((p, q) => Math.abs(p) - Math.abs(q)).slice(0, 8).sort((p, q) => p - q); }
    return { v: xs[0]!, d: a.d, ...(xs.length > 1 ? { roots: { name, xs, more } } : {}) };
  }
  atom(): Q { return this.deeper(() => this.one()); }
  private one(): Q {
    const t = this.peek();
    if (!t) throw new Error("the sum ends too soon");
    this.i++;
    if (t.k === "n") return plain(t.n!);
    if (t.k === "op" && t.s === "(") { const [v] = this.conv(); if (!this.eat(")")) throw new Error("missing )"); return v; }
    if (t.k === "op" && t.s === "[") { // a matrix: [1, 2; 3, 4]
      const rows: number[][] = [[]];
      if (!this.eat("]")) for (;;) {
        rows[rows.length - 1]!.push(real(this.sum()));
        if (this.eat(",")) continue;
        if (this.eat(";")) { rows.push([]); continue; }
        if (this.eat("]")) break;
        throw new Error("missing ]");
      }
      if (rows.some((r) => r.length !== rows[0]!.length) || !rows[0]!.length) throw new Error("each row of a matrix needs as many numbers");
      return mat(rows);
    }
    if (t.k !== "id") throw new Error(`unexpected ${t.s}`);
    if ((CALCULUS.has(t.s) || /^diff_\w+$/.test(t.s)) && this.is("(")) return this.calculus(t.s);
    const f = FN[t.s];
    if (f && this.is("(")) {
      this.i++;
      const [a] = this.conv();
      if (!this.eat(")")) throw new Error("missing )");
      if (t.s === "sqrt") return pow(a, plain(0.5));
      if (t.s === "abs" && isC(a)) return { v: Math.hypot(a.v, a.im!), d: a.d, h: a.h };
      if (a.m) throw new Error(`${t.s} works on numbers, not a matrix`);
      if ((t.s === "exp" || t.s === "ln") && isC(a)) return t.s === "exp" ? cexp(a) : cln(a);
      if (t.s === "ln" && a.v < 0 && same(a.d, Z)) return cln(a);
      if (isC(a)) throw new Error(`${t.s} needs a real number`);
      if (t.s === "abs" || t.s === "floor" || t.s === "ceil" || t.s === "round") return { v: f(a.v), d: a.d, h: a.h };
      if (!same(a.d, Z)) throw new Error(`${t.s} needs a plain number, not ${dimStr(a.d)}`);
      const deg = this.sc.deg;
      return plain(TRIG.has(t.s) && deg ? f((a.v * Math.PI) / 180) : INVTRIG.has(t.s) && deg ? (f(a.v) * 180) / Math.PI : f(a.v));
    }
    const g = QFN[t.s];
    if (g && this.is("(")) {
      this.i++;
      const [a] = this.conv();
      if (!this.eat(")")) throw new Error("missing )");
      return g(a, !!this.sc.deg);
    }
    const v = this.sc.vars.get(t.s);
    if (v) return v;
    if (t.s === "i" || t.s === "j") return { v: 0, d: Z, im: 1 }; // the imaginary unit, unless a variable is called that
    if (t.s in CONST) return plain(CONST[t.s]!);
    const u = unit(t.s);
    if (u) return u;
    throw new Error(`I don't know "${t.s}"`);
  }
}

const CALCULUS = new Set(["diff", "int", "lim", "solve"]);
/** f as a JS function of x, for the numerics: the value in SI, NaN where it is not a real number. */
type Fx = (x: number) => number;

/* Adaptive Gauss–Kronrod (7/15 points), as the original's math.js: neither rule evaluates the ends, so 1/sqrt(x) from 0 still integrates. */
const XGK = [0.991455371120812639, 0.949107912342758525, 0.864864423359769073, 0.741531185599394440, 0.586087235467691130, 0.405845151377397167, 0.207784955007898468, 0];
const WGK = [0.022935322010529225, 0.063092092629978553, 0.104790010322250184, 0.140653259715525919, 0.169004726639267903, 0.190350578064785410, 0.204432940075298892, 0.209482141084727828];
const WG = [0.129484966168869693, 0.279705391489276668, 0.381830050505118945, 0.417959183673469388];
function gk15(f: Fx, a: number, b: number): [number, number] {
  const c = (a + b) / 2, h = (b - a) / 2, fc = f(c);
  let k = fc * WGK[7]!, g = fc * WG[3]!;
  for (let i = 0; i < 7; i++) { const dx = h * XGK[i]!, s = f(c - dx) + f(c + dx); k += WGK[i]! * s; if (i % 2 === 1) g += WG[(i - 1) / 2]! * s; }
  return [k * h, Math.abs((k - g) * h)];
}
const ENDLESS = "the integral did not settle: is it finite over that range?";
export function integrate(f: Fx, a: number, b: number): number {
  if (a === b) return 0;
  if (a > b) return -integrate(f, b, a);
  if (!isFinite(a) && !isFinite(b)) return integrate((t) => { const d = 1 - t * t; return (f(t / d) * (1 + t * t)) / (d * d); }, -1, 1);
  if (!isFinite(b)) return integrate((t) => f(a + t / (1 - t)) / ((1 - t) * (1 - t)), 0, 1);
  if (!isFinite(a)) return -integrate((t) => f(b - t / (1 - t)) / ((1 - t) * (1 - t)), 0, 1);
  let evals = 0;
  const g: Fx = (x) => { if (++evals > 60000) throw new Error(ENDLESS); const y = f(x); if (!isFinite(y)) throw new Error(`the integrand is not finite at ${trim(x)}`); return y; };
  const rec = (lo: number, hi: number, whole: number, err: number, tol: number, depth: number): number => {
    if (err <= tol) return whole;
    if (depth > 40) { if (err > lost) throw new Error(ENDLESS); return whole; }
    const m = (lo + hi) / 2, [l, el] = gk15(g, lo, m), [r, er] = gk15(g, m, hi);
    return rec(lo, m, l, el, tol / 2, depth + 1) + rec(m, hi, r, er, tol / 2, depth + 1);
  };
  const [whole, err] = gk15(g, a, b), lost = 1e-3 * (Math.abs(whole) + err); // beside a pole a slice counts as much however thin it is
  return rec(a, b, whole, err, Math.max(1e-13, 1e-11 * Math.abs(whole)), 0);
}
/** Brent's method between a and b, where f changes sign. */
function brent(f: Fx, a: number, b: number, fa: number, fb: number): number {
  if (fa === 0) return a;
  if (fb === 0) return b;
  let c = a, fc = fa, d = b - a, e = d;
  for (let i = 0; i < 200; i++) {
    if (fb * fc > 0) { c = a; fc = fa; d = e = b - a; }
    if (Math.abs(fc) < Math.abs(fb)) { a = b; b = c; c = a; fa = fb; fb = fc; fc = fa; }
    const tol = 2e-16 * Math.abs(b) + 1e-300, m = (c - b) / 2;
    if (Math.abs(m) <= tol || fb === 0) return b;
    if (Math.abs(e) >= tol && Math.abs(fa) > Math.abs(fb)) {
      const s = fb / fa;
      let p: number, q: number;
      if (a === c) { p = 2 * m * s; q = 1 - s; } else { const qq = fa / fc, r = fb / fc; p = s * (2 * m * qq * (qq - r) - (b - a) * (r - 1)); q = (qq - 1) * (r - 1) * (s - 1); }
      if (p > 0) q = -q; else p = -p;
      if (2 * p < Math.min(3 * m * q - Math.abs(tol * q), Math.abs(e * q))) { e = d; d = p / q; } else { d = m; e = d; }
    } else { d = m; e = d; }
    a = b; fa = fb;
    b += Math.abs(d) > tol ? d : m > 0 ? tol : -tol;
    fb = f(b);
  }
  return b;
}
/** Every real root of f in [lo, hi], as the original's: a linear grid and a logarithmic one about zero, Brent on each sign change; a pole (tan at 90°) is thrown out, a touching root (x−1)² polished with Newton. */
export function rootsIn(f: Fx, lo: number, hi: number): number[] {
  const xs: number[] = [];
  for (let i = 0; i <= 1200; i++) xs.push(lo + ((hi - lo) * i) / 1200);
  for (const sg of [-1, 1]) for (let k = -8; k <= 7; k += 0.125) { const x = sg * 10 ** k; if (x > lo && x < hi) xs.push(x); }
  xs.sort((p, q) => p - q);
  const ys = xs.map((x) => { const y = f(x); return isFinite(y) ? y : NaN; });
  let scale = 0;
  for (const y of ys) if (isFinite(y)) scale = Math.max(scale, Math.abs(y));
  const small = 1e-9 * (scale || 1), out: number[] = [];
  const keep = (x: number) => {
    if (!(Math.abs(f(x)) <= Math.max(1e-7 * (scale || 1), 1e-12))) return;
    if (!out.some((r) => Math.abs(r - x) <= 1e-7 * (1 + Math.abs(x)))) out.push(x);
  };
  for (let i = 0; i < xs.length - 1; i++) {
    const y0 = ys[i]!, y1 = ys[i + 1]!;
    if (!isFinite(y0) || !isFinite(y1)) continue;
    if (y0 === 0) { keep(xs[i]!); continue; }
    if (y0 * y1 < 0) keep(brent(f, xs[i]!, xs[i + 1]!, y0, y1));
    else if (i > 0 && Math.abs(y0) < small * 1e3 && Math.abs(y0) <= Math.abs(ys[i - 1]!) && Math.abs(y0) <= Math.abs(y1)) {
      let x = xs[i]!;
      for (let n = 0; n < 60; n++) {
        const h = 1e-7 * (1 + Math.abs(x)), fx = f(x), d = (f(x + h) - f(x - h)) / (2 * h);
        if (!d || !isFinite(d)) break;
        const nx = x - fx / d;
        if (Math.abs(nx - x) < 1e-14 * (1 + Math.abs(x))) { x = nx; break; }
        x = nx;
      }
      keep(x);
    }
  }
  if (ys[ys.length - 1] === 0) keep(xs[xs.length - 1]!);
  return out.sort((p, q) => p - q);
}
/** The limit of f at a (±Infinity too), from both sides, with Aitken's Δ² on the tail. */
export function limit(f: Fx, a: number): number {
  const settle = (seq: number[]) => {
    const v = seq.map(f).filter(isFinite);
    if (v.length < 3) return NaN;
    const [p, q, r] = v.slice(-3) as [number, number, number], den = r - 2 * q + p, acc = Math.abs(den) > 1e-300 ? r - ((r - q) * (r - q)) / den : r;
    if (Math.abs(r) > 1e12 && Math.abs(r) > Math.abs(q) * 5) return r > 0 ? Infinity : -Infinity;
    return isFinite(acc) && Math.abs(acc - r) <= 1e-4 * (1 + Math.abs(r)) ? acc : r;
  };
  if (!isFinite(a)) return settle([2, 4, 6, 8, 10, 12].map((k) => (a > 0 ? 1 : -1) * 10 ** k));
  const hs = [1e-2, 1e-3, 1e-4, 1e-5, 1e-6, 1e-7], s = 1 + Math.abs(a);
  const right = settle(hs.map((h) => a + h * s)), left = settle(hs.map((h) => a - h * s));
  if (left === right || Math.abs(left - right) <= 1e-5 * (1 + Math.abs(left) + Math.abs(right))) return isFinite(left) ? (left + right) / 2 : left;
  throw new Error(`the limit differs from each side: ${trim(left)} from below, ${trim(right)} from above`);
}
const round12 = (x: number) => { const r = Math.round(x); return Math.abs(x - r) < 1e-10 * (1 + Math.abs(x)) ? r : x; };
/** A list's numbers: a row or column (or any matrix) flattened. */
const listOf = (a: Q, fn: string): number[] => { if (!a.m) throw new Error(`${fn} takes a list: ${fn}([1, 2, 3])`); return a.m.flat(); };

function transpose(a: Q): Q { if (!a.m) throw new Error("ᵀ turns a matrix"); return mat(a.m[0]!.map((_, j) => a.m!.map((r) => r[j]!))); }
/** Functions of a complex number or a matrix. */
const QFN: Record<string, (a: Q, deg: boolean) => Q> = {
  re: (a) => ({ v: a.v, d: a.d, h: a.h }), im: (a) => ({ v: a.im ?? 0, d: a.d, h: a.h }), conj: (a) => cplx(a.v, -(a.im ?? 0), a.d, a.h),
  arg: (a, deg) => plain(Math.atan2(a.im ?? 0, a.v) * (deg ? 180 / Math.PI : 1)),
  det: (a) => { if (!a.m) throw new Error("det needs a matrix"); return plain(gauss(a.m, a.m.map(() => [])).det); },
  inv: (a) => (a.m ? mat(inv(a.m)) : mul(plain(1), a, true)),
  mean: (a) => { const l = listOf(a, "mean"); return plain(l.reduce((t, x) => t + x, 0) / l.length); },
  median: (a) => { const l = listOf(a, "median").sort((p, q) => p - q), n = l.length; return plain(n % 2 ? l[(n - 1) / 2]! : (l[n / 2 - 1]! + l[n / 2]!) / 2); },
  std: (a) => { const l = listOf(a, "std"), m = l.reduce((t, x) => t + x, 0) / l.length; if (l.length < 2) throw new Error("std needs two numbers or more"); return plain(Math.sqrt(l.reduce((t, x) => t + (x - m) ** 2, 0) / (l.length - 1))); }, // the sample's, as the original's
  sum: (a) => plain(listOf(a, "sum").reduce((t, x) => t + x, 0)), min: (a) => plain(Math.min(...listOf(a, "min"))), max: (a) => plain(Math.max(...listOf(a, "max"))),
  transpose: transpose, trace: (a) => { if (!a.m) throw new Error("trace needs a matrix"); return plain(a.m.reduce((t, r, i) => t + (r[i] ?? 0), 0)); },
};

/** The number a plain sum comes to, or NaN: for plotting. */
export function compile(src: string, deg = false): (vars?: Record<string, number>) => number {
  let t: Tok[], slow = false;
  try { t = tokens(src.replace(/^\s*(?:[yz]|f\s*\([^)]*\))\s*=\s*/i, "")); } catch { return () => NaN; }
  return (vars = {}) => {
    if (slow) return NaN; // one point took too long: so would the hundreds after it
    try {
      const p = new Parser(t, { vars: new Map(Object.entries(vars).map(([k, v]) => [k, plain(v)])), deg });
      const [q] = p.conv();
      return p.i === t.length && same(q.d, Z) && !q.im && !q.m ? q.v : NaN;
    } catch (e) { slow = e === SLOW; return NaN; }
  };
}

const trim = (v: number) => String(+v.toPrecision(6));

/** An answer as text: in the unit the sum was written in, else a named SI unit, else base units. */
export function fmtQ(q: Q, target?: string): string {
  if (q.roots) return `${q.roots.name} = ${q.roots.xs.map((x) => fmtQ({ v: x, d: q.d, h: q.h }, target)).join(", ")}${q.roots.more ? ` (+${q.roots.more} more)` : ""}`;
  if (q.m) return `[${q.m.map((r) => r.map(trim).join(", ")).join("; ")}]`;
  if (isC(q)) { // re + im i, in the sum's unit when it has one
    const f = q.h?.f ?? 1, [re, im] = [q.v / f, q.im! / f], u = same(q.d, Z) ? "" : ` ${target ?? q.h?.s ?? dimStr(q.d)}`;
    const body = Math.abs(re) < 1e-12 * Math.abs(im) ? `${trim(im)}i` : `${trim(re)} ${im < 0 ? "−" : "+"} ${trim(Math.abs(im))}i`;
    return u ? `(${body})${u}` : body;
  }
  if (same(q.d, Z) && !target) return trim(q.v);
  if (q.h) return `${trim(q.v / q.h.f)} ${target ?? q.h.s}`.replace(/ 1\/\(/, " 1/(");
  const named = NAMED.find(([, d]) => same(d, q.d));
  if (named) {
    const a = Math.abs(q.v), p = a >= 1e9 ? ["G", 1e9] : a >= 1e6 ? ["M", 1e6] : a >= 1e3 ? ["k", 1e3] : a === 0 || a >= 1 ? ["", 1] : a >= 1e-3 ? ["m", 1e-3] : a >= 1e-6 ? ["µ", 1e-6] : ["n", 1e-9];
    return `${trim(q.v / (p[1] as number))} ${p[0]}${named[0]}`;
  }
  const num = q.d.flatMap((e, i) => (e > 0 ? [BASE[i] + (e === 1 ? "" : `^${e}`)] : [])).join("·"), den = q.d.flatMap((e, i) => (e < 0 ? [BASE[i] + (e === -1 ? "" : `^${-e}`)] : [])).join("·");
  return `${trim(q.v)} ${num || "1"}${den ? `/${den.includes("·") ? `(${den})` : den}` : ""}`;
}

export interface CalcLine { src: string; out: string; err?: string }

/** A worksheet, a line at a time: `name = sum` keeps a variable for the lines below; `ans` is the last answer; `#` starts a comment line. */
export function calcLines(text: string): CalcLine[] {
  const vars = new Map<string, Q>();
  return text.split("\n").map((src) => {
    const line = src.replace(/\s+#.*$/, "").trim();
    if (!line || line.startsWith("#") || line.startsWith("//")) return { src, out: "" };
    try {
      const t = tokens(line);
      const name = t[0]?.k === "id" && t[1]?.k === "op" && t[1].s === "=" ? t[0].s : null;
      if (name && (name in FN || name in CONST)) throw new Error(`${name} is already a name`);
      const p = new Parser(t, { vars });
      if (name) p.i = 2;
      const [q, target] = p.conv();
      if (p.i < t.length) throw new Error(`unexpected ${t[p.i]!.s}`);
      vars.set("ans", q);
      if (name) vars.set(name, q);
      return { src, out: fmtQ(q, target) };
    } catch (e) { return { src, out: "", err: e instanceof Error ? e.message : String(e) }; }
  });
}

// ---------------------------------------------------------------- as LaTeX

const TEX_FN: Record<string, string> = { sin: "\\sin", cos: "\\cos", tan: "\\tan", asin: "\\arcsin", acos: "\\arccos", atan: "\\arctan", ln: "\\ln", log: "\\log_{10}", log10: "\\log_{10}", exp: "\\exp", det: "\\det" };
/** A sum as LaTeX, as the original's Copy as LaTeX sets it: fractions, roots, powers, units upright, `names` (the block's variables) italic. */
export function texOf(src: string, names: Set<string> = new Set()): string {
  const plain = () => `\\text{${src.replace(/[\\{}$&#^_%~]/g, (c) => `\\${c}`)}}`;
  let t: Tok[];
  try { t = tokens(src); } catch { return plain(); }
  let i = 0, depth = 0;
  /** Past the parser's own limit (a model's formula can be thousands deep) the line goes as it was typed. */
  const deeper = (f: () => string) => () => {
    if (++depth > MAX_DEPTH) throw new Error("too deeply nested");
    const out = f();
    depth--;
    return out;
  };
  const is = (s: string) => t[i]?.k === "op" && t[i]!.s === s;
  const eat = (s: string) => (is(s) ? (i++, true) : false);
  const group = (): string => { // ( … ) as its inside
    const out = conv(); eat(")"); return out;
  };
  const args = (): string[] => { const out = [conv()]; while (eat(",")) out.push(conv()); eat(")"); return out; };
  const id = (s: string): string => {
    if (s === "pi") return "\\pi";
    if (s === "inf") return "\\infty";
    if (s === "deg") return "^{\\circ}";
    if (names.has(s) || s.length === 1 && !unit(s)) return s.length === 1 ? s : `\\mathit{${s}}`;
    if (unit(s)) return `\\mathrm{${s.replace(/Ω/g, "\\Omega ").replace(/µ/g, "\\mu ").trim()}}`;
    return s.length === 1 ? s : `\\mathit{${s}}`;
  };
  const atom = (): string => {
    const x = t[i++];
    if (!x) return "";
    if (x.k === "n") { const [m, e] = x.s.toLowerCase().split("e"); return e ? `${m}\\times 10^{${+e}}` : x.s; }
    if (x.k === "op" && x.s === "(") return `\\left(${group()}\\right)`;
    if (x.k === "op" && x.s === "[") { // a matrix
      const rows: string[][] = [[]];
      while (i < t.length && !eat("]")) { rows[rows.length - 1]!.push(sum()); if (eat(";")) rows.push([]); else eat(","); }
      return `\\begin{bmatrix}${rows.map((r) => r.join(" & ")).join(" \\\\ ")}\\end{bmatrix}`;
    }
    if (x.k !== "id") return x.s;
    if (is("(")) {
      i++;
      if (x.s === "sqrt") return `\\sqrt{${group()}}`;
      if (x.s === "abs") return `\\left|${group()}\\right|`;
      if (x.s.startsWith("diff_")) { const v = x.s.slice(5); return `\\frac{d}{d${v}}\\left(${group()}\\right)`; }
      const a = args();
      if (x.s === "int" && a.length >= 4) return `\\int_{${a[2]}}^{${a[3]}} ${a[0]}\\,d${a[1]}`;
      if (x.s === "lim" && a.length >= 2) return `\\lim_{${a[1]!.replace(/ = /, " \\to ")}} ${a[0]}`;
      if (x.s === "diff" && a.length >= 2) return `\\left.\\frac{d}{d${a[1]!.split(" = ")[0]}}\\left(${a[0]}\\right)\\right|_{${a[1]}}`;
      return `${TEX_FN[x.s] ?? `\\operatorname{${x.s}}`}\\left(${a.join(", ")}\\right)`;
    }
    return id(x.s);
  };
  const pow = (): string => {
    let a = atom();
    for (;;) {
      if (eat("²")) a = `{${a}}^{2}`; else if (eat("³")) a = `{${a}}^{3}`; else if (eat("ᵀ")) a = `{${a}}^{\\mathsf{T}}`;
      else if (eat("^")) { const neg = eat("-"), b = t[i]?.k === "op" && t[i]!.s === "(" ? (i++, group()) : atom(); a = `{${a}}^{${neg ? "-" : ""}${b}}`; }
      else return a;
    }
  };
  const unary: () => string = deeper(() => (eat("-") ? `-${unary()}` : eat("+") ? unary() : pow()));
  const impl = (): string => {
    let a = unary();
    while (t[i] && (t[i]!.k === "n" || (t[i]!.k === "id" && t[i]!.s !== "to") || is("("))) { const b = unary(); a += b.startsWith("^") ? b : b.startsWith("\\mathrm{") ? `\\,${b}` : ` ${b}`; }
    return a;
  };
  /** a bracketed whole without its brackets: a fraction's bar groups it already */
  const bare = (x: string) => { const m = /^\\left\((.*)\\right\)$/.exec(x); return m && !/\\right\).*\\left\(/.test(m[1]!) ? m[1]! : x; };
  const prod = (): string => {
    let a = impl();
    for (;;) {
      if (eat("*") || eat("·") || eat("×")) a = `${a} \\cdot ${impl()}`;
      else if (eat("/")) a = `\\frac{${bare(a)}}{${bare(impl())}}`;
      else if (eat("\\")) a = `${a} \\backslash ${impl()}`;
      else if (eat("∠")) a = `${a}\\angle ${impl()}`;
      else return a;
    }
  };
  const sum = (): string => {
    let a = prod();
    for (;;) { if (eat("+")) a = `${a} + ${prod()}`; else if (eat("-")) a = `${a} - ${prod()}`; else return a; }
  };
  const conv = (): string => {
    let a = sum();
    if (eat("=")) a = `${a} = ${sum()}`;
    if (t[i]?.k === "id" && t[i]!.s === "to" || is("->")) { i++; a = `${a} \\to ${sum()}`; }
    return a;
  };
  let out: string;
  try { out = conv(); } catch { return plain(); }
  return i < t.length ? out + t.slice(i).map((x) => x.s).join(" ") : out;
}

/** A calc block as LaTeX: a row a line, `name &= sum = answer`, aligned when there are several (the original's). */
export function calcLatex(text: string): string {
  const lines = calcLines(text), DEF = /^\s*([A-Za-z_]\w*)\s*=(?!=)\s*(.+)$/;
  const names = new Set(lines.flatMap((l) => { const m = DEF.exec(l.src.replace(/#.*$/, "")); return m ? [m[1]!] : []; }));
  const rows = lines.flatMap((l) => {
    const src = l.src.replace(/\s+#.*$/, "").trim();
    if (!src || src.startsWith("#") || src.startsWith("//")) return [];
    const ans = l.out ? texOf(l.out.replace(/−/g, "-"), names) : null, def = DEF.exec(src);
    if (def) { const rhs = texOf(def[2]!, names); return [`${texOf(def[1]!, names)} &= ${rhs}${ans && ans !== rhs ? ` = ${ans}` : ""}`]; }
    return [`${texOf(src, names)}${ans ? ` &= ${ans}` : ""}`];
  });
  return rows.length > 1 ? `\\begin{aligned}\n${rows.join(" \\\\\n")}\n\\end{aligned}` : (rows[0] ?? "").replace(" &= ", " = ");
}

/** What Copy as LaTeX copies for an item, as the original's: a calc block's lines, a graph's functions, a maths item's TeX; null for anything else. */
export function latexOf(it: { t: string; calc?: boolean; s?: string; fns?: string[]; dim?: number }): string | null {
  if (it.t === "text" && it.calc && it.s?.trim()) return calcLatex(it.s);
  if (it.t === "graph" && it.fns?.length) return it.fns.map((f) => (it.dim === 3 ? `z = ${texOf(f, new Set(["x", "y"]))}` : `y = ${texOf(f, new Set(["x"]))}`)).join(",\\quad ");
  if (it.t === "math" && it.s?.trim()) return it.s;
  return null;
}

/**
 * Up/Down on the line being typed (the last), as the original's calculator walks back through what was typed: the
 * last line becomes an earlier line (`walk` is which, null for none yet), and past the newest it is empty again.
 * Null when there is nothing to walk to, so the key moves the caret as usual.
 */
export function walkLines(text: string, walk: number | null, up: boolean): { text: string; walk: number | null } | null {
  const cut = text.lastIndexOf("\n") + 1, past = text.slice(0, cut).split("\n").filter((l) => l.trim());
  if (!past.length || (walk === null && !up)) return null;
  const i = Math.max(0, Math.min(past.length, (walk ?? past.length) + (up ? -1 : 1)));
  return { text: text.slice(0, cut) + (i < past.length ? past[i] : ""), walk: i < past.length ? i : null };
}

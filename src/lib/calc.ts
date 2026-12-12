/**
 * The units calculator (Workings phase 5, after its `calc.js`): sums with units
 * that check and convert themselves. `5 km + 300 m` is `5.3 km`, `F = 2 kN`
 * then `M = F*3 m` is `6 kN·m`, `1 h to min` is `60 min`. The same evaluator
 * draws a graph's curves (`sin(x)`, `x^2/4 - 3`, x in a scope).
 *
 * Complex numbers (`i`, `3+4i`, `10∠30°`, re/im/arg/conj) and matrices
 * (`[1, 2; 3, 4]`, det/inv/transpose/trace, `Aᵀ`, `A \ b`) work too; a matrix holds plain numbers.
 *
 * shortcut: no temperatures (°C needs an offset), no calculus; an answer is shown in the unit the sum was
 * written in, else a named SI unit, else base units. Implicit multiplication binds tighter than
 * `/` (`1/2 m` is 1/(2 m)); `in` converts only before a unit name, so write `to` to get inches.
 */
type Dims = [number, number, number, number, number]; // m, kg, s, A, K
interface Hint { s: string; f: number } // how the answer is written: a symbol and its size in SI
/** A quantity: `v` (plus `im`, the imaginary part, for a complex number) in units `d`; or a matrix `m` of plain numbers. */
export interface Q { v: number; d: Dims; h?: Hint; im?: number; m?: number[][] }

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
const CONST: Record<string, number> = { pi: Math.PI, e: Math.E, tau: 2 * Math.PI };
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
  while (k) { if (k & 1) out = mul(out, base); base = mul(base, base); k >>= 1; }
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
const neg = (a: Q): Q => (a.m ? mat(a.m.map((r) => r.map((x) => -x))) : { ...a, v: -a.v, ...(a.im ? { im: -a.im } : {}) });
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
  src = src.replace(/÷/g, "/").replace(/−/g, "-").replace(/π/g, " pi ").replace(/√/g, "sqrt").replace(/⁻¹/g, "^-1"); // the keypad's signs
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

class Parser {
  i = 0;
  t: Tok[];
  sc: Scope;
  constructor(t: Tok[], sc: Scope) { this.t = t; this.sc = sc; }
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
  unary(): Q {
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
    if (this.eat("^")) { const neg = this.eat("-"), e = this.powArg(); a = pow(a, neg ? { ...e, v: -e.v } : e); }
    return a;
  }
  private powArg(): Q { const save = this.i; const a = this.atom(); if (this.is("^")) { this.i = save; return this.pow(); } return a; }
  atom(): Q {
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
      if (t.s === "abs" || t.s === "floor" || t.s === "ceil" || t.s === "round") return { ...a, v: f(a.v) };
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

function transpose(a: Q): Q { if (!a.m) throw new Error("ᵀ turns a matrix"); return mat(a.m[0]!.map((_, j) => a.m!.map((r) => r[j]!))); }
/** Functions of a complex number or a matrix. */
const QFN: Record<string, (a: Q, deg: boolean) => Q> = {
  re: (a) => ({ v: a.v, d: a.d, h: a.h }), im: (a) => ({ v: a.im ?? 0, d: a.d, h: a.h }), conj: (a) => cplx(a.v, -(a.im ?? 0), a.d, a.h),
  arg: (a, deg) => plain(Math.atan2(a.im ?? 0, a.v) * (deg ? 180 / Math.PI : 1)),
  det: (a) => { if (!a.m) throw new Error("det needs a matrix"); return plain(gauss(a.m, a.m.map(() => [])).det); },
  inv: (a) => (a.m ? mat(inv(a.m)) : mul(plain(1), a, true)),
  transpose: transpose, trace: (a) => { if (!a.m) throw new Error("trace needs a matrix"); return plain(a.m.reduce((t, r, i) => t + (r[i] ?? 0), 0)); },
};

/** The number a plain sum comes to, or NaN: for plotting. */
export function compile(src: string, deg = false): (vars?: Record<string, number>) => number {
  let t: Tok[];
  try { t = tokens(src.replace(/^\s*(?:[yz]|f\s*\([^)]*\))\s*=\s*/i, "")); } catch { return () => NaN; }
  return (vars = {}) => {
    try {
      const p = new Parser(t, { vars: new Map(Object.entries(vars).map(([k, v]) => [k, plain(v)])), deg });
      const [q] = p.conv();
      return p.i === t.length && same(q.d, Z) && !q.im && !q.m ? q.v : NaN;
    } catch { return NaN; }
  };
}

const trim = (v: number) => String(+v.toPrecision(6));

/** An answer as text: in the unit the sum was written in, else a named SI unit, else base units. */
export function fmtQ(q: Q, target?: string): string {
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
      if (name && (name in FN || name in CONST || unit(name) && false)) throw new Error(`${name} is already a name`);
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

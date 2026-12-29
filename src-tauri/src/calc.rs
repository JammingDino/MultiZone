//! The units calculator for the API and agents: the board's calculator (`src/lib/calc.ts`) in Rust, same sums, same
//! answers. `5 km + 300 m` is `5.3 km`; `F = 2 kN` then `M = F*3 m` is `6 kN·m`; complex numbers, matrices, lists, slopes,
//! integrals, limits and `solve` as there. `src/lib/calc-cases.json` holds the sums both are tested on: a change to one goes
//! into the other, with a line there. Only here, where others wait for the answer, a line has a limit on its work
//! ([`MAX_STEPS`]) and its nesting ([`MAX_DEPTH`]).

use regex::Regex;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::LazyLock;

type Dims = [f64; 5]; // m, kg, s, A, K
const Z: Dims = [0.0; 5];
const BASE: [&str; 5] = ["m", "kg", "s", "A", "K"];
type Mat = Vec<Vec<f64>>;
type Res<T> = Result<T, String>;

/// A quantity: `v` (and `im`, a complex number's other part) in units `d`; or a matrix `m` of plain numbers.
#[derive(Clone, Debug, Default)]
struct Q {
    v: f64,
    im: f64,
    d: Dims,
    h: Option<(String, f64)>, // how the answer is written: a symbol and its size in SI
    m: Option<Mat>,
    roots: Option<(String, Vec<f64>, usize)>, // solve's answers when there are several, and how many more; `v` is the first
}

const fn d(m: i8, kg: i8, s: i8, a: i8, k: i8) -> [i8; 5] {
    [m, kg, s, a, k]
}
fn dims(x: [i8; 5]) -> Dims {
    x.map(f64::from)
}
const PI: f64 = std::f64::consts::PI;
const UNITS: &[(&str, f64, [i8; 5])] = &[
    ("m", 1.0, d(1, 0, 0, 0, 0)), ("g", 1e-3, d(0, 1, 0, 0, 0)), ("s", 1.0, d(0, 0, 1, 0, 0)), ("A", 1.0, d(0, 0, 0, 1, 0)), ("K", 1.0, d(0, 0, 0, 0, 1)),
    ("N", 1.0, d(1, 1, -2, 0, 0)), ("J", 1.0, d(2, 1, -2, 0, 0)), ("W", 1.0, d(2, 1, -3, 0, 0)), ("Pa", 1.0, d(-1, 1, -2, 0, 0)), ("V", 1.0, d(2, 1, -3, -1, 0)),
    ("ohm", 1.0, d(2, 1, -3, -2, 0)), ("Ω", 1.0, d(2, 1, -3, -2, 0)), ("F", 1.0, d(-2, -1, 4, 2, 0)), ("H", 1.0, d(2, 1, -2, -2, 0)),
    ("C", 1.0, d(0, 0, 1, 1, 0)), ("Hz", 1.0, d(0, 0, -1, 0, 0)), ("T", 1.0, d(0, 1, -2, -1, 0)), ("S", 1.0, d(-2, -1, 3, 2, 0)),
    ("L", 1e-3, d(3, 0, 0, 0, 0)), ("l", 1e-3, d(3, 0, 0, 0, 0)), ("bar", 1e5, d(-1, 1, -2, 0, 0)), ("Wh", 3600.0, d(2, 1, -2, 0, 0)),
    ("min", 60.0, d(0, 0, 1, 0, 0)), ("h", 3600.0, d(0, 0, 1, 0, 0)), ("day", 86400.0, d(0, 0, 1, 0, 0)),
    ("in", 0.0254, d(1, 0, 0, 0, 0)), ("ft", 0.3048, d(1, 0, 0, 0, 0)), ("yd", 0.9144, d(1, 0, 0, 0, 0)), ("mile", 1609.344, d(1, 0, 0, 0, 0)),
    ("lb", 0.45359237, d(0, 1, 0, 0, 0)), ("psi", 6894.757, d(-1, 1, -2, 0, 0)), ("atm", 101325.0, d(-1, 1, -2, 0, 0)),
    ("deg", PI / 180.0, d(0, 0, 0, 0, 0)), ("rad", 1.0, d(0, 0, 0, 0, 0)),
];
const PREFIX: &[(char, f64)] = &[('n', 1e-9), ('µ', 1e-6), ('u', 1e-6), ('m', 1e-3), ('c', 1e-2), ('k', 1e3), ('M', 1e6), ('G', 1e9), ('T', 1e12), ('p', 1e-12)];
const PREFIXABLE: &[&str] = &["m", "g", "s", "A", "K", "N", "J", "W", "Pa", "V", "ohm", "Ω", "F", "H", "C", "Hz", "T", "S", "L", "l", "bar", "Wh"];
const NAMED: &[(&str, &str)] = &[("N", "N"), ("J", "J"), ("W", "W"), ("Pa", "Pa"), ("V", "V"), ("Ω", "ohm"), ("F", "F"), ("H", "H"), ("C", "C"), ("Hz", "Hz"), ("T", "T")];
const FNS: &[&str] = &["sin", "cos", "tan", "asin", "acos", "atan", "sqrt", "abs", "ln", "log", "log10", "exp", "floor", "ceil", "round"];
const QFNS: &[&str] = &["re", "im", "conj", "arg", "det", "inv", "mean", "median", "std", "sum", "min", "max", "transpose", "trace"];
const CONSTS: &[(&str, f64)] = &[("pi", PI), ("e", std::f64::consts::E), ("tau", 2.0 * PI), ("inf", f64::INFINITY)];

fn same(a: &Dims, b: &Dims) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}
fn dim_str(x: &Dims) -> String {
    let s: Vec<String> = x.iter().enumerate().filter(|(_, e)| **e != 0.0).map(|(i, e)| if *e == 1.0 { BASE[i].to_string() } else { format!("{}^{}", BASE[i], js(*e)) }).collect();
    if s.is_empty() { "a plain number".into() } else { s.join("·") }
}
fn plain(v: f64) -> Q {
    Q { v, ..Q::default() }
}
fn unit_row(n: &str) -> Option<(f64, Dims)> {
    UNITS.iter().find(|u| u.0 == n).map(|u| (u.1, dims(u.2)))
}
fn unit(name: &str) -> Option<Q> {
    let hit = |n: &str, k: f64| unit_row(n).map(|(f, d)| Q { v: f * k, d, h: Some((name.to_string(), f * k)), ..Q::default() });
    if let Some(q) = hit(name, 1.0) {
        return Some(q);
    }
    let mut cs = name.chars();
    let first = cs.next()?;
    let rest = cs.as_str();
    let p = PREFIX.iter().find(|p| p.0 == first)?;
    if PREFIXABLE.contains(&rest) { hit(rest, p.1) } else { None }
}
fn compound(s: &str) -> bool {
    s.contains('·') || s.contains('/')
}
fn join(a: &str, op: &str, b: &str) -> String {
    if op == "/" && compound(b) { format!("{a}/({b})") } else { format!("{a}{op}{b}") }
}

fn is_c(q: &Q) -> bool {
    q.im != 0.0 && !q.im.is_nan()
}
/// A complex number; a real one when its other part is only rounding.
fn cplx(v: f64, im: f64, d: Dims, h: Option<(String, f64)>) -> Q {
    let im = if !v.is_nan() && im.abs() > 1e-12 * v.abs().max(1.0) { im } else { 0.0 };
    Q { v, im, d, h, ..Q::default() }
}
fn mat(m: Mat) -> Q {
    Q { v: f64::NAN, m: Some(m), ..Q::default() }
}
fn real(q: &Q, what: &str) -> Res<f64> {
    if q.m.is_some() || is_c(q) || !same(&q.d, &Z) { Err(what.into()) } else { Ok(q.v) }
}
fn shape(m: &Mat) -> String {
    format!("{}×{}", m.len(), m[0].len())
}
fn mat_mul(a: &Mat, b: &Mat) -> Res<Mat> {
    if a[0].len() != b.len() {
        return Err(format!("can't multiply a {} matrix by a {}", shape(a), shape(b)));
    }
    Ok(a.iter().map(|r| (0..b[0].len()).map(|j| r.iter().zip(b).fold(0.0, |t, (x, row)| t + x * row[j])).collect()).collect())
}
/// Gauss-Jordan on [A | B]: A⁻¹B (none when A has no inverse), and det A along the way.
fn gauss(a: &Mat, b: &Mat) -> Res<(Option<Mat>, f64)> {
    let n = a.len();
    if a[0].len() != n {
        return Err(format!("a {} matrix is not square", shape(a)));
    }
    let mut rows: Mat = a.iter().zip(b).map(|(x, y)| [&x[..], &y[..]].concat()).collect();
    let mut det = 1.0;
    for c in 0..n {
        let p = (c + 1..n).fold(c, |p, r| if rows[r][c].abs() > rows[p][c].abs() { r } else { p });
        if rows[p][c].abs() < 1e-12 {
            return Ok((None, 0.0));
        }
        if p != c {
            rows.swap(p, c);
            det = -det;
        }
        let k = rows[c][c];
        det *= k;
        rows[c].iter_mut().for_each(|x| *x /= k);
        let lead = rows[c].clone();
        for (r, row) in rows.iter_mut().enumerate().filter(|(r, _)| *r != c) {
            let f = row[c];
            debug_assert!(r != c);
            row.iter_mut().zip(&lead).for_each(|(x, l)| *x -= f * l);
        }
    }
    Ok((Some(rows.into_iter().map(|mut r| r.split_off(n)).collect()), det))
}
fn eye(n: usize) -> Mat {
    (0..n).map(|i| (0..n).map(|j| f64::from(u8::from(i == j))).collect()).collect()
}
fn inverse(m: &Mat) -> Res<Mat> {
    gauss(m, &eye(m.len()))?.0.ok_or_else(|| "that matrix has no inverse (its determinant is 0)".into())
}
/// A \ b: the x that makes A x = b.
fn left_div(a: &Q, b: &Q) -> Res<Q> {
    let (Some(a), Some(b)) = (&a.m, &b.m) else { return Err("\\ solves A x = b for matrices A and b".into()) };
    if a.len() != b.len() {
        return Err(format!("can't solve a {} system for a {} right-hand side", shape(a), shape(b)));
    }
    gauss(a, b)?.0.map(mat).ok_or_else(|| "no single answer (the matrix's determinant is 0)".into())
}
fn transpose(a: &Q) -> Res<Q> {
    let m = a.m.as_ref().ok_or("ᵀ turns a matrix")?;
    Ok(mat((0..m[0].len()).map(|j| m.iter().map(|r| r[j]).collect()).collect()))
}

fn mul(a: &Q, b: &Q, div: bool) -> Res<Q> {
    match (&a.m, &b.m) {
        (Some(_), Some(_)) if div => return Err("divide by a matrix: use inv(B), or A \\ b".into()),
        (Some(x), Some(y)) => return Ok(mat(mat_mul(x, y)?)),
        (None, Some(_)) if div => return Err("divide by a matrix: use inv(B)".into()),
        (Some(m), None) | (None, Some(m)) => {
            let k = real(if a.m.is_some() { b } else { a }, "a matrix is multiplied by a plain number")?;
            return Ok(mat(m.iter().map(|r| r.iter().map(|x| if div { x / k } else { x * k }).collect()).collect()));
        }
        (None, None) => {}
    }
    let mut dm = a.d;
    for i in 0..5 {
        dm[i] += if div { -b.d[i] } else { b.d[i] };
    }
    let h = match (&a.h, &b.h) {
        _ if same(&dm, &Z) => None,
        (Some(x), Some(y)) => Some((join(&x.0, if div { "/" } else { "·" }, &y.0), if div { x.1 / y.1 } else { x.1 * y.1 })),
        (Some(x), None) => Some(x.clone()),
        (None, Some(y)) => Some(if div { (join("1", "/", &y.0), 1.0 / y.1) } else { y.clone() }),
        _ => None,
    };
    if is_c(a) || is_c(b) {
        let (x, y, u, w) = (a.v, a.im, b.v, b.im);
        let n = u * u + w * w;
        return Ok(if div { cplx((x * u + y * w) / n, (y * u - x * w) / n, dm, h) } else { cplx(x * u - y * w, x * w + y * u, dm, h) });
    }
    Ok(Q { v: if div { a.v / b.v } else { a.v * b.v }, d: dm, h, ..Q::default() })
}
fn add(a: &Q, b: &Q, sub: bool) -> Res<Q> {
    let (verb, to, sign) = if sub { ("subtract", "from", -1.0) } else { ("add", "to", 1.0) };
    match (&a.m, &b.m) {
        (Some(x), Some(y)) if shape(x) != shape(y) => return Err(format!("can't {verb} a {} matrix {to} a {}", shape(y), shape(x))),
        (Some(x), Some(y)) => return Ok(mat(x.iter().zip(y).map(|(r, s)| r.iter().zip(s).map(|(p, q)| p + sign * q).collect()).collect())),
        (None, None) => {}
        _ => return Err(format!("can't {verb} a number and a matrix")),
    }
    if !same(&a.d, &b.d) {
        return Err(format!("can't {verb} {} {to} {}", dim_str(&b.d), dim_str(&a.d)));
    }
    Ok(cplx(a.v + sign * b.v, a.im + sign * b.im, a.d, a.h.clone().or_else(|| b.h.clone())))
}
fn neg(a: Q) -> Q {
    match a.m {
        Some(m) => mat(m.into_iter().map(|r| r.into_iter().map(|x| -x).collect()).collect()),
        None => Q { v: -a.v, im: 0.0 - a.im, d: a.d, h: a.h, ..Q::default() }, // of several answers, the first; never -0, which is the other side of ln's cut
    }
}
fn cexp(z: &Q) -> Q {
    let r = z.v.exp();
    cplx(r * z.im.cos(), r * z.im.sin(), Z, None)
}
fn cln(z: &Q) -> Q {
    cplx(z.v.hypot(z.im).ln(), z.im.atan2(z.v), Z, None)
}
/// a^n for a whole n by repeated multiplying, so units carry; a matrix's -1 power is its inverse.
fn pow_int(a: &Q, n: f64) -> Res<Q> {
    if let (Some(m), true) = (&a.m, n < 0.0) {
        return pow_int(&mat(inverse(m)?), -n);
    }
    let (mut out, mut base, mut k) = (a.m.as_ref().map_or(plain(1.0), |m| mat(eye(m.len()))), a.clone(), n.abs() as u64);
    while k > 0 {
        if k & 1 == 1 { out = mul(&out, &base, false)?; }
        base = mul(&base, &base, false)?;
        k >>= 1;
    }
    if n < 0.0 { mul(&plain(1.0), &out, true) } else { Ok(out) }
}
fn pow(a: &Q, b: &Q) -> Res<Q> {
    if !same(&b.d, &Z) || b.m.is_some() {
        return Err("an exponent has no unit".into());
    }
    let whole = b.v.fract() == 0.0;
    if !is_c(b) && whole && (a.m.is_some() || is_c(a)) {
        return pow_int(a, b.v);
    }
    if a.m.is_some() {
        return Err("a matrix's power is a whole number".into());
    }
    if is_c(a) || is_c(b) || (a.v < 0.0 && !whole) {
        // complex, or a root of a negative number: through e^(b ln a)
        if !same(&a.d, &Z) {
            return Err("a complex power of a unit is not a unit".into());
        }
        return if a.v == 0.0 && !is_c(a) { Ok(plain(0.0)) } else { Ok(cexp(&mul(b, &cln(a), false)?)) };
    }
    let dm = a.d.map(|x| x * b.v);
    if dm.iter().any(|x| (x * 2.0 - (x * 2.0).round()).abs() > 1e-9) {
        return Err("that power of a unit is not a unit".into());
    }
    let h = match &a.h {
        Some(x) if whole && !same(&dm, &Z) => Some((format!("{}^{}", if compound(&x.0) { format!("({})", x.0) } else { x.0.clone() }, js(b.v)), x.1.powf(b.v))),
        _ => None,
    };
    let v = if a.v.abs() == 1.0 && !b.v.is_finite() { f64::NAN } else { a.v.powf(b.v) }; // as JavaScript has it
    Ok(Q { v, d: dm, h, ..Q::default() })
}

#[derive(Clone, PartialEq)]
enum K {
    N,
    Id,
    Op,
}
#[derive(Clone)]
struct Tok {
    k: K,
    s: String,
    n: f64,
}
fn op(s: &str) -> Tok {
    Tok { k: K::Op, s: s.into(), n: 0.0 }
}
fn tokens(src: &str) -> Res<Vec<Tok>> {
    static SLOPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bd/d([A-Za-z][A-Za-z0-9_]*)\s*\(").unwrap());
    let mut src = SLOPE.replace_all(src, " diff_${1}(").into_owned();
    for (sign, word) in [("∫", " int "), ("∞", " inf "), ("÷", "/"), ("−", "-"), ("π", " pi "), ("√", "sqrt"), ("⁻¹", "^-1")] {
        src = src.replace(sign, word); // the keypad's signs
    }
    let c: Vec<char> = src.chars().collect();
    let (mut i, mut out) = (0, Vec::new());
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(|x| x.is_ascii_digit())) {
            let st = i;
            while i < c.len() && c[i].is_ascii_digit() { i += 1; }
            if i < c.len() && c[i] == '.' { i += 1; while i < c.len() && c[i].is_ascii_digit() { i += 1; } }
            if i < c.len() && (c[i] == 'e' || c[i] == 'E') {
                let mut j = i + 1;
                if j < c.len() && (c[j] == '+' || c[j] == '-') { j += 1; }
                if j < c.len() && c[j].is_ascii_digit() { while j < c.len() && c[j].is_ascii_digit() { j += 1; } i = j; }
            }
            let s: String = c[st..i].iter().collect();
            out.push(Tok { k: K::N, n: s.parse().map_err(|_| format!("I don't understand \"{s}\""))?, s });
        } else if ch.is_ascii_alphabetic() || "_µΩ°".contains(ch) {
            let st = i;
            i += 1;
            while i < c.len() && (c[i].is_ascii_alphanumeric() || "_µΩ".contains(c[i])) { i += 1; }
            let s: String = c[st..i].iter().collect();
            out.push(Tok { k: K::Id, s: if s == "°" { "deg".into() } else { s }, n: 0.0 });
        } else if ch == '-' && c.get(i + 1) == Some(&'>') {
            i += 2;
            out.push(op("->"));
        } else if "-+*/^(),=·×²³[];\\ᵀ∠".contains(ch) {
            i += 1;
            out.push(op(&ch.to_string()));
        } else {
            let rest: String = c[i..].iter().collect();
            return Err(format!("I don't understand \"{}\"", rest.trim().chars().take(12).collect::<String>()));
        }
    }
    Ok(out)
}

struct P<'a> {
    i: usize,
    t: &'a [Tok],
    vars: &'a HashMap<String, Q>,
    deg: bool,
    /// Nesting of brackets and signs, so a line of 20,000 `(` is refused rather than overflowing the stack.
    depth: usize,
    /// How often a line's integrals, limits, slopes and solves worked out what is in them.
    steps: &'a Cell<u32>,
}
const MAX_DEPTH: usize = 100;
/// An integral in an integral in an integral could go on for hours.
const MAX_STEPS: u32 = 500_000;
/// f as a function of x: its value in SI, NaN where it is not a real number.
type Fx<'a> = &'a dyn Fn(f64) -> f64;

impl P<'_> {
    fn peek(&self, o: usize) -> Option<&Tok> {
        self.t.get(self.i + o)
    }
    fn is(&self, s: &str) -> bool {
        self.peek(0).is_some_and(|t| t.k == K::Op && t.s == s)
    }
    fn eat(&mut self, s: &str) -> bool {
        let y = self.is(s);
        if y { self.i += 1; }
        y
    }
    fn keyword(&self) -> bool {
        match (self.peek(0), self.peek(1)) {
            (Some(t), n) if t.k == K::Id => t.s == "to" || (t.s == "in" && n.is_some_and(|n| n.k == K::Id && n.s != "to")),
            _ => false,
        }
    }
    fn conv(&mut self) -> Res<(Q, Option<String>)> {
        let mut v = self.sum()?;
        let mut target = None;
        if self.is("->") || self.keyword() {
            self.i += 1;
            let start = self.i;
            let u = self.sum()?;
            let mut s = String::new();
            for (j, x) in self.t[start..self.i].iter().enumerate() {
                if j > 0 && x.k == K::Id && self.t[start + j - 1].k != K::Op { s.push('·'); }
                s += &x.s;
            }
            if !same(&u.d, &v.d) {
                return Err(format!("can't convert {} to {}", dim_str(&v.d), dim_str(&u.d)));
            }
            v.h = Some((s.clone(), u.v));
            target = Some(s);
        }
        Ok((v, target))
    }
    fn sum(&mut self) -> Res<Q> {
        let mut a = self.prod()?;
        loop {
            if self.eat("+") { let b = self.prod()?; a = add(&a, &b, false)?; }
            else if self.eat("-") { let b = self.prod()?; a = add(&a, &b, true)?; }
            else { return Ok(a); }
        }
    }
    fn prod(&mut self) -> Res<Q> {
        let mut a = self.impl_()?;
        loop {
            if self.eat("*") || self.eat("·") || self.eat("×") { let b = self.impl_()?; a = mul(&a, &b, false)?; }
            else if self.eat("/") { let b = self.impl_()?; a = mul(&a, &b, true)?; }
            else if self.eat("\\") { let b = self.impl_()?; a = left_div(&a, &b)?; }
            else if self.eat("∠") {
                let t = self.impl_()?;
                let ang = real(&t, "an angle is a plain number")? * if self.deg && t.h.is_none() { PI / 180.0 } else { 1.0 };
                let r = real(&a, "a phasor's size is a plain number")?;
                a = cplx(r * ang.cos(), r * ang.sin(), Z, None);
            }
            else { return Ok(a); }
        }
    }
    fn impl_(&mut self) -> Res<Q> {
        let mut a = self.unary()?;
        loop {
            let next = self.peek(0).is_some_and(|t| t.k == K::N || (t.k == K::Id && !self.keyword()) || (t.k == K::Op && t.s == "("));
            if !next { return Ok(a); }
            let b = self.pow_()?;
            a = mul(&a, &b, false)?;
        }
    }
    fn unary(&mut self) -> Res<Q> {
        if self.depth >= MAX_DEPTH { return Err("too deeply nested".into()); }
        self.depth += 1;
        let r = self.unary_();
        self.depth -= 1;
        r
    }
    fn unary_(&mut self) -> Res<Q> {
        if self.eat("-") { return Ok(neg(self.unary()?)); }
        if self.eat("+") { return self.unary(); }
        self.pow_()
    }
    fn pow_(&mut self) -> Res<Q> {
        let mut a = self.atom()?;
        loop {
            if self.eat("²") { a = pow(&a, &plain(2.0))?; }
            else if self.eat("³") { a = pow(&a, &plain(3.0))?; }
            else if self.eat("ᵀ") { a = transpose(&a)?; }
            else { return self.raised(a); }
        }
    }
    /// `a`, to the power that follows it if one does; `2^3^2` is `2^(3^2)`.
    fn raised(&mut self, a: Q) -> Res<Q> {
        if !self.eat("^") { return Ok(a); }
        if self.depth >= MAX_DEPTH { return Err("too deeply nested".into()); }
        self.depth += 1;
        let minus = self.eat("-");
        let base = self.atom()?;
        let e = self.raised(base)?;
        self.depth -= 1;
        pow(&a, &if minus { neg(e) } else { e })
    }
    fn atom(&mut self) -> Res<Q> {
        if self.depth >= MAX_DEPTH { return Err("too deeply nested".into()); }
        self.depth += 1;
        let r = self.atom_();
        self.depth -= 1;
        r
    }
    fn atom_(&mut self) -> Res<Q> {
        let t = self.peek(0).ok_or("the sum ends too soon")?.clone();
        self.i += 1;
        let name = t.s.as_str();
        if t.k == K::N { return Ok(plain(t.n)); }
        if t.k == K::Op && name == "(" { return self.closed(); }
        if t.k == K::Op && name == "[" { return self.matrix(); }
        if t.k != K::Id { return Err(format!("unexpected {name}")); }
        if self.is("(") {
            if ["diff", "int", "lim", "solve"].contains(&name) || name.strip_prefix("diff_").is_some_and(|v| !v.is_empty()) {
                let r = self.calculus(name);
                return if self.steps.get() > MAX_STEPS { Err("that takes too long to work out here".into()) } else { r };
            }
            if FNS.contains(&name) || QFNS.contains(&name) {
                self.i += 1;
                let a = self.closed()?;
                return if FNS.contains(&name) { self.function(name, a) } else { quantity_fn(name, &a, self.deg) };
            }
        }
        if let Some(v) = self.vars.get(name) { return Ok(v.clone()); }
        if name == "i" || name == "j" { return Ok(Q { im: 1.0, ..Q::default() }); } // unless a variable is called that
        if let Some(c) = CONSTS.iter().find(|c| c.0 == name) { return Ok(plain(c.1)); }
        unit(name).ok_or_else(|| format!("I don't know \"{name}\""))
    }
    /// What is in a bracket that was just opened, and past its end.
    fn closed(&mut self) -> Res<Q> {
        let (v, _) = self.conv()?;
        if self.eat(")") { Ok(v) } else { Err("missing )".into()) }
    }
    /// `[1, 2; 3, 4]`, past its `[`.
    fn matrix(&mut self) -> Res<Q> {
        let mut rows: Mat = vec![vec![]];
        while !(rows.len() == 1 && rows[0].is_empty() && self.eat("]")) {
            let x = real(&self.sum()?, "a matrix holds plain numbers")?;
            rows.last_mut().unwrap().push(x);
            if self.eat(",") { continue; }
            if self.eat(";") { rows.push(vec![]); continue; }
            if self.eat("]") { break; }
            return Err("missing ]".into());
        }
        if rows[0].is_empty() || rows.iter().any(|r| r.len() != rows[0].len()) { return Err("each row of a matrix needs as many numbers".into()); }
        Ok(mat(rows))
    }
    fn function(&self, name: &str, a: Q) -> Res<Q> {
        let f = |x: f64| match name {
            "sin" => x.sin(), "cos" => x.cos(), "tan" => x.tan(), "asin" => x.asin(), "acos" => x.acos(), "atan" => x.atan(),
            "abs" => x.abs(), "ln" => x.ln(), "log" | "log10" => x.log10(), "exp" => x.exp(), "floor" => x.floor(), "ceil" => x.ceil(),
            _ => (x + 0.5).floor(), // round, as JavaScript rounds
        };
        if name == "sqrt" { return pow(&a, &plain(0.5)); }
        if name == "abs" && is_c(&a) { return Ok(Q { v: a.v.hypot(a.im), im: 0.0, ..a }); }
        if a.m.is_some() { return Err(format!("{name} works on numbers, not a matrix")); }
        if name == "exp" && is_c(&a) { return Ok(cexp(&a)); }
        if name == "ln" && (is_c(&a) || (a.v < 0.0 && same(&a.d, &Z))) { return Ok(cln(&a)); }
        if is_c(&a) { return Err(format!("{name} needs a real number")); }
        if ["abs", "floor", "ceil", "round"].contains(&name) { return Ok(Q { v: f(a.v), roots: None, ..a }); }
        if !same(&a.d, &Z) { return Err(format!("{name} needs a plain number, not {}", dim_str(&a.d))); }
        let trig = ["sin", "cos", "tan"].contains(&name);
        let inv = ["asin", "acos", "atan"].contains(&name);
        Ok(plain(if trig && self.deg { f(a.v * PI / 180.0) } else if inv && self.deg { f(a.v) * 180.0 / PI } else { f(a.v) }))
    }

    /// A call's arguments as they are written, split at its own commas; past its ")".
    fn raw_args(&mut self) -> Res<Vec<Vec<Tok>>> {
        self.i += 1; // (
        let (mut out, mut depth) = (vec![vec![]], 0);
        loop {
            let t = self.peek(0).ok_or("missing )")?.clone();
            self.i += 1;
            let is = |s: &[&str]| t.k == K::Op && s.contains(&t.s.as_str());
            if is(&["(", "["]) { depth += 1; }
            if is(&[")", "]"]) {
                if depth == 0 { return Ok(out); }
                depth -= 1;
            }
            if depth == 0 && is(&[","]) { out.push(vec![]); } else { out.last_mut().unwrap().push(t); }
        }
    }
    fn run(&self, t: &[Tok], vars: &HashMap<String, Q>) -> Res<Q> {
        let mut p = P { i: 0, t, vars, deg: self.deg, depth: self.depth + 10, steps: self.steps };
        let (q, _) = p.conv()?;
        if p.i < t.len() { Err(format!("unexpected {}", t[p.i].s)) } else { Ok(q) }
    }
    /// `x = a` as a name and a value.
    fn at(&self, t: Option<&Vec<Tok>>) -> Res<Option<(String, Q)>> {
        match t.map(Vec::as_slice) {
            Some([n, eq, a @ ..]) if n.k == K::Id && eq.k == K::Op && eq.s == "=" => Ok(Some((n.s.clone(), self.run(a, self.vars)?))),
            _ => Ok(None),
        }
    }
    /// `body` as a function of `name`, which is in the units `d`.
    fn fx<'b>(&'b self, body: &'b [Tok], name: &'b str, d: Dims) -> impl Fn(f64) -> f64 + 'b {
        let vars = RefCell::new(self.vars.clone());
        move |v| {
            self.steps.set(self.steps.get().saturating_add(1));
            if self.steps.get() > MAX_STEPS { return f64::NAN; }
            vars.borrow_mut().insert(name.into(), Q { v, d, ..Q::default() });
            self.run(body, &vars.borrow()).ok().filter(|q| q.m.is_none() && !is_c(q)).map_or(f64::NAN, |q| q.v)
        }
    }
    fn units_of(&self, body: &[Tok], name: &str, v: f64, d: Dims) -> Res<Dims> {
        let mut vars = self.vars.clone();
        vars.insert(name.into(), Q { v, d, ..Q::default() });
        Ok(self.run(body, &vars)?.d)
    }
    /// diff, int, lim and solve, worked out numerically.
    fn calculus(&mut self, func: &str) -> Res<Q> {
        let args = self.raw_args()?;
        let (this, body) = (&*self, &args[0][..]);
        if body.is_empty() {
            return Err(match func {
                "diff" => "diff(f, x = 3): the slope of f there",
                "int" => "int(f, x, a, b): the area under f from a to b",
                "lim" => "lim(f, x = a): what f tends to",
                "solve" => "solve(lhs = rhs, x): every x that makes it true",
                _ => "d/dx(f): the slope of f at the x set above",
            }.into());
        }
        let named = args.get(1).and_then(|t| t.first()).filter(|t| t.k == K::Id).map_or("x", |t| t.s.as_str());
        let value = |i: usize| args.get(i).map(|t| this.run(t, this.vars)).transpose();
        let with = |a: Dims, b: Dims, sign: f64| -> Dims { std::array::from_fn(|i| a[i] + sign * b[i]) };
        if func.starts_with("diff") {
            let own = func.strip_prefix("diff_");
            let (name, at) = (own.unwrap_or(named), if own.is_some() { None } else { this.at(args.get(1))? });
            let x = match at { Some(a) => Some(a.1), None => value(2)?.or_else(|| this.vars.get(name).cloned()) };
            let x = x.ok_or_else(|| format!("set {name} first ({name} = 3 on a line above), or write diff(f, {name} = 3): the slope is worked out at a point"))?;
            if x.m.is_some() || is_c(&x) { return Err(format!("{name} must be a real number")); }
            let (f, a, h) = (this.fx(body, name, x.d), x.v, 1e-3 * x.v.abs().max(1.0));
            let v = (8.0 * (f(a + h) - f(a - h)) - (f(a + 2.0 * h) - f(a - 2.0 * h))) / (12.0 * h);
            // How much steeper it is on the right than on the left goes to nothing close by, unless there is a pole, a jump or a corner.
            let fa = f(a);
            let turn = |h: f64| (f(a + h) - 2.0 * fa + f(a - h)).abs();
            let near = turn(h / 100.0);
            if !v.is_finite() || !fa.is_finite() || (near * 200.0 > turn(h) && near > 1e-8 * fa.abs()) { return Err(format!("no slope at {name} = {}", trim(a))); }
            return Ok(Q { v: precision(v, 10), d: with(this.units_of(body, name, a, x.d)?, x.d, -1.0), ..Q::default() });
        }
        if func == "int" {
            let (Some(a), Some(b)) = (value(2).and_then(|a| if args.len() < 4 { Ok(None) } else { Ok(a) })?, value(3)?) else {
                return Err("int(f, x, a, b): the integral of f from x = a to b".into());
            };
            let u = if a.v.is_finite() { a.d } else { b.d };
            if a.v.is_finite() && b.v.is_finite() && !same(&a.d, &b.d) { return Err("the two ends need the same unit".into()); }
            let mid = match (a.v.is_finite(), b.v.is_finite()) { (true, true) => (a.v + b.v) / 2.0, (true, false) => a.v + 1.0, (false, true) => b.v - 1.0, _ => 0.0 };
            let v = integrate(&this.fx(body, named, u), a.v, b.v)?;
            return Ok(Q { v, d: with(this.units_of(body, named, mid, u)?, u, 1.0), ..Q::default() });
        }
        if func == "lim" {
            let at = match this.at(args.get(1))? { Some((_, a)) => Some(a), None => value(2)? };
            let a = at.ok_or("lim(f, x = a): where should x go?")?;
            let v = round12(limit(&this.fx(body, named, a.d), a.v)?);
            let d = if a.v.is_finite() { this.units_of(body, named, a.v + 1e-3 * (1.0 + a.v.abs()), a.d)? } else { Z };
            return Ok(Q { v, d, ..Q::default() });
        }
        // solve: lhs = rhs (or f, which is f = 0)
        let count = |t: &[Tok], s: &str| t.iter().filter(|x| x.s == s).count();
        let eq = (0..body.len()).find(|&i| body[i].k == K::Op && body[i].s == "=" && count(&body[..i], "(") == count(&body[..i], ")"));
        let g = match eq {
            Some(i) => [&[op("(")], &body[..i], &[op(")"), op("-"), op("(")], &body[i + 1..], &[op(")")]].concat(),
            None => body.to_vec(),
        };
        let (lo, hi) = (value(2)?.unwrap_or(plain(-1000.0)), value(3)?.unwrap_or(plain(1000.0)));
        let (a, b) = if lo.v <= hi.v { (lo, hi) } else { (hi, lo) };
        this.units_of(&g, named, a.v + (b.v - a.v) * 0.37, a.d)?; // an unknown name or a unit that doesn't fit says so, rather than "no answer"
        let mut xs: Vec<f64> = roots_in(&this.fx(&g, named, a.d), a.v, b.v).into_iter().map(round12).collect();
        let Some(&first) = xs.first() else { return Err(format!("no real {named} between {} and {} makes it true", trim(a.v), trim(b.v))) };
        let more = xs.len().saturating_sub(8);
        let mut v = first;
        if more > 0 {
            xs.sort_by(|p, q| p.abs().total_cmp(&q.abs()));
            xs.truncate(8);
            xs.sort_by(f64::total_cmp);
            v = xs[0];
        }
        Ok(Q { v, d: a.d, roots: (xs.len() > 1).then(|| (named.to_string(), xs, more)), ..Q::default() })
    }
}

/// The functions of a complex number, a matrix or a list.
fn quantity_fn(name: &str, a: &Q, deg: bool) -> Res<Q> {
    let of = |v: f64| Q { v, d: a.d, h: a.h.clone(), ..Q::default() };
    let matrix = || a.m.as_ref().ok_or_else(|| format!("{name} needs a matrix"));
    match name {
        "re" => return Ok(of(a.v)),
        "im" => return Ok(of(a.im)),
        "conj" => return Ok(cplx(a.v, -a.im, a.d, a.h.clone())),
        "arg" => return Ok(plain(a.im.atan2(a.v) * if deg { 180.0 / PI } else { 1.0 })),
        "transpose" => return transpose(a),
        "inv" => return match &a.m { Some(m) => Ok(mat(inverse(m)?)), None => mul(&plain(1.0), a, true) },
        "det" => return Ok(plain({ let m = matrix()?; gauss(m, &vec![vec![]; m.len()])?.1 })),
        "trace" => return Ok(plain(matrix()?.iter().enumerate().map(|(i, r)| r.get(i).copied().unwrap_or(0.0)).sum())),
        _ => {}
    }
    let mut l: Vec<f64> = a.m.as_ref().ok_or_else(|| format!("{name} takes a list: {name}([1, 2, 3])"))?.concat();
    let n = l.len();
    let total = l.iter().fold(0.0, |t, x| t + x);
    let mean = total / n as f64;
    Ok(plain(match name {
        "sum" => total,
        "mean" => mean,
        "median" => { l.sort_by(f64::total_cmp); if n % 2 == 1 { l[n / 2] } else { (l[n / 2 - 1] + l[n / 2]) / 2.0 } }
        "std" if n < 2 => return Err("std needs two numbers or more".into()),
        "std" => (l.iter().fold(0.0, |t, x| t + (x - mean).powi(2)) / (n - 1) as f64).sqrt(), // the sample's
        _ if l.iter().any(|x| x.is_nan()) => f64::NAN,
        "min" => l.into_iter().fold(f64::INFINITY, f64::min),
        _ => l.into_iter().fold(f64::NEG_INFINITY, f64::max),
    }))
}

// Adaptive Gauss–Kronrod (7/15 points): neither rule evaluates the ends, so 1/sqrt(x) from 0 still integrates.
const XGK: [f64; 7] = [0.991455371120812639, 0.949107912342758525, 0.864864423359769073, 0.741531185599394440, 0.586087235467691130, 0.405845151377397167, 0.207784955007898468];
const WGK: [f64; 8] = [0.022935322010529225, 0.063092092629978553, 0.104790010322250184, 0.140653259715525919, 0.169004726639267903, 0.190350578064785410, 0.204432940075298892, 0.209482141084727828];
const WG: [f64; 4] = [0.129484966168869693, 0.279705391489276668, 0.381830050505118945, 0.417959183673469388];
type Fallible<'a> = &'a dyn Fn(f64) -> Res<f64>;
fn gk15(f: Fallible, a: f64, b: f64) -> Res<(f64, f64)> {
    let (c, h) = ((a + b) / 2.0, (b - a) / 2.0);
    let fc = f(c)?;
    let (mut k, mut g) = (fc * WGK[7], fc * WG[3]);
    for i in 0..7 {
        let dx = h * XGK[i];
        let s = f(c - dx)? + f(c + dx)?;
        k += WGK[i] * s;
        if i % 2 == 1 { g += WG[(i - 1) / 2] * s; }
    }
    Ok((k * h, ((k - g) * h).abs()))
}
const ENDLESS: &str = "the integral did not settle: is it finite over that range?";
fn integrate(f: Fx, a: f64, b: f64) -> Res<f64> {
    if a == b { return Ok(0.0); }
    if a > b { return Ok(-integrate(f, b, a)?); }
    let past = |t: f64| t / (1.0 - t);
    let slope = |t: f64| (1.0 - t) * (1.0 - t);
    match (a.is_finite(), b.is_finite()) {
        (false, false) => return integrate(&|t| { let d = 1.0 - t * t; f(t / d) * (1.0 + t * t) / (d * d) }, -1.0, 1.0),
        (_, false) => return integrate(&|t| f(a + past(t)) / slope(t), 0.0, 1.0),
        (false, _) => return Ok(-integrate(&|t| f(b - past(t)) / slope(t), 0.0, 1.0)?),
        _ => {}
    }
    let evals = Cell::new(0u32);
    let g = |x: f64| {
        evals.set(evals.get() + 1);
        if evals.get() > 60_000 { return Err(ENDLESS.to_string()); }
        let y = f(x);
        if y.is_finite() { Ok(y) } else { Err(format!("the integrand is not finite at {}", trim(x))) }
    };
    fn rec(g: Fallible, lo: f64, hi: f64, (whole, err): (f64, f64), tol: f64, lost: f64, depth: usize) -> Res<f64> {
        if err <= tol { return Ok(whole); }
        if depth > 40 { return if err > lost { Err(ENDLESS.into()) } else { Ok(whole) }; }
        let m = (lo + hi) / 2.0;
        let (l, r) = (gk15(g, lo, m)?, gk15(g, m, hi)?);
        Ok(rec(g, lo, m, l, tol / 2.0, lost, depth + 1)? + rec(g, m, hi, r, tol / 2.0, lost, depth + 1)?)
    }
    let whole = gk15(&g, a, b)?;
    let lost = 1e-3 * (whole.0.abs() + whole.1); // beside a pole a slice counts as much however thin it is
    rec(&g, a, b, whole, (1e-11 * whole.0.abs()).max(1e-13), lost, 0)
}
/// Brent's method between a and b, where f changes sign.
fn brent(f: Fx, mut a: f64, mut b: f64, mut fa: f64, mut fb: f64) -> f64 {
    if fa == 0.0 { return a; }
    if fb == 0.0 { return b; }
    let (mut c, mut fc, mut d) = (a, fa, b - a);
    let mut e = d;
    for _ in 0..200 {
        if fb * fc > 0.0 { (c, fc, d, e) = (a, fa, b - a, b - a); }
        if fc.abs() < fb.abs() { (a, b, c) = (b, c, b); (fa, fb, fc) = (fb, fc, fb); }
        let (tol, m) = (2e-16 * b.abs() + 1e-300, (c - b) / 2.0);
        if m.abs() <= tol || fb == 0.0 { return b; }
        if e.abs() >= tol && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (mut p, mut q) = if a == c { (2.0 * m * s, 1.0 - s) } else {
                let (qq, r) = (fa / fc, fb / fc);
                (s * (2.0 * m * qq * (qq - r) - (b - a) * (r - 1.0)), (qq - 1.0) * (r - 1.0) * (s - 1.0))
            };
            if p > 0.0 { q = -q; } else { p = -p; }
            if 2.0 * p < (3.0 * m * q - (tol * q).abs()).min((e * q).abs()) { e = d; d = p / q; } else { d = m; e = d; }
        } else { d = m; e = d; }
        (a, fa) = (b, fb);
        b += if d.abs() > tol { d } else if m > 0.0 { tol } else { -tol };
        fb = f(b);
    }
    b
}
/// Every real root of f in [lo, hi]: a linear grid and a logarithmic one about zero, Brent on each sign change; a pole is
/// thrown out, a touching root polished with Newton.
fn roots_in(f: Fx, lo: f64, hi: f64) -> Vec<f64> {
    let mut xs: Vec<f64> = (0..=1200).map(|i| lo + (hi - lo) * f64::from(i) / 1200.0).collect();
    for sign in [-1.0, 1.0] {
        xs.extend((0..=120).map(|k| sign * 10f64.powf(-8.0 + f64::from(k) * 0.125)).filter(|x| *x > lo && *x < hi));
    }
    xs.sort_by(f64::total_cmp);
    let ys: Vec<f64> = xs.iter().map(|x| f(*x)).collect();
    let scale = ys.iter().filter(|y| y.is_finite()).fold(0.0, |s: f64, y| s.max(y.abs()));
    let scale = if scale == 0.0 { 1.0 } else { scale };
    let small = 1e-9 * scale;
    let mut out: Vec<f64> = vec![];
    let mut keep = |x: f64| {
        let is_root = f(x).abs() <= (1e-7 * scale).max(1e-12);
        if is_root && !out.iter().any(|r| (r - x).abs() <= 1e-7 * (1.0 + x.abs())) { out.push(x); }
    };
    for i in 0..xs.len() - 1 {
        let (y0, y1) = (ys[i], ys[i + 1]);
        if !y0.is_finite() || !y1.is_finite() { continue; }
        if y0 == 0.0 { keep(xs[i]); continue; }
        if y0 * y1 < 0.0 { keep(brent(f, xs[i], xs[i + 1], y0, y1)); }
        else if i > 0 && y0.abs() < small * 1e3 && y0.abs() <= ys[i - 1].abs() && y0.abs() <= y1.abs() {
            let mut x = xs[i];
            for _ in 0..60 {
                let h = 1e-7 * (1.0 + x.abs());
                let (fx, d) = (f(x), (f(x + h) - f(x - h)) / (2.0 * h));
                if d == 0.0 || !d.is_finite() { break; }
                let nx = x - fx / d;
                let done = (nx - x).abs() < 1e-14 * (1.0 + x.abs());
                x = nx;
                if done { break; }
            }
            keep(x);
        }
    }
    if ys.last() == Some(&0.0) { keep(xs[xs.len() - 1]); }
    out.sort_by(f64::total_cmp);
    out
}
/// The limit of f at a (±∞ too), from both sides, with Aitken's Δ² on the tail.
fn limit(f: Fx, a: f64) -> Res<f64> {
    let settle = |seq: Vec<f64>| {
        let v: Vec<f64> = seq.into_iter().map(f).filter(|y| y.is_finite()).collect();
        let [.., p, q, r] = v[..] else { return f64::NAN };
        let den = r - 2.0 * q + p;
        let acc = if den.abs() > 1e-300 { r - ((r - q) * (r - q)) / den } else { r };
        if r.abs() > 1e12 && r.abs() > q.abs() * 5.0 { return if r > 0.0 { f64::INFINITY } else { f64::NEG_INFINITY }; }
        if acc.is_finite() && (acc - r).abs() <= 1e-4 * (1.0 + r.abs()) { acc } else { r }
    };
    if !a.is_finite() { return Ok(settle([2, 4, 6, 8, 10, 12].map(|k| if a > 0.0 { 1.0 } else { -1.0 } * 10f64.powi(k)).to_vec())); }
    let side = |sign: f64| settle([1e-2, 1e-3, 1e-4, 1e-5, 1e-6, 1e-7].map(|h| a + sign * h * (1.0 + a.abs())).to_vec());
    let (right, left) = (side(1.0), side(-1.0));
    if left == right || (left - right).abs() <= 1e-5 * (1.0 + left.abs() + right.abs()) {
        return Ok(if left.is_finite() { (left + right) / 2.0 } else { left });
    }
    Err(format!("the limit differs from each side: {} from below, {} from above", trim(left), trim(right)))
}
fn round12(x: f64) -> f64 {
    let r = (x + 0.5).floor();
    if (x - r).abs() < 1e-10 * (1.0 + x.abs()) { r } else { x }
}

/// `v` to `p` significant digits, as JavaScript's toPrecision: one that falls just between two goes up.
fn precision(v: f64, p: usize) -> f64 {
    if v == 0.0 || !v.is_finite() { return v; }
    let long = format!("{:.*e}", p + 25, v.abs());
    let between = long.split_once('e').is_some_and(|(m, _)| m[p + 1..].starts_with('5') && m[p + 2..].bytes().all(|b| b == b'0'));
    let near = if between { v.abs() * (1.0 + 1e-14) } else { v.abs() };
    format!("{:.*e}", p - 1, near).parse::<f64>().unwrap_or(near).copysign(v)
}
/// A number as JavaScript writes it.
fn js(v: f64) -> String {
    if v == 0.0 { return "0".into(); }
    if v.is_infinite() { return if v > 0.0 { "Infinity" } else { "-Infinity" }.into(); }
    if v.is_nan() || (1e-6..1e21).contains(&v.abs()) { return format!("{v}"); }
    let s = format!("{v:e}");
    if v.abs() >= 1.0 { s.replace('e', "e+") } else { s }
}
fn trim(v: f64) -> String {
    js(precision(v, 6))
}
fn base_pow(i: usize, e: f64) -> String {
    if e.abs() == 1.0 { BASE[i].to_string() } else { format!("{}^{}", BASE[i], js(e.abs())) }
}
fn fmt_q(q: &Q, target: Option<&str>) -> String {
    if let Some((name, xs, more)) = &q.roots {
        let xs: Vec<String> = xs.iter().map(|x| fmt_q(&Q { v: *x, d: q.d, h: q.h.clone(), ..Q::default() }, target)).collect();
        return format!("{name} = {}{}", xs.join(", "), if *more > 0 { format!(" (+{more} more)") } else { String::new() });
    }
    if let Some(m) = &q.m {
        return format!("[{}]", m.iter().map(|r| r.iter().map(|x| trim(*x)).collect::<Vec<_>>().join(", ")).collect::<Vec<_>>().join("; "));
    }
    if is_c(q) {
        let f = q.h.as_ref().map_or(1.0, |h| h.1);
        let (re, im) = (q.v / f, q.im / f);
        let body = if re.abs() < 1e-12 * im.abs() { format!("{}i", trim(im)) } else { format!("{} {} {}i", trim(re), if im < 0.0 { "−" } else { "+" }, trim(im.abs())) };
        if same(&q.d, &Z) { return body; }
        return format!("({body}) {}", target.map(str::to_string).or(q.h.as_ref().map(|h| h.0.clone())).unwrap_or_else(|| dim_str(&q.d)));
    }
    if same(&q.d, &Z) && target.is_none() { return trim(q.v); }
    if let Some((s, f)) = &q.h { return format!("{} {}", trim(q.v / f), target.unwrap_or(s)); }
    for (sym, name) in NAMED {
        if unit_row(name).is_some_and(|(_, dm)| same(&dm, &q.d)) {
            let a = q.v.abs();
            let (p, k) = if a >= 1e9 { ("G", 1e9) } else if a >= 1e6 { ("M", 1e6) } else if a >= 1e3 { ("k", 1e3) } else if a == 0.0 || a >= 1.0 { ("", 1.0) } else if a >= 1e-3 { ("m", 1e-3) } else if a >= 1e-6 { ("µ", 1e-6) } else { ("n", 1e-9) };
            return format!("{} {p}{sym}", trim(q.v / k));
        }
    }
    let num: Vec<String> = q.d.iter().enumerate().filter(|(_, e)| **e > 0.0).map(|(i, e)| base_pow(i, *e)).collect();
    let den: Vec<String> = q.d.iter().enumerate().filter(|(_, e)| **e < 0.0).map(|(i, e)| base_pow(i, *e)).collect();
    let (n, dn) = (num.join("·"), den.join("·"));
    format!("{} {}{}", trim(q.v), if n.is_empty() { "1" } else { &n }, if dn.is_empty() { String::new() } else if dn.contains('·') { format!("/({dn})") } else { format!("/{dn}") })
}

/// A worksheet, a line at a time: `name = sum` keeps a variable for the lines below; `ans` is the last answer; `#` starts a comment.
/// Each line gives `{src, out, err?}`.
pub fn lines(text: &str) -> Vec<serde_json::Value> {
    let mut vars: HashMap<String, Q> = HashMap::new();
    text.split('\n').map(|src| {
        let note = src.match_indices('#').map(|(i, _)| i).find(|i| src[..*i].ends_with(char::is_whitespace));
        let line = note.map_or(src, |i| &src[..i]).trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") { return serde_json::json!({ "src": src, "out": "" }); }
        let run = || -> Res<(Option<String>, String, Q)> {
            let t = tokens(line)?;
            let name = if t.len() > 1 && t[0].k == K::Id && t[1].k == K::Op && t[1].s == "=" { Some(t[0].s.clone()) } else { None };
            if let Some(n) = &name {
                if FNS.contains(&n.as_str()) || CONSTS.iter().any(|c| c.0 == n) { return Err(format!("{n} is already a name")); }
            }
            let mut p = P { i: if name.is_some() { 2 } else { 0 }, t: &t, vars: &vars, deg: false, depth: 0, steps: &Cell::new(0) };
            let (q, target) = p.conv()?;
            if p.i < t.len() { return Err(format!("unexpected {}", t[p.i].s)); }
            Ok((name, fmt_q(&q, target.as_deref()), q))
        };
        match run() {
            Ok((name, out, q)) => {
                vars.insert("ans".into(), q.clone());
                if let Some(n) = name { vars.insert(n, q); }
                serde_json::json!({ "src": src, "out": out })
            }
            Err(e) => serde_json::json!({ "src": src, "out": "", "err": e }),
        }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::lines;
    fn out(t: &str) -> Vec<String> {
        lines(t).iter().map(|l| l["err"].as_str().map(|e| format!("! {e}")).unwrap_or_else(|| l["out"].as_str().unwrap().to_string())).collect()
    }
    #[test]
    fn a_deeply_nested_line_is_an_error_not_a_crash() {
        for src in ["(".repeat(20000), "-".repeat(50000) + "1", "sin(".repeat(5000), "2^".repeat(100000) + "1", "(".repeat(90) + "1" + &")".repeat(90)] {
            let r = lines(&src);
            assert!(r[0]["err"].is_string() || r[0]["out"] == "1", "{}", &src[..10]);
        }
    }

    #[test]
    fn sums_convert_and_check_their_units() {
        assert_eq!(out("5 km + 300 m"), ["5.3 km"]);
        assert_eq!(out("1 h to min"), ["60 min"]);
        assert_eq!(out("F = 2 kN\nM = F*3 m"), ["2 kN", "6 kN·m"]);
        assert_eq!(out("5 m + 3 s"), ["! can't add s to m"]);
        assert_eq!(out("2 N * 3 m"), ["6 N·m"]);
        assert_eq!(out("sin(30)\n2^-2\n1/2 m"), ["-0.988032", "0.25", "0.5 1/m"]);
        assert_eq!(out("10 m / 2 s\n# note\n"), ["5 m/s", "", ""]);
    }

    #[test]
    fn exponents_inside_exponents_are_read_once() {
        let deep = (0..28).fold("1".to_string(), |s, _| format!("1^({s})^1"));
        let (done, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(out(&deep)));
        assert_eq!(answer.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), ["1"]);
        assert_eq!(out("2^3^2\n2^-3^2\n2^(1+1)^3"), ["512", "0.00195313", "256"]);
    }

    /// The board's calculator (`src/lib/calc.ts`) is held to the same file by scripts/calc.test.mjs.
    #[test]
    fn the_boards_calculator_and_this_one_answer_alike() {
        let sheets: Vec<Vec<(String, String)>> = serde_json::from_str(include_str!("../../src/lib/calc-cases.json")).unwrap();
        let mut wrong = Vec::new();
        for sheet in &sheets {
            let (sums, want): (Vec<&str>, Vec<&str>) = sheet.iter().map(|(a, b)| (a.as_str(), b.as_str())).unzip();
            let got: Vec<String> = lines(&sums.join("\n")).iter().map(|l| l["err"].as_str().or(l["out"].as_str()).unwrap().to_string()).collect();
            wrong.extend(sums.iter().zip(&got).zip(&want).filter(|((_, g), w)| g != *w).map(|((s, g), w)| format!("{s}: {g}, not {w}")));
        }
        assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
    }

    #[test]
    fn a_line_that_would_take_hours_is_given_up() {
        let t = std::time::Instant::now();
        let r = out("int(int(int(int(sin(a b c x), x, 0, 9), a, 0, 9), b, 0, 9), c, 0, 9)\n1 + 1");
        assert_eq!(r, ["! that takes too long to work out here", "2"]);
        assert!(t.elapsed().as_secs() < 60, "{:?}", t.elapsed());
    }
}

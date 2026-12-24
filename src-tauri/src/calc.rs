//! The units calculator for the API and agents: a port of `src/lib/calc.ts` (the board's calculator), same sums,
//! same answers. `5 km + 300 m` is `5.3 km`; `F = 2 kN` then `M = F*3 m` is `6 kN·m`; `1 h to min` is `60 min`.
//! shortcut: two copies of the evaluator (this and the TypeScript one); keep their tests in step, or call this one from the UI.

use std::collections::HashMap;

type Dims = [f64; 5]; // m, kg, s, A, K
const Z: Dims = [0.0; 5];
const BASE: [&str; 5] = ["m", "kg", "s", "A", "K"];

#[derive(Clone, Debug)]
struct Q {
    v: f64,
    d: Dims,
    h: Option<(String, f64)>, // how the answer is written: a symbol and its size in SI
}

const fn d(m: i8, kg: i8, s: i8, a: i8, k: i8) -> [i8; 5] {
    [m, kg, s, a, k]
}
fn dims(x: [i8; 5]) -> Dims {
    [x[0] as f64, x[1] as f64, x[2] as f64, x[3] as f64, x[4] as f64]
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

fn same(a: &Dims, b: &Dims) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}
fn dim_str(x: &Dims) -> String {
    let s: Vec<String> = x.iter().enumerate().filter(|(_, e)| **e != 0.0).map(|(i, e)| if *e == 1.0 { BASE[i].to_string() } else { format!("{}^{}", BASE[i], e) }).collect();
    if s.is_empty() { "a plain number".into() } else { s.join("·") }
}
fn plain(v: f64) -> Q {
    Q { v, d: Z, h: None }
}
fn unit_row(n: &str) -> Option<(f64, Dims)> {
    UNITS.iter().find(|u| u.0 == n).map(|u| (u.1, dims(u.2)))
}
fn unit(name: &str) -> Option<Q> {
    let hit = |n: &str, k: f64| unit_row(n).map(|(f, dm)| Q { v: f * k, d: dm, h: Some((name.to_string(), f * k)) });
    if let Some(q) = hit(name, 1.0) {
        return Some(q);
    }
    let mut cs = name.chars();
    let first = cs.next()?;
    let rest = cs.as_str();
    let p = PREFIX.iter().find(|p| p.0 == first)?;
    if !rest.is_empty() && PREFIXABLE.contains(&rest) { hit(rest, p.1) } else { None }
}
fn complex(s: &str) -> bool {
    s.contains('·') || s.contains('/')
}
fn join(a: &str, op: &str, b: &str) -> String {
    if op == "/" && complex(b) { format!("{a}/({b})") } else { format!("{a}{op}{b}") }
}
fn mul(a: &Q, b: &Q, div: bool) -> Q {
    let mut dm = a.d;
    for i in 0..5 {
        dm[i] += if div { -b.d[i] } else { b.d[i] };
    }
    let h = match (&a.h, &b.h) {
        (Some(x), Some(y)) => Some((join(&x.0, if div { "/" } else { "·" }, &y.0), if div { x.1 / y.1 } else { x.1 * y.1 })),
        (Some(x), None) => Some(x.clone()),
        (None, Some(y)) => Some(if div { (join("1", "/", &y.0), 1.0 / y.1) } else { y.clone() }),
        _ => None,
    };
    Q { v: if div { a.v / b.v } else { a.v * b.v }, d: dm, h: if same(&dm, &Z) { None } else { h } }
}
fn add(a: &Q, b: &Q, sub: bool) -> Result<Q, String> {
    if !same(&a.d, &b.d) {
        return Err(format!("can't {} {} {} {}", if sub { "subtract" } else { "add" }, dim_str(&b.d), if sub { "from" } else { "to" }, dim_str(&a.d)));
    }
    Ok(Q { v: if sub { a.v - b.v } else { a.v + b.v }, d: a.d, h: a.h.clone().or_else(|| b.h.clone()) })
}
fn pow(a: &Q, b: &Q) -> Result<Q, String> {
    if !same(&b.d, &Z) {
        return Err("an exponent has no unit".into());
    }
    let dm = a.d.map(|x| x * b.v);
    if dm.iter().any(|x| (x * 2.0 - (x * 2.0).round()).abs() > 1e-9) {
        return Err("that power of a unit is not a unit".into());
    }
    let h = match &a.h {
        Some(x) if b.v.fract() == 0.0 && !same(&dm, &Z) => Some((format!("{}^{}", if complex(&x.0) { format!("({})", x.0) } else { x.0.clone() }, b.v), x.1.powf(b.v))),
        _ => None,
    };
    Ok(Q { v: a.v.powf(b.v), d: dm, h })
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
fn tokens(src: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = src.chars().collect();
    let (mut i, mut out) = (0, Vec::new());
    let idc = |ch: char| ch.is_ascii_alphanumeric() || ch == '_' || ch == 'µ' || ch == 'Ω';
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
        } else if ch == '°' {
            i += 1;
            out.push(Tok { k: K::Id, s: "deg".into(), n: 0.0 });
        } else if ch.is_ascii_alphabetic() || ch == '_' || ch == 'µ' || ch == 'Ω' {
            let st = i;
            while i < c.len() && idc(c[i]) { i += 1; }
            out.push(Tok { k: K::Id, s: c[st..i].iter().collect(), n: 0.0 });
        } else if ch == '-' && c.get(i + 1) == Some(&'>') {
            i += 2;
            out.push(Tok { k: K::Op, s: "->".into(), n: 0.0 });
        } else if "-+*/^(),=·×²³".contains(ch) {
            i += 1;
            out.push(Tok { k: K::Op, s: ch.to_string(), n: 0.0 });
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
}
const MAX_DEPTH: usize = 100;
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
    fn conv(&mut self) -> Result<(Q, Option<String>), String> {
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
    fn sum(&mut self) -> Result<Q, String> {
        let mut a = self.prod()?;
        loop {
            if self.eat("+") { let b = self.prod()?; a = add(&a, &b, false)?; }
            else if self.eat("-") { let b = self.prod()?; a = add(&a, &b, true)?; }
            else { return Ok(a); }
        }
    }
    fn prod(&mut self) -> Result<Q, String> {
        let mut a = self.impl_()?;
        loop {
            if self.eat("*") || self.eat("·") || self.eat("×") { let b = self.impl_()?; a = mul(&a, &b, false); }
            else if self.eat("/") { let b = self.impl_()?; a = mul(&a, &b, true); }
            else { return Ok(a); }
        }
    }
    fn impl_(&mut self) -> Result<Q, String> {
        let mut a = self.unary()?;
        loop {
            let next = self.peek(0).is_some_and(|t| t.k == K::N || (t.k == K::Id && !self.keyword()) || (t.k == K::Op && t.s == "("));
            if !next { return Ok(a); }
            let b = self.pow_()?;
            a = mul(&a, &b, false);
        }
    }
    fn unary(&mut self) -> Result<Q, String> {
        if self.depth >= MAX_DEPTH { return Err("too deeply nested".into()); }
        self.depth += 1;
        let r = self.unary_();
        self.depth -= 1;
        r
    }
    fn unary_(&mut self) -> Result<Q, String> {
        if self.eat("-") { let mut a = self.unary()?; a.v = -a.v; return Ok(a); }
        if self.eat("+") { return self.unary(); }
        self.pow_()
    }
    fn pow_(&mut self) -> Result<Q, String> {
        let mut a = self.atom()?;
        for (sup, n) in [("²", 2.0), ("³", 3.0)] {
            while self.eat(sup) { a = pow(&a, &plain(n))?; }
        }
        self.raised(a)
    }
    /// `a`, to the power that follows it if one does; `2^3^2` is `2^(3^2)`.
    fn raised(&mut self, a: Q) -> Result<Q, String> {
        if !self.eat("^") { return Ok(a); }
        if self.depth >= MAX_DEPTH { return Err("too deeply nested".into()); }
        self.depth += 1;
        let neg = self.eat("-");
        let base = self.atom()?;
        let mut e = self.raised(base)?;
        self.depth -= 1;
        if neg { e.v = -e.v; }
        pow(&a, &e)
    }
    fn atom(&mut self) -> Result<Q, String> {
        if self.depth >= MAX_DEPTH { return Err("too deeply nested".into()); }
        self.depth += 1;
        let r = self.atom_();
        self.depth -= 1;
        r
    }
    fn atom_(&mut self) -> Result<Q, String> {
        let t = self.peek(0).ok_or("the sum ends too soon")?.clone();
        self.i += 1;
        if t.k == K::N { return Ok(plain(t.n)); }
        if t.k == K::Op && t.s == "(" {
            let (v, _) = self.conv()?;
            if !self.eat(")") { return Err("missing )".into()); }
            return Ok(v);
        }
        if t.k != K::Id { return Err(format!("unexpected {}", t.s)); }
        if FNS.contains(&t.s.as_str()) && self.is("(") {
            self.i += 1;
            let (a, _) = self.conv()?;
            if !self.eat(")") { return Err("missing )".into()); }
            let f = |x: f64| match t.s.as_str() {
                "sin" => x.sin(), "cos" => x.cos(), "tan" => x.tan(), "asin" => x.asin(), "acos" => x.acos(), "atan" => x.atan(),
                "abs" => x.abs(), "ln" => x.ln(), "log" | "log10" => x.log10(), "exp" => x.exp(), "floor" => x.floor(), "ceil" => x.ceil(),
                _ => (x + 0.5).floor(), // round, as JavaScript rounds
            };
            if t.s == "sqrt" { return pow(&a, &plain(0.5)); }
            if ["abs", "floor", "ceil", "round"].contains(&t.s.as_str()) { return Ok(Q { v: f(a.v), ..a }); }
            if !same(&a.d, &Z) { return Err(format!("{} needs a plain number, not {}", t.s, dim_str(&a.d))); }
            let trig = ["sin", "cos", "tan"].contains(&t.s.as_str());
            let inv = ["asin", "acos", "atan"].contains(&t.s.as_str());
            return Ok(plain(if trig && self.deg { f(a.v * PI / 180.0) } else if inv && self.deg { f(a.v) * 180.0 / PI } else { f(a.v) }));
        }
        if let Some(v) = self.vars.get(&t.s) { return Ok(v.clone()); }
        match t.s.as_str() {
            "pi" => return Ok(plain(PI)),
            "e" => return Ok(plain(std::f64::consts::E)),
            "tau" => return Ok(plain(2.0 * PI)),
            _ => {}
        }
        unit(&t.s).ok_or_else(|| format!("I don't know \"{}\"", t.s))
    }
}

fn trim(v: f64) -> String {
    if v == 0.0 || !v.is_finite() { return format!("{v}"); }
    format!("{}", format!("{:.5e}", v).parse::<f64>().unwrap_or(v))
}
fn base_pow(i: usize, e: f64) -> String {
    if e == 1.0 || e == -1.0 { BASE[i].to_string() } else { format!("{}^{}", BASE[i], e.abs()) }
}
fn fmt_q(q: &Q, target: Option<&str>) -> String {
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
        let line = match src.find(" #").or_else(|| src.find("\t#")) { Some(i) => &src[..i], None => src }.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") { return serde_json::json!({ "src": src, "out": "" }); }
        let run = || -> Result<(Option<String>, String, Q), String> {
            let t = tokens(line)?;
            let name = if t.len() > 1 && t[0].k == K::Id && t[1].k == K::Op && t[1].s == "=" { Some(t[0].s.clone()) } else { None };
            if let Some(n) = &name {
                if FNS.contains(&n.as_str()) || ["pi", "e", "tau"].contains(&n.as_str()) { return Err(format!("{n} is already a name")); }
            }
            let mut p = P { i: if name.is_some() { 2 } else { 0 }, t: &t, vars: &vars, deg: false, depth: 0 };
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
        assert_eq!(out("2^3^2\n2^-3^2\n2^(1+1)^3"), ["512", "0.00195312", "256"]);
    }
}

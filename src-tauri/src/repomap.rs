//! Repository map (0.14.5) — what is in this codebase, ranked by how much the
//! rest of it depends on each thing.
//!
//! An agent dropped into an unfamiliar repository spends its first several
//! steps finding out where things are: list a directory, read a file, search
//! for a name, read another file. That cost is paid once per agent, and a panel
//! of seven pays it seven times, in parallel, to arrive at the same answer.
//!
//! The map is a fixed-size answer to that: every file's definitions, ranked so
//! that the ones the codebase leans on hardest are the ones that fit, rendered
//! into a token budget and injected at session start.
//!
//! **Ranking is the whole idea.** An alphabetical dump of 4,000 symbols is
//! worse than nothing — it costs the context budget and buries the ten names
//! that matter. So the map is built as a graph: a file that mentions a symbol
//! defined elsewhere is a reference, references are edges, and PageRank over
//! that graph says which definitions the codebase is actually organised around.
//! It is the same reason PageRank worked on the web — being referenced by
//! something that is itself referenced counts for more than being referenced by
//! something nothing points at.
//!
//! **On extraction.** The plan called for tree-sitter. This uses per-language
//! line patterns instead, and the trade is worth naming: tree-sitter parses
//! precisely, at the cost of a C grammar per language — `tree-sitter-typescript`
//! alone is tens of megabytes of generated C on every clean build, in a repo
//! that has already moved its CI onto the development machine to keep the edit
//! loop short. Line patterns miss things a parser would catch (a definition
//! wrapped mid-line, an unusual macro), and the failure mode of missing one is
//! that a symbol ranks lower than it deserves — the map is a map, not an
//! index, and nothing downstream treats it as exhaustive. `definitions` is one
//! function and one enum; swapping a parser in behind it is a contained change
//! if the accuracy ever proves insufficient.

use crate::tools::filesystem::{ignored, rules_in, SKIP_DIRS};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// Tokens of map injected into the system prompt, when the user has not chosen.
///
/// About a page. Enough for the shape of a project — its main modules and what
/// they are called — and not so much that it competes with the conversation.
pub const DEFAULT_TOKEN_BUDGET: usize = 1_000;

/// Rough characters per token. The map is mostly identifiers and punctuation,
/// which tokenize worse than prose, so this is deliberately conservative: an
/// over-estimate spends less of the budget than the user asked for, which is
/// the safe direction to be wrong in.
const CHARS_PER_TOKEN: usize = 3;

/// Files walked before the scan gives up. A repository larger than this has
/// other problems, and a map built from a truncated walk is still a map.
const MAX_FILES: usize = 6_000;

/// Files above this are skipped: generated bundles, checked-in minified
/// libraries, and data files masquerading as source. Their definitions are not
/// what anyone means by "what is in this project".
const MAX_FILE_BYTES: u64 = 512 * 1024;

/// Definitions kept per file. A 200-symbol file contributes its top few; the
/// long tail is what the ranking exists to leave out.
const MAX_DEFS_PER_FILE: usize = 12;

/// How long a map is served after the tree it was built from has moved on.
///
/// An agent working in a repository changes it constantly, and rebuilding on
/// every change would move the system prompt on every turn — which costs the
/// provider's prefix cache for the whole conversation behind it, to reflect one
/// function appearing in one file. The system message is the front of every
/// request, so *any* byte moving in it — wherever in the prompt the map sits —
/// re-prices the entire conversation; the map is the only block that moves
/// while the agent works, and this is the one dial on how often. An hour is
/// one miss per hour of editing, and still current across days. (A signature
/// that ignored edits would never refresh at all; the cooldown is what
/// carries it.)
const REFRESH_COOLDOWN_SECS: i64 = 3600;

/// One definition found in a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Def {
    pub name: String,
    /// How it is written back out — `fn`, `struct`, `class`. The keyword the
    /// language uses, so the map reads like the code.
    pub kind: &'static str,
}

/// A source file and what it defines.
#[derive(Debug, Clone)]
struct FileDefs {
    rel: String,
    defs: Vec<Def>,
}

// ── Languages ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    Rust,
    /// TypeScript, TSX, JavaScript, JSX — one dialect for this purpose.
    Web,
    Python,
    Go,
    /// C, C++, C#, Java, Kotlin, Swift: brace languages whose type and function
    /// declarations share enough shape to be read by one set of patterns.
    Brace,
}

fn lang_of(path: &Path) -> Option<Lang> {
    Some(match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "rs" => Lang::Rust,
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "svelte" | "vue" => Lang::Web,
        "py" | "pyi" => Lang::Python,
        "go" => Lang::Go,
        "c" | "h" | "cc" | "cpp" | "hpp" | "cs" | "java" | "kt" | "swift" | "m" => Lang::Brace,
        _ => return None,
    })
}

/// The patterns that find a definition, per language.
///
/// Anchored at the start of a line (leading whitespace allowed) because that is
/// where declarations live in every language here, and an unanchored pattern
/// turns every mention of `fn` inside a string into a symbol.
struct Pattern {
    re: regex::Regex,
    kind: &'static str,
}

fn patterns(lang: Lang) -> &'static [Pattern] {
    macro_rules! pats {
        ($($kind:literal => $re:literal),* $(,)?) => {
            Box::leak(Box::new(vec![
                $(Pattern { re: regex::Regex::new($re).unwrap(), kind: $kind }),*
            ])).as_slice()
        };
    }
    static RUST: LazyLock<&'static [Pattern]> = LazyLock::new(|| {
        pats![
            "fn"     => r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+\x22[^\x22]*\x22\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)",
            "struct" => r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?struct\s+([A-Za-z_][A-Za-z0-9_]*)",
            "enum"   => r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?enum\s+([A-Za-z_][A-Za-z0-9_]*)",
            "trait"  => r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?trait\s+([A-Za-z_][A-Za-z0-9_]*)",
            "type"   => r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?type\s+([A-Za-z_][A-Za-z0-9_]*)",
            "const"  => r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const|static)\s+(?:mut\s+)?([A-Z_][A-Z0-9_]*)",
            "macro"  => r"(?m)^\s*macro_rules!\s+([A-Za-z_][A-Za-z0-9_]*)",
        ]
    });
    static WEB: LazyLock<&'static [Pattern]> = LazyLock::new(|| {
        pats![
            "function"  => r"(?m)^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?function\s*\*?\s*([A-Za-z_$][A-Za-z0-9_$]*)",
            "class"     => r"(?m)^\s*(?:export\s+)?(?:default\s+)?(?:abstract\s+)?class\s+([A-Za-z_$][A-Za-z0-9_$]*)",
            "interface" => r"(?m)^\s*(?:export\s+)?(?:declare\s+)?interface\s+([A-Za-z_$][A-Za-z0-9_$]*)",
            "type"      => r"(?m)^\s*(?:export\s+)?(?:declare\s+)?type\s+([A-Za-z_$][A-Za-z0-9_$]*)",
            "enum"      => r"(?m)^\s*(?:export\s+)?(?:declare\s+)?(?:const\s+)?enum\s+([A-Za-z_$][A-Za-z0-9_$]*)",
            // Only at column zero, and only `const`: an indented `let` is a
            // local variable, and a map full of locals is a map of nothing.
            "const"     => r"(?m)^(?:export\s+)?const\s+([A-Za-z_$][A-Za-z0-9_$]*)",
        ]
    });
    static PYTHON: LazyLock<&'static [Pattern]> = LazyLock::new(|| {
        pats![
            "def"   => r"(?m)^\s*(?:async\s+)?def\s+([A-Za-z_][A-Za-z0-9_]*)",
            "class" => r"(?m)^\s*class\s+([A-Za-z_][A-Za-z0-9_]*)",
        ]
    });
    static GO: LazyLock<&'static [Pattern]> = LazyLock::new(|| {
        pats![
            "func" => r"(?m)^func\s+(?:\([^)]*\)\s*)?([A-Za-z_][A-Za-z0-9_]*)",
            "type" => r"(?m)^\s*type\s+([A-Za-z_][A-Za-z0-9_]*)",
        ]
    });
    static BRACE: LazyLock<&'static [Pattern]> = LazyLock::new(|| {
        pats![
            "class"  => r"(?m)^\s*(?:(?:public|private|protected|internal|static|final|abstract|sealed|partial|open|data)\s+)*class\s+([A-Za-z_][A-Za-z0-9_]*)",
            "struct" => r"(?m)^\s*(?:(?:public|private|protected|internal|static|typedef)\s+)*struct\s+([A-Za-z_][A-Za-z0-9_]*)",
            "interface" => r"(?m)^\s*(?:(?:public|private|protected|internal)\s+)*interface\s+([A-Za-z_][A-Za-z0-9_]*)",
            "enum"   => r"(?m)^\s*(?:(?:public|private|protected|internal)\s+)*enum\s+(?:class\s+)?([A-Za-z_][A-Za-z0-9_]*)",
            "func"   => r"(?m)^\s*(?:(?:public|private|protected|internal|static|final|override|open|suspend|inline)\s+)*fun\s+([A-Za-z_][A-Za-z0-9_]*)",
            "func"   => r"(?m)^\s*(?:@\w+\s+)*(?:[a-z]+(?:\([a-z]+\))?\s+)*func\s+([A-Za-z_][A-Za-z0-9_]*)",
            // C, C++, C#, Java: a type (or several words), a name and its bracket, on a line that doesn't end the statement.
            "func"   => r"(?m)^[ \t]*(?:@?[A-Za-z_][\w:.<>,\[\]?]*[*&]*[ \t]+[*&]*)+(?:[A-Za-z_]\w*::)*([A-Za-z_]\w*)\([^;{}\n]*?(?:\{|=>|$)",
            // Objective-C.
            "func"   => r"(?m)^[-+] ?\([^)\n]*\)[ \t]*([A-Za-z_]\w*)[^;\n]*$",
            "define" => r"(?m)^\s*#define\s+([A-Za-z_][A-Za-z0-9_]*)",
        ]
    });
    match lang {
        Lang::Rust => *RUST,
        Lang::Web => *WEB,
        Lang::Python => *PYTHON,
        Lang::Go => *GO,
        Lang::Brace => *BRACE,
    }
}

/// Every definition one file's text declares, in the order they appear.
///
/// Deliberately not deduplicated across kinds: Rust's `struct Foo` beside
/// `impl Foo` is one name, and a name declared twice in one file (a trait
/// method and its implementation) should not count as two symbols.
pub fn definitions(path: &Path, text: &str) -> Vec<Def> {
    let Some(lang) = lang_of(path) else {
        return Vec::new();
    };
    // What starts a statement, not a declaration: `return f(`, `else if (`, `throw new E(`.
    const STATEMENT: &[&str] = &[
        "return", "else", "if", "while", "for", "switch", "catch", "throw", "new", "delete", "goto", "case", "await", "yield", "try", "guard", "let", "var", "val", "in", "using",
        "co_return", "co_await", "co_yield", "typedef", "sizeof",
    ];
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<Def> = Vec::new();
    for p in patterns(lang) {
        for caps in p.re.captures_iter(text) {
            let Some(name) = caps.get(1).map(|m| m.as_str()) else {
                continue;
            };
            if lang == Lang::Brace && caps[0].split('(').next().unwrap_or("").split_whitespace().any(|w| STATEMENT.contains(&w)) {
                continue;
            }
            // One- and two-character names carry no information in a map and
            // collide with everything when references are counted.
            if name.len() < 3 || !seen.insert(name.to_string()) {
                continue;
            }
            out.push(Def { name: name.to_string(), kind: p.kind });
        }
    }
    out
}

/// Identifiers appearing in a file, with how often. The reference side of the
/// graph: a name here that is defined somewhere else is an edge.
fn identifiers(text: &str) -> HashMap<&str, usize> {
    static WORD: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"[A-Za-z_$][A-Za-z0-9_$]{2,}").unwrap());
    let mut out: HashMap<&str, usize> = HashMap::new();
    for m in WORD.find_iter(text) {
        *out.entry(m.as_str()).or_insert(0) += 1;
    }
    out
}

// ── Scanning ────────────────────────────────────────────────────────────────

/// One file as the walk saw it, before anything is read.
struct Entry {
    path: PathBuf,
    rel: String,
    size: u64,
    mtime: u64,
}

/// Walk the tree, collecting source files and their metadata.
///
/// Metadata only, because that is what the cache signature is made of: a walk
/// is milliseconds and reading several thousand files is not, so an unchanged
/// repository must be recognisable without reading any of it.
///
/// What `.gitignore` and `.ignore` name is left out, by the rules of the file searches. Not by their walk: it stops at so
/// many files of any kind, and a folder of pictures would leave the code out.
fn walk(root: &Path) -> Vec<Entry> {
    walk_by(root, true)
}

fn walk_by(root: &Path, use_rules: bool) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let (mut kept_any, mut left_out) = (false, false);
    let mut stack = vec![(root.to_path_buf(), Vec::new())];
    while let Some((dir, mut rules)) = stack.pop() {
        if out.len() >= MAX_FILES {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        if use_rules {
            rules.extend(rules_in(&dir));
        }
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if ignored(&rules, &path, is_dir) {
                left_out = true;
                continue;
            }
            kept_any |= !is_dir;
            if is_dir {
                // Hidden directories as well as the named ones: `.venv`,
                // `.next` and friends are where a scan goes to die, and no
                // dot-directory holds the code a person means by "this project".
                if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
                    continue;
                }
                stack.push((path, rules.clone()));
                continue;
            }
            if lang_of(&path).is_none() {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.len() > MAX_FILE_BYTES {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            out.push(Entry { path, rel, size: meta.len(), mtime });
            if out.len() >= MAX_FILES {
                break;
            }
        }
    }
    // As for the searches: a `*` in the project's own ignore file would otherwise leave nothing.
    if left_out && !kept_any {
        return walk_by(root, false);
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
}

/// A cheap fingerprint of the tree: which files exist, how big they are, and
/// when they last changed. Two scans with the same signature would produce the
/// same map, so the second one does not have to happen.
fn signature(entries: &[Entry]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for e in entries {
        h.update(e.rel.as_bytes());
        h.update(e.size.to_le_bytes());
        h.update(e.mtime.to_le_bytes());
    }
    format!("{:x}", h.finalize())
}

// ── Ranking ─────────────────────────────────────────────────────────────────

/// PageRank over the file reference graph.
///
/// `edges[i]` is the files file *i* refers to, with how many distinct mentions.
/// Damping 0.85 and 20 iterations, which is where this converges for graphs of
/// this size; there is no need for a convergence test on a computation that
/// takes milliseconds and is cached afterwards.
///
/// A file that references nothing (a leaf, a config module) distributes its
/// rank evenly rather than losing it — otherwise rank drains out of the graph
/// through every dead end and the scores stop being comparable.
fn pagerank(edges: &[HashMap<usize, usize>], n: usize) -> Vec<f64> {
    const DAMPING: f64 = 0.85;
    const ITERATIONS: usize = 20;
    if n == 0 {
        return Vec::new();
    }
    let mut rank = vec![1.0 / n as f64; n];
    for _ in 0..ITERATIONS {
        let mut next = vec![(1.0 - DAMPING) / n as f64; n];
        let mut dangling = 0.0;
        for (i, out) in edges.iter().enumerate() {
            let total: usize = out.values().sum();
            if total == 0 {
                dangling += rank[i];
                continue;
            }
            for (&j, &w) in out {
                next[j] += DAMPING * rank[i] * (w as f64 / total as f64);
            }
        }
        let spread = DAMPING * dangling / n as f64;
        for r in next.iter_mut() {
            *r += spread;
        }
        rank = next;
    }
    rank
}

// ── Building ────────────────────────────────────────────────────────────────

/// Walk and build in one call, uncached.
///
/// The app always goes through `cached`, which splits the two so the walk can
/// decide whether the build is needed at all. This is the tests' door in, and
/// the composition of the two halves is exactly what they need to exercise.
#[cfg(test)]
pub fn build(root: &Path, token_budget: usize) -> Option<String> {
    let entries = walk(root);
    if entries.is_empty() {
        return None;
    }
    build_from(&entries, token_budget)
}

fn build_from(entries: &[Entry], token_budget: usize) -> Option<String> {
    // Read once. Everything below works off these strings.
    let texts: Vec<String> = entries
        .iter()
        .map(|e| std::fs::read_to_string(&e.path).unwrap_or_default())
        .collect();

    let files: Vec<FileDefs> = entries
        .iter()
        .zip(&texts)
        .map(|(e, text)| FileDefs { rel: e.rel.clone(), defs: definitions(&e.path, text) })
        .collect();

    // name → the files defining it. A name defined in several files (a `new`
    // method, a `Config` struct per module) is genuinely ambiguous, and
    // splitting the reference across its definers is the honest handling: it
    // is evidence for each of them, and weaker evidence than a unique name.
    let mut defined_in: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        for d in &f.defs {
            defined_in.entry(d.name.as_str()).or_default().push(i);
        }
    }

    let mut edges: Vec<HashMap<usize, usize>> = vec![HashMap::new(); files.len()];
    // How often each symbol is referred to from a file that does not define it.
    let mut symbol_refs: HashMap<&str, usize> = HashMap::new();
    for (i, text) in texts.iter().enumerate() {
        for (word, count) in identifiers(text) {
            let Some(owners) = defined_in.get(word) else {
                continue;
            };
            // A file mentioning its own definitions is not a dependency.
            if owners.contains(&i) {
                continue;
            }
            *symbol_refs.entry(word).or_insert(0) += count;
            for &owner in owners {
                *edges[i].entry(owner).or_insert(0) += count;
            }
        }
    }

    let rank = pagerank(&edges, files.len());
    let mut order: Vec<usize> = (0..files.len()).filter(|&i| !files[i].defs.is_empty()).collect();
    order.sort_by(|&a, &b| {
        rank[b]
            .partial_cmp(&rank[a])
            .unwrap_or(std::cmp::Ordering::Equal)
            // Ties broken by path, so the same repository always renders the
            // same map — a system prompt that differs between two identical
            // scans is a prefix cache thrown away for nothing.
            .then_with(|| files[a].rel.cmp(&files[b].rel))
    });

    render(&files, &order, &symbol_refs, token_budget)
}

fn render(
    files: &[FileDefs],
    order: &[usize],
    symbol_refs: &HashMap<&str, usize>,
    token_budget: usize,
) -> Option<String> {
    let header = "# Repository map\n\nThe definitions this project is organised around, ranked by \
                  how much of the rest of the code refers to them. Names only — read a file when \
                  you need a body. This is a map rather than an index: a symbol missing from it is \
                  less connected than the ones here, not absent from the project.\n\n";
    let budget = token_budget.saturating_mul(CHARS_PER_TOKEN);
    let mut body = String::new();
    let mut shown_files = 0usize;

    for &i in order {
        let f = &files[i];
        let mut defs: Vec<&Def> = f.defs.iter().collect();
        defs.sort_by_key(|d| std::cmp::Reverse(symbol_refs.get(d.name.as_str()).copied().unwrap_or(0)));
        defs.truncate(MAX_DEFS_PER_FILE);

        let mut chunk = format!("{}\n", f.rel);
        for d in &defs {
            chunk.push_str(&format!("  {} {}\n", d.kind, d.name));
        }
        // The top file alone can be over a small budget: as many of its names as fit, and never none.
        while body.is_empty() && chunk.len() > budget && defs.len() > 1 {
            defs.pop();
            chunk.truncate(chunk.trim_end().rfind('\n').map_or(0, |i| i + 1));
        }
        if !body.is_empty() && body.len() + chunk.len() > budget {
            // Stop at the first file that does not fit rather than skipping it
            // for a smaller one further down: the order is the ranking, and
            // reordering it to pack the budget would quietly promote small
            // files over important ones.
            break;
        }
        body.push_str(&chunk);
        shown_files += 1;
    }

    if body.is_empty() {
        return None;
    }
    let omitted = order.len().saturating_sub(shown_files);
    let mut text = format!("{header}{body}");
    if omitted > 0 {
        text.push_str(&format!(
            "\n…and {omitted} more files, less referenced than these. Use `glob` and \
             `grep` for anything not listed.\n"
        ));
    }
    Some(text)
}

// ── Cache ───────────────────────────────────────────────────────────────────

/// The map for a working directory, built if the tree has changed since last
/// time and read from the cache if it has not.
///
/// The walk is what decides whether anything changed. In a project it is
/// milliseconds; where it is not (a home folder, a disk of photos) it isn't
/// made again until it has rested a hundred times as long as it took. What the
/// cache saves is reading and parsing several thousand files, which is the part
/// that would otherwise be paid at the start of every session.
pub async fn cached(db: &SqlitePool, root: &Path, token_budget: usize) -> Option<String> {
    if token_budget == 0 {
        return None;
    }
    let key = root.to_string_lossy().to_string();
    // A guarded folder (Downloads) that doesn't answer a cheap probe is skipped.
    if !crate::util::folder_read::probe(root).await {
        return None;
    }
    let rested = RESTING.lock().ok().and_then(|r| r.get(&key).copied()).filter(|(until, _)| std::time::Instant::now() < *until);
    match rested {
        Some((_, false)) => return None,
        Some(_) => {
            let last = last_map(db, &key, token_budget).await;
            if last.is_some() {
                return last;
            }
        }
        None => {}
    }
    // A big folder can take a while to walk and map. The turn waits at most
    // BUILD_WAIT, else uses the last map cached (if any); the work carries on and
    // caches its map for the next turn, and only one runs per folder at a time.
    let running = !BUILDING.lock().map_or(false, |mut b| b.insert(key.clone()));
    if !running {
        let (db, key, root) = (db.clone(), key.clone(), root.to_path_buf());
        let work = tokio::spawn(async move {
            let out = map_now(&db, &key, root, token_budget).await;
            if let Ok(mut b) = BUILDING.lock() {
                b.remove(&key);
            }
            out
        });
        if let Ok(Ok(out)) = tokio::time::timeout(build_wait(), work).await {
            return out;
        }
    }
    last_map(db, &key, token_budget).await
}

async fn last_map(db: &SqlitePool, key: &str, token_budget: usize) -> Option<String> {
    sqlx::query_scalar("SELECT content FROM repo_maps WHERE directory = ?1 AND token_budget = ?2")
        .bind(key)
        .bind(token_budget as i64)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
}

/// Walk `root`, and use the cached map or build and cache a new one.
async fn map_now(db: &SqlitePool, key: &str, root: PathBuf, budget: usize) -> Option<String> {
    let resting = key.to_string();
    let (entries, sig) = tokio::task::spawn_blocking(move || {
        let began = std::time::Instant::now();
        let entries = walk(&root);
        let sig = signature(&entries);
        let rest = (began.elapsed() * 100).min(std::time::Duration::from_secs(REFRESH_COOLDOWN_SECS as u64));
        if let Ok(mut r) = RESTING.lock() {
            r.insert(resting, (std::time::Instant::now() + rest, !entries.is_empty()));
        }
        (entries, sig)
    })
    .await
    .ok()?;
    if entries.is_empty() {
        return None;
    }
    let hit: Option<(String, String, i64)> = sqlx::query_as(
        "SELECT content, signature, generated_at FROM repo_maps
          WHERE directory = ?1 AND token_budget = ?2",
    )
    .bind(key)
    .bind(budget as i64)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    if let Some((content, cached_sig, generated_at)) = hit {
        // Fresh, or freshly stale. The cooldown is what keeps the map *stable
        // within a session*: an agent editing files changes the signature on
        // almost every turn, and a system prompt that moves on every turn is a
        // provider-side prefix cache thrown away on every turn — for a map
        // whose ranking barely moves when one function is added to one file.
        // The plan's phrase was "injected at session start", and this is what
        // that means in an app with no explicit session boundary.
        let fresh = cached_sig == sig
            || chrono::Utc::now().timestamp() - generated_at < REFRESH_COOLDOWN_SECS;
        if fresh {
            return Some(content);
        }
    }

    #[cfg(test)]
    if SLOW.lock().unwrap().contains(key) {
        tokio::time::sleep(build_wait() * 2).await;
    }
    let built = tokio::task::spawn_blocking(move || build_from(&entries, budget)).await.ok().flatten()?;
    // `files` and `symbols` count nothing any more; the columns stay, as dropping them would stop an older app from opening this database.
    let _ = sqlx::query(
        "INSERT INTO repo_maps (directory, signature, token_budget, content, files, symbols, generated_at)
         VALUES (?1, ?2, ?3, ?4, 0, 0, ?5)
         ON CONFLICT(directory) DO UPDATE SET
             signature = excluded.signature,
             token_budget = excluded.token_budget,
             content = excluded.content,
             generated_at = excluded.generated_at",
    )
    .bind(key)
    .bind(&sig)
    .bind(budget as i64)
    .bind(&built)
    .bind(chrono::Utc::now().timestamp())
    .execute(db)
    .await;
    Some(built)
}

/// How long a turn waits for a repository map that isn't cached yet.
fn build_wait() -> std::time::Duration {
    std::time::Duration::from_millis(if cfg!(test) { 1_000 } else { 3_000 })
}

/// Test seam: folders whose map takes longer than the turn waits.
#[cfg(test)]
static SLOW: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Folders walked lately: when the next walk may be, and whether there was code.
static RESTING: std::sync::Mutex<std::collections::BTreeMap<String, (std::time::Instant, bool)>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Folders whose map is being built right now.
static BUILDING: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

#[cfg(test)]
mod tests {
    use super::*;

    struct Tree(PathBuf);

    impl Tree {
        fn new(tag: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("mz-repomap-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn write(&self, rel: &str, content: &str) {
            let p = self.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, content).unwrap();
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn names(defs: &[Def]) -> Vec<&str> {
        defs.iter().map(|d| d.name.as_str()).collect()
    }

    #[test]
    fn rust_declarations_are_found() {
        let defs = definitions(
            Path::new("a.rs"),
            "pub struct Policy {}\n\
             pub(crate) async fn resolve_path(x: u8) {}\n\
             enum Decision { Auto }\n\
             pub trait Renderer {}\n\
             pub const MAX_STEPS: usize = 4;\n\
             macro_rules! pats {}\n",
        );
        assert_eq!(
            names(&defs).into_iter().collect::<HashSet<_>>(),
            HashSet::from(["Policy", "resolve_path", "Decision", "Renderer", "MAX_STEPS", "pats"])
        );
    }

    #[test]
    fn typescript_declarations_are_found() {
        let defs = definitions(
            Path::new("a.ts"),
            "export interface ApprovalPolicy {}\n\
             export async function buildSystemSnippets() {}\n\
             export type StreamEvent = never;\n\
             export const DEFAULT_APP_SETTINGS = {};\n\
             class ChatPanel {}\n",
        );
        assert!(names(&defs).contains(&"ApprovalPolicy"));
        assert!(names(&defs).contains(&"buildSystemSnippets"));
        assert!(names(&defs).contains(&"StreamEvent"));
        assert!(names(&defs).contains(&"DEFAULT_APP_SETTINGS"));
        assert!(names(&defs).contains(&"ChatPanel"));
    }

    /// An indented `const` is a local. A map full of locals is a map of nothing.
    #[test]
    fn a_local_variable_is_not_a_definition() {
        let defs = definitions(
            Path::new("a.ts"),
            "export function render() {\n  const helper = 1;\n  return helper;\n}\n",
        );
        assert_eq!(names(&defs), ["render"]);
    }

    #[test]
    fn python_and_go_declarations_are_found() {
        let py = definitions(Path::new("a.py"), "class Trainer:\n    def fit(self):\n        pass\n");
        assert_eq!(names(&py).into_iter().collect::<HashSet<_>>(), HashSet::from(["Trainer", "fit"]));
        let go = definitions(Path::new("a.go"), "func (s *Server) Serve() {}\ntype Config struct{}\n");
        assert_eq!(names(&go).into_iter().collect::<HashSet<_>>(), HashSet::from(["Serve", "Config"]));
    }

    #[test]
    fn functions_of_the_brace_languages_are_found_and_what_only_looks_like_one_is_not() {
        for (file, text, want) in [
            ("a.c", "/*\n Compute the sum (see below)\n*/\nstatic const char *name_of(int id) {\n  if (id) return look_up(id);\n  else if (other(id)) {\n  }\n  return look_up(id,\n    1);\n}\nint main(int argc,\n         char **argv)\n{\n  foo bar(1);\n}\nint later(void);\n", vec!["name_of", "main"]),
            ("a.cpp", "void Engine::ignite(int n = 3) const {\n  throw make_error(\n    n);\n}\nstd::vector<int> all_of() { return x; }\n  delete thing(x);\n", vec!["ignite", "all_of"]),
            ("a.cs", "public class Shop {\n  public async Task<List<int>> LoadAsync(string id)\n  {\n    var x = await Fetch(id);\n    return new Order(\n      id);\n  }\n  int Twice(int x) => x * 2;\n  foreach (var a in Items()) {\n  }\n}\n", vec!["Shop", "LoadAsync", "Twice"]),
            ("a.java", "public class Cart {\r\n  @Override public Map<String, List<Item>> items(int page) throws IOException {\r\n    } else if (full(page)) {\r\n  }\r\n  int size();\r\n}\r\n", vec!["Cart", "items"]),
            ("a.swift", "public struct Kettle {\n  @discardableResult public static func boil(_ x: Int) -> Int {\n    try heat(x) {\n    }\n    guard let y = z else { return cool(x) }\n  }\n  override func pour() {}\n}\n", vec!["Kettle", "boil", "pour"]),
            ("a.m", "- (void)drawRect:(NSRect)r {\n}\n+ (instancetype)shared {\n}\n", vec!["drawRect", "shared"]),
            ("a.kt", "class Lamp {\n  private val glow by lazy(mode) {\n  }\n  fun light(x: Int) {\n  }\n}\n", vec!["Lamp", "light"]),
        ] {
            assert_eq!(names(&definitions(Path::new(file), text)), want, "{file}");
        }
    }

    /// The top file alone can be over a small budget: its first names are shown, not an empty map.
    #[test]
    fn one_big_file_on_a_small_budget_is_trimmed_not_dropped() {
        let t = Tree::new("trim");
        t.write("src/core.rs", &(0..12).map(|i| format!("pub fn a_rather_long_name_{i:02}() {{}}\n")).collect::<String>());
        t.write("src/user.rs", "fn main() { a_rather_long_name_07(); }\n");
        let map = build(&t.0, 40).expect("a map");
        assert!(map.contains("src/core.rs\n  fn a_rather_long_name_07\n"), "the most used name first: {map}");
        assert!(!map.contains("a_rather_long_name_11") && map.contains("1 more files"), "{map}");
    }

    /// A name declared twice in one file is one symbol.
    #[test]
    fn a_name_is_counted_once_per_file() {
        let defs = definitions(Path::new("a.rs"), "struct Foo;\ntype Foo = u8;\n");
        assert_eq!(defs.len(), 1);
    }

    /// The whole point: the file everything refers to comes first, even when it
    /// is small and defines little.
    #[test]
    fn the_most_referenced_file_ranks_first() {
        let t = Tree::new("rank");
        t.write("src/core.rs", "pub struct Engine;\npub fn ignite() {}\n");
        for i in 0..5 {
            t.write(
                &format!("src/user{i}.rs"),
                "fn main() { let e = Engine; ignite(); }\n",
            );
        }
        let map = build(&t.0, 500).expect("expected a map");
        let core = map.find("src/core.rs").expect("core.rs missing");
        let user = map.find("src/user0.rs").unwrap_or(usize::MAX);
        assert!(core < user, "the referenced file should rank first:\n{}", map);
    }

    /// Being referenced by something that is itself referenced counts for more
    /// than being referenced by something nothing points at. This is the only
    /// reason to run PageRank rather than count mentions.
    #[test]
    fn a_reference_from_an_important_file_counts_for_more() {
        // `hub` is referenced by everything; `hub` refers only to `deep`.
        // `shallow` is referenced once, by an isolated file.
        let edges: Vec<HashMap<usize, usize>> = vec![
            HashMap::from([(3, 1)]),          // 0: hub → deep
            HashMap::from([(0, 1)]),          // 1 → hub
            HashMap::from([(0, 1)]),          // 2 → hub
            HashMap::new(),                   // 3: deep
            HashMap::from([(5, 1)]),          // 4 → shallow
            HashMap::new(),                   // 5: shallow
        ];
        let rank = pagerank(&edges, 6);
        assert!(rank[3] > rank[5], "deep {} should outrank shallow {}", rank[3], rank[5]);
    }

    /// A file that refers to nothing must not drain rank out of the graph.
    #[test]
    fn ranks_stay_a_distribution() {
        let edges: Vec<HashMap<usize, usize>> =
            vec![HashMap::from([(1, 1)]), HashMap::new(), HashMap::new()];
        let total: f64 = pagerank(&edges, 3).iter().sum();
        assert!((total - 1.0).abs() < 1e-6, "ranks summed to {total}");
    }

    #[test]
    fn the_budget_is_respected_and_the_remainder_is_named() {
        let t = Tree::new("budget");
        for i in 0..40 {
            t.write(
                &format!("src/mod{i}.rs"),
                &format!("pub struct Thing{i};\npub fn make{i}() {{}}\n"),
            );
        }
        let map = build(&t.0, 60).expect("expected a map");
        assert!(map.len() <= 60 * CHARS_PER_TOKEN + 600, "len {}", map.len());
        assert!(map.contains("more files"), "{}", map);
    }

    /// Two scans of an unchanged tree must produce identical bytes, or the
    /// system prompt moves under the provider's prefix cache for no reason.
    #[test]
    fn the_map_is_byte_stable_across_scans() {
        let t = Tree::new("stable");
        t.write("src/a.rs", "pub struct Alpha;\npub fn alpha() {}\n");
        t.write("src/b.rs", "fn use_alpha() { Alpha; alpha(); }\n");
        let first = build(&t.0, 500).unwrap();
        let second = build(&t.0, 500).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn a_tree_with_no_source_produces_no_map() {
        let t = Tree::new("empty");
        t.write("README.md", "# hello");
        t.write("data.csv", "a,b,c");
        assert!(build(&t.0, 500).is_none());
    }

    /// Dependency and build directories are where a scan goes to die, and their
    /// contents are not what anyone means by "what is in this project".
    #[test]
    fn dependency_directories_are_not_walked() {
        let t = Tree::new("skip");
        t.write("src/a.rs", "pub fn mine() {}\n");
        t.write("node_modules/dep/index.js", "export function theirs() {}\n");
        t.write("target/debug/build.rs", "pub fn generated() {}\n");
        t.write(".venv/lib/thing.py", "def vendored(): pass\n");
        let map = build(&t.0, 500).unwrap();
        assert!(map.contains("mine"));
        assert!(!map.contains("theirs"), "{}", map);
        assert!(!map.contains("generated"), "{}", map);
        assert!(!map.contains("vendored"), "{}", map);
    }

    #[test]
    fn what_the_ignore_files_name_is_not_in_the_map() {
        let t = Tree::new("ignored");
        t.write(".gitignore", "/gen/\n*.min.js\n");
        t.write("src/.ignore", "made/*\n!made/kept.rs\n");
        t.write("src/a.rs", "pub fn mine() {}\n");
        t.write("src/gen/b.rs", "pub fn also_mine() {}\n");
        t.write("src/made/c.rs", "pub fn generated_c() {}\n");
        t.write("src/made/kept.rs", "pub fn brought_back() {}\n");
        t.write("gen/d.rs", "pub fn generated_d() {}\n");
        t.write("app.min.js", "function generated_e() {}\n");
        let map = build(&t.0, 500).unwrap();
        assert!(["mine", "also_mine", "brought_back"].iter().all(|n| map.contains(n)) && !map.contains("generated"), "{map}");
        // One that names everything would leave no map.
        t.write(".gitignore", "*\n");
        assert!(build(&t.0, 500).unwrap().contains("mine"));
    }

    /// The cooldown is what keeps the system prompt still while the agent
    /// edits: a changed tree inside it serves the map already built, byte for
    /// byte.
    #[tokio::test]
    async fn an_edit_inside_the_cooldown_leaves_the_cached_map_untouched() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let t = Tree::new("cooldown");
        t.write("src/a.rs", "pub fn one() {}
");
        let first = cached(&pool, &t.0, 500).await.unwrap();
        t.write("src/a.rs", "pub fn one() {}
pub fn two() {}
");
        t.write("src/b.rs", "pub fn three() {}
");
        let second = cached(&pool, &t.0, 500).await.unwrap();
        assert_eq!(first, second, "the map moved under the prefix cache mid-session");
    }

    /// A map that takes longer than a turn waits doesn't hold the turn up; it
    /// finishes in the background and the next turn gets it from the cache.
    #[tokio::test]
    async fn a_slow_map_is_not_waited_for_and_lands_in_the_cache() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let t = Tree::new("slowmap");
        t.write("src/a.rs", "pub fn one() {}\n");
        let key = t.0.to_string_lossy().to_string();
        SLOW.lock().unwrap().insert(key.clone());
        let started = std::time::Instant::now();
        assert!(cached(&pool, &t.0, 500).await.is_none());
        assert!(started.elapsed() < build_wait() + std::time::Duration::from_millis(500));
        SLOW.lock().unwrap().remove(&key);
        for _ in 0..100 {
            if !BUILDING.lock().unwrap().contains(&key) { break; }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(cached(&pool, &t.0, 500).await.unwrap().contains("one"));
    }

    /// The signature has to move when a file's content does, or an edited
    /// repository keeps serving yesterday's map.
    #[test]
    fn the_signature_changes_when_a_file_does() {
        let t = Tree::new("sig");
        t.write("src/a.rs", "pub fn one() {}\n");
        let before = signature(&walk(&t.0));
        // Size is part of the signature, so this moves it even where the
        // filesystem's mtime resolution would not.
        t.write("src/a.rs", "pub fn one() {}\npub fn two() {}\n");
        assert_ne!(before, signature(&walk(&t.0)));
    }

    /// A home folder full of documents was walked in full for every message.
    #[tokio::test]
    async fn a_big_folder_without_code_is_not_walked_for_every_message() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let t = Tree::new("nocode");
        for i in 0..400 {
            t.write(&format!("d{i}/a.txt"), "words");
        }
        assert!(cached(&db, &t.0, 1_000).await.is_none());
        t.write("late.rs", "pub fn late() {}\n");
        assert!(cached(&db, &t.0, 1_000).await.is_none(), "it was walked again straight away");
    }
}

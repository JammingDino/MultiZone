//! Places on this computer where other programs keep passwords, keys and sign-ins (`~/.ssh`, `~/.aws`, browser
//! profiles, …), and what keeps sandboxed commands from reading them (docs/SANDBOX.md).
//!
//! One list, used by the macOS shell sandbox ([`Shut::seatbelt`]), the WSL fence (`sandbox::wsl_args`) and the agent
//! browser's uploads and `file:` pages. The user allows one place with the app setting `sandboxReadAllow`; an agent
//! can't (`api::routes::agent_settings_check`). Agents' own tools ask, or are refused, by the same list (`key_guard`).

use crate::own_data::real;
use crate::sandbox::quote;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The app setting, and the key the turn's zone config carries it under.
pub const SETTING: &str = "sandboxReadAllow";
/// See [`SETTING`].
pub const ALLOW_KEY: &str = "sandbox_read_allow";

/// Under the home folder; a folder is shut whole. `Library/…` is macOS, `.config/…` also follows `XDG_CONFIG_HOME`.
pub const PLACES: &[&str] = &[
    // Keys.
    ".ssh", ".gnupg", ".gnupg/private-keys-v1.d", ".password-store", ".config/sops/age", "Library/Application Support/sops/age", ".config/age", ".tauri",
    // Cloud and hosting tools.
    ".aws", ".azure", ".config/gcloud", ".boto", ".s3cfg", ".oci", ".aliyun", ".config/doctl", "Library/Application Support/doctl", ".config/hcloud",
    ".config/rclone", ".kube", ".docker/config.json", ".config/containers/auth.json", ".config/helm/registry", "Library/Preferences/helm/registry",
    ".terraform.d/credentials.tfrc.json", ".terraformrc", ".vault-token", ".databrickscfg", ".snowflake", ".fly/config.yml", ".config/op", ".config/stripe",
    ".config/netlify", "Library/Preferences/netlify", ".wrangler", ".config/.wrangler", "Library/Preferences/.wrangler",
    "Library/Application Support/com.vercel.cli", ".local/share/com.vercel.cli", ".supabase/access-token", ".railway", ".config/configstore",
    ".pulumi/credentials.json",
    // Code hosting and saved web sign-ins.
    ".git-credentials", ".config/git/credentials", ".config/gh", ".config/glab-cli", "Library/Application Support/glab-cli", ".config/hub", ".netrc",
    // Package registries.
    ".npmrc", ".yarnrc.yml", ".config/pnpm/auth.ini", "Library/Preferences/pnpm/auth.ini", ".pypirc", ".pip/pip.conf", ".config/pip/pip.conf", "Library/Application Support/pip/pip.conf",
    ".config/pypoetry/auth.toml", "Library/Application Support/pypoetry/auth.toml", ".local/share/uv/credentials", ".cargo/credentials", ".cargo/credentials.toml",
    ".gem/credentials", ".local/share/gem/credentials", ".composer/auth.json", ".config/composer/auth.json", ".m2/settings.xml", ".m2/settings-security.xml",
    ".gradle/gradle.properties", ".nuget/NuGet/NuGet.Config", ".config/NuGet/NuGet.Config",
    // Databases, data sets and AI tools.
    ".pgpass", ".my.cnf", ".mylogin.cnf", ".kaggle", ".cache/huggingface/token", ".cache/huggingface/stored_tokens", ".huggingface",
    ".codex/auth.json", ".claude/.credentials.json", ".gemini/oauth_creds.json", ".config/github-copilot",
    // Keychains and browser profiles.
    "Library/Keychains", ".local/share/keyrings", "Library/Cookies", "Library/HTTPStorages", "Library/Safari", "Library/Containers/com.apple.Safari",
    "Library/Application Support/Google/Chrome", "Library/Application Support/Google/Chrome Beta", "Library/Application Support/Google/Chrome Dev",
    "Library/Application Support/Google/Chrome Canary", "Library/Application Support/Chromium", "Library/Application Support/BraveSoftware",
    "Library/Application Support/Microsoft Edge", "Library/Application Support/Microsoft Edge Beta", "Library/Application Support/Microsoft Edge Dev",
    "Library/Application Support/Microsoft Edge Canary", "Library/Application Support/Arc", "Library/Application Support/Vivaldi",
    "Library/Application Support/com.operasoftware.Opera", "Library/Application Support/Firefox", "Library/Application Support/zen",
    "Library/Application Support/LibreWolf", "Library/Application Support/Orion", ".config/google-chrome", ".config/chromium", ".config/BraveSoftware",
    ".config/microsoft-edge", ".config/vivaldi", ".config/opera", ".mozilla", ".zen", ".librewolf",
];

/// The same on Windows, under `AppData` in the home folder (or where `APPDATA` and `LOCALAPPDATA` say its two halves are).
const WINDOWS: &[&str] = &[
    // Windows' own store of saved passwords, and the keys to it.
    "Local/Microsoft/Credentials", "Roaming/Microsoft/Credentials", "Local/Microsoft/Vault", "Roaming/Microsoft/Vault", "Roaming/Microsoft/Protect", "Roaming/Microsoft/Crypto",
    // Browser profiles.
    "Local/Google/Chrome/User Data", "Local/Google/Chrome Beta/User Data", "Local/Google/Chrome Dev/User Data", "Local/Google/Chrome SxS/User Data", "Local/Chromium/User Data",
    "Local/BraveSoftware", "Local/Microsoft/Edge/User Data", "Local/Microsoft/Edge Beta/User Data", "Local/Microsoft/Edge Dev/User Data", "Local/Microsoft/Edge SxS/User Data",
    "Local/Vivaldi/User Data", "Local/Arc/User Data", "Roaming/Opera Software", "Roaming/Mozilla/Firefox", "Roaming/zen", "Roaming/librewolf",
    // Keys, cloud and hosting tools, code hosting.
    "Roaming/gnupg", "Roaming/sops/age", "Roaming/gcloud", "Roaming/doctl", "Roaming/hcloud", "Roaming/rclone", "Roaming/helm/registry", "Roaming/terraform.rc",
    "Roaming/terraform.d/credentials.tfrc.json", "Roaming/netlify", "Roaming/com.vercel.cli", "Roaming/xdg.config/.wrangler", "Roaming/GitHub CLI", "Roaming/glab-cli", "Local/glab-cli",
    "Local/github-copilot",
    // Package registries and databases.
    "Roaming/pip/pip.ini", "Roaming/npm/etc/npmrc", "Local/pnpm/config/auth.ini", "Roaming/pypoetry/auth.toml", "Roaming/NuGet/NuGet.Config", "Roaming/uv/data/credentials", "Roaming/Composer/auth.json",
    "Roaming/postgresql/pgpass.conf", "Roaming/MySQL/.mylogin.cnf",
];

/// [`WINDOWS`] under these two folders, and what Windows alone keeps in the home folder itself.
fn windows_places(home: &Path, roaming: &Path, local: &Path) -> Vec<PathBuf> {
    let own = ["_netrc", "pip/pip.ini"].map(|p| home.join(p));
    own.into_iter().chain(WINDOWS.iter().filter_map(|p| Some(p.strip_prefix("Roaming/").map(|r| roaming.join(r)).or_else(|| Some(local.join(p.strip_prefix("Local/")?)))?))).collect()
}

/// Where a tool has been told to keep its file somewhere else.
const VARS: &[(&str, &str)] = &[
    ("AWS_SHARED_CREDENTIALS_FILE", ""), ("AWS_CONFIG_FILE", ""), ("CLOUDSDK_CONFIG", ""), ("GOOGLE_APPLICATION_CREDENTIALS", ""), ("AZURE_CONFIG_DIR", ""),
    ("KUBECONFIG", ""), ("DOCKER_CONFIG", "config.json"), ("GNUPGHOME", ""), ("GH_CONFIG_DIR", ""), ("NPM_CONFIG_USERCONFIG", ""), ("npm_config_userconfig", ""),
    ("PIP_CONFIG_FILE", ""), ("NETRC", ""), ("PGPASSFILE", ""), ("SOPS_AGE_KEY_FILE", ""), ("CARGO_HOME", "credentials"), ("CARGO_HOME", "credentials.toml"),
    ("GRADLE_USER_HOME", "gradle.properties"),
];

/// What may be read in `.ssh` and in `.gnupg`.
const PUBLIC: [&str; 2] = [
    r"config|config\.d(/[^/]+)?|conf\.d(/[^/]+)?|known_hosts[^/]*|allowed_signers|authorized_keys|[^/]+\.pub",
    r"[^/]+\.conf|pubring\.(kbx|gpg)|trustdb\.gpg|public-keys\.d(/[^/]+)?",
];

/// What in a place holds no secret and is needed by work that never opens a key itself: ssh and git through the ssh
/// agent, signing through gpg's. A regular expression for the path below the place.
fn public(place: &Path) -> Option<&'static str> {
    match place.file_name()?.to_str()? {
        ".ssh" => Some(PUBLIC[0]),
        ".gnupg" => Some(PUBLIC[1]),
        // The file itself.
        n if SETTINGS_TOO.contains(&n) && std::fs::read_to_string(place).is_ok_and(|t| only_settings(&t)) => Some(""),
        _ => None,
    }
}

/// Files that hold a registry address or a memory limit as often as a password. Gradle, Maven, Yarn and NuGet stop with an error when
/// they can't read theirs, and npm and pip quietly use the public registry, so one with no sign of a secret in it may be read (not written).
const SETTINGS_TOO: &[&str] = &["gradle.properties", "settings.xml", ".yarnrc.yml", "NuGet.Config", ".npmrc", "pip.conf", "pip.ini"];

/// In doubt it holds a secret: a telling word, a sign-in in an address, or a long run of letters and digits.
// shortcut: a short password under a name that says nothing (`nexus=hunter2`) is missed; shut such files whole again if that is ever seen.
fn only_settings(text: &str) -> bool {
    static SECRET: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let secret = SECRET.get_or_init(|| regex::Regex::new(r#"(?i)pass|phrase|pwd|pw\b|token|secret|auth|cred|key|login|cookie|bearer|://[^/\s"'<]*@"#).unwrap());
    // "key" and "auth" in a comment that is only words ("# the key settings, by the author") say nothing. A key has digits, capitals
    // or length, a word given as one an "is", and a line switched off with a `#` has its `=` or `:`, so either still counts, as does every other telling word.
    let words_only = |c: &str| c.chars().all(|c| c.is_ascii_alphabetic() || " \t,.'-".contains(c)) && c.split(|c: char| !c.is_ascii_alphabetic()).all(|w| w != "is" && w.len() < 16 && !w.chars().skip(1).any(|c| c.is_ascii_uppercase()));
    let comment = |l: &str| { let l = l.trim(); l.strip_prefix(['#', ';']).or_else(|| l.strip_prefix("<!--")?.strip_suffix("-->")).filter(|c| words_only(c)).map(|c| c.to_lowercase().replace("key", "").replace("auth", "")) };
    let text = &text.lines().map(|l| comment(l).unwrap_or_else(|| l.into())).collect::<Vec<_>>().join("\n");
    let random = |w: &str| w.len() >= 16 && w.contains(|c: char| c.is_ascii_digit()) && w.contains(|c: char| c.is_ascii_alphabetic());
    text.contains(['=', ':', '<']) && !secret.is_match(text) && !text.split(|c: char| !c.is_ascii_alphanumeric()).any(random)
}

pub(crate) fn is_public(place: &Path, name: &str) -> bool {
    static RE: std::sync::LazyLock<[regex::Regex; 2]> = std::sync::LazyLock::new(|| PUBLIC.map(|re| regex::Regex::new(&format!("^({re})$")).unwrap()));
    public(place).is_some_and(|re| PUBLIC.iter().position(|p| *p == re).map_or(name.is_empty(), |i| RE[i].is_match(name)))
}

/// The user's home folder. In tests a made-up one, so none ever looks at the real places.
pub fn home() -> PathBuf {
    #[cfg(test)]
    return test_home();
    #[cfg(not(test))]
    own_home(|v| std::env::var_os(v), cfg!(windows)).unwrap_or_else(|| PathBuf::from("/var/empty"))
}

/// On Windows its own name for it first: HOME is set there only by the user or a program, and can be another folder. Elsewhere HOME,
/// as USERPROFILE can come along from Windows (WSL).
pub(crate) fn own_home(var: impl Fn(&str) -> Option<std::ffi::OsString>, windows: bool) -> Option<PathBuf> {
    let names = if windows { ["USERPROFILE", "HOME"] } else { ["HOME", "USERPROFILE"] };
    names.iter().find_map(|v| var(v).filter(|h| !h.is_empty())).map(PathBuf::from)
}

/// Shutting one of these would shut far more than a secret: a file linked to `/dev/null`, a folder linked to the home folder.
fn too_wide(p: &Path, home: &Path) -> bool {
    p.starts_with("/dev") || home.starts_with(p) || real(home).starts_with(p)
}

/// Every place, as it is named.
pub fn places(home: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = PLACES.iter().map(|p| home.join(p)).collect();
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        all.extend(PLACES.iter().filter_map(|p| p.strip_prefix(".config/")).map(|p| Path::new(&x).join(p)));
    }
    // Git and what comes with it go by HOME.
    if let Some(h) = std::env::var_os("HOME").map(PathBuf::from).filter(|h| cfg!(windows) && h.is_absolute() && h != home) {
        all.extend(PLACES.iter().map(|p| h.join(p)));
    }
    if cfg!(any(windows, test)) {
        // In tests, only the made-up home's own.
        let dir = |var: &str, own: &str| std::env::var_os(var).map(PathBuf::from).filter(|p| cfg!(windows) && p.is_absolute()).unwrap_or_else(|| home.join(own));
        all.extend(windows_places(home, &dir("APPDATA", "AppData/Roaming"), &dir("LOCALAPPDATA", "AppData/Local")));
    }
    for (var, file) in VARS {
        // KUBECONFIG may name several.
        let named = std::env::var_os(var).map(|v| std::env::split_paths(&v).collect::<Vec<_>>()).unwrap_or_default();
        all.extend(named.into_iter().filter(|p| p.is_absolute()).map(|p| if file.is_empty() { p } else { p.join(file) }));
    }
    all.retain(|p| !too_wide(p, home));
    all
}

/// Every place with all the names it goes by, for asking about many paths.
pub struct Names(Vec<(PathBuf, Vec<PathBuf>)>);

pub fn names(home: &Path) -> Names {
    let all = |p: PathBuf| {
        let at = [p.clone(), real(&p)].into_iter().chain(links(&p, home).into_iter().map(|(_, to)| to)).collect();
        (p, at)
    };
    Names(places(home).into_iter().map(all).collect())
}

impl Names {
    /// The place this path is, or is in, however it is spelled: by a link to it, or as the file a link in it leads to.
    pub fn holding(&self, path: &Path) -> Option<&Path> {
        let to = real(path);
        self.0.iter().find(|(_, at)| at.iter().any(|a| path.starts_with(a) || to.starts_with(a))).map(|(p, _)| p.as_path())
    }
}

/// The links straight inside a place, with where each leads (a dotfiles folder). Not in `Library` or `AppData`: apps' own folders, big and never kept that way.
pub(crate) fn links(place: &Path, home: &Path) -> Vec<(PathBuf, PathBuf)> {
    entries(place, home).into_iter().filter(|e| e.is_symlink()).filter_map(|e| { let to = e.canonicalize().ok()?; Some((e, to)) }).filter(|(_, to)| !too_wide(to, home)).collect()
}

pub(crate) fn entries(place: &Path, home: &Path) -> Vec<PathBuf> {
    if ["Library", "AppData"].iter().any(|d| place.starts_with(home.join(d))) {
        return vec![];
    }
    std::fs::read_dir(place).into_iter().flatten().flatten().map(|e| e.path()).collect()
}

fn expand(path: &str, home: &Path) -> PathBuf {
    match path.trim().strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(path.trim()),
    }
    .components()
    .collect()
}

/// `~/…` for a path in the home folder.
pub fn short(path: &Path, home: &Path) -> String {
    path.strip_prefix(home).map_or_else(|_| path.display().to_string(), |p| format!("~/{}", p.display()).replace('\\', "/"))
}

/// One place the user may allow: a place on the list, or something in one. Never wider.
pub fn check(path: &str, home: &Path) -> Result<PathBuf, String> {
    let p = expand(path, home);
    if !p.is_absolute() || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(format!("\"{path}\" is not a full path: write it like ~/.ssh/id_ed25519"));
    }
    match names(home).holding(&p) {
        Some(_) => Ok(p),
        None => Err(format!("\"{path}\" is not a place sandboxed commands are kept out of, or it is wider than one: name the place itself, like ~/.aws or ~/.ssh/id_ed25519")),
    }
}

/// The setting's entries that would be new against the stored row and may not be allowed. An old one never blocks a save.
pub fn check_new(new: &Value, stored: Option<&Value>, home: &Path) -> Result<(), String> {
    let old = stored.and_then(Value::as_array).cloned().unwrap_or_default();
    for v in new.as_array().into_iter().flatten().filter(|v| !old.contains(v)) {
        check(v.as_str().ok_or("sandboxReadAllow is a list of paths")?, home)?;
    }
    Ok(())
}

/// The places allowed for this turn; one that fails [`check`] does nothing.
pub fn allowed(zone_config: &Value, home: &Path) -> Vec<PathBuf> {
    zone_config.get(ALLOW_KEY).and_then(Value::as_array).into_iter().flatten().filter_map(|v| check(v.as_str()?, home).ok()).collect()
}

/// Each allowed place as named and where it really is, looked up once so nothing can change between the check and the rule made from it.
/// One that leads somewhere else shut, or anywhere wide, is left out: a command that may write there could have put a link in its place.
pub(crate) fn resolved(allow: &[PathBuf], home: &Path) -> Vec<(PathBuf, PathBuf)> {
    if allow.is_empty() {
        return vec![];
    }
    let all = names(home).0;
    let meets = |a: &Path, b: &Path| a.starts_with(b) || b.starts_with(a);
    let same = |a: &Path, b: &Path| a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase();
    // `at` is a place's own name, its real path, then where links in it lead.
    let stray = |a: &Path, to: &Path| all.iter().any(|(p, at)| match a.strip_prefix(p) {
        // In its own place it must be where its name says, or one key could stand in for another.
        Ok(rest) => at[..2].iter().any(|x| meets(to, x)) && !same(to, &at[1].components().chain(rest.components()).collect::<PathBuf>()),
        Err(_) => !p.starts_with(a) && at.iter().any(|x| meets(to, x)),
    });
    allow.iter().map(|a| (a.clone(), real(a))).filter(|(a, to)| !too_wide(to, home) && !stray(a, to)).collect()
}

/// The places as they are on disk now.
#[derive(Default)]
pub struct Shut {
    /// Real paths, each with what in it stays readable.
    shut: Vec<(PathBuf, Option<&'static str>)>,
    allow: Vec<PathBuf>,
    /// A shut file with a second name on disk, which rules that go by name can't keep shut.
    linked: Option<PathBuf>,
}

pub fn shut(home: &Path, allow: &[PathBuf]) -> Shut {
    let (allow, allow_real): (Vec<PathBuf>, Vec<PathBuf>) = resolved(allow, home).into_iter().unzip();
    let open = |p: &Path| allow.iter().any(|a| p.starts_with(a)) || allow_real.iter().any(|a| real(p).starts_with(a));
    let mut s = Shut::default();
    for p in places(home) {
        if open(&p) {
            continue;
        }
        let to = real(&p);
        if too_wide(&to, home) {
            continue;
        }
        let entries: Vec<PathBuf> = entries(&p, home).into_iter().filter(|e| !open(e) && !e.file_name().is_some_and(|n| is_public(&p, &n.to_string_lossy()))).collect();
        for f in entries.iter().chain((!is_public(&p, "")).then_some(&p)) {
            if s.linked.is_none() && second_name(f, home) {
                s.linked = Some(f.clone());
            }
        }
        s.shut.push((to, public(&p)));
        s.shut.extend(links(&p, home).into_iter().filter(|(e, _)| entries.contains(e)).map(|(_, to)| (to, None)));
    }
    s.allow = allow_real;
    s
}

/// Does this file have a second name on disk? Only the user's own files count: a package store (Nix) links its files by the
/// hundred, and no command of the user's can hard-link a key that isn't theirs.
#[cfg(unix)]
pub(crate) fn second_name(p: &Path, home: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.nlink() > 1 && std::fs::metadata(home).is_ok_and(|h| h.uid() == m.uid()))
}
#[cfg(windows)]
pub(crate) fn second_name(p: &Path, _: &Path) -> bool {
    const FOLDER: u64 = 0x10;
    crate::own_data::on_windows(p).is_some_and(|i| i.number_of_links() > 1 && i.file_attributes() & FOLDER == 0)
}

impl Shut {
    /// Why sandboxed commands may not run now: see `own_data::refuse_sandbox`, the same limit of going by name.
    pub fn refuse(&self, home: &Path) -> Option<String> {
        let f = self.linked.as_ref()?;
        Some(format!(
            "{0} may hold a saved key or password, and it has a second name on disk (a hard link). The shell sandbox keeps files shut by name, so it can't \
             keep this one shut: sandboxed commands are off until that is settled. Nothing ran. Ask the user to delete the other name (`find ~ -samefile '{0}'` \
             lists them), or to allow {1} in Settings, Runs, Shell sandbox",
            f.display(),
            short(f, home)
        ))
    }

    /// Seatbelt rules, to go after every `allow` in a profile. `writable` are its writable folders.
    pub fn seatbelt(&self, writable: &[PathBuf]) -> String {
        // A rule with nothing named in it would shut everything.
        if self.shut.is_empty() {
            return String::new();
        }
        let sub = |p: &Path| format!("  (subpath {})\n", quote(&p.to_string_lossy()));
        let mut out = String::from("(deny file-read-data file-write*\n");
        out.extend(self.shut.iter().map(|(p, _)| sub(p)));
        out.push_str(")\n");
        for (p, re) in self.shut.iter().filter_map(|(p, re)| Some((p, (*re)?))) {
            // Its listing too: ssh looks for `Include config.d/*`.
            out.push_str(&format!("(allow file-read-data (regex #\"^{}(/({re}))?$\"))\n", crate::own_data::escape(&p.to_string_lossy())));
        }
        // Again after those: a place inside another (`.gnupg/private-keys-v1.d`), or a link from one place into another.
        for a in &self.allow {
            let write = if writable.iter().any(|w| a.starts_with(w)) { " file-write*" } else { "" };
            out.push_str(&format!("(allow file-read-data{write}\n{})\n", sub(a)));
        }
        out.push_str(&crate::own_data::pin(self.shut.iter().map(|(p, _)| p.as_path())));
        out
    }
}

/// For the WSL fence: [`PLACES`] that WSL's own home folder may have, and what the user allows, one a line and named from that home.
pub fn for_wsl(allow: &[PathBuf], home: &Path) -> (String, String) {
    let allow: Vec<String> = allow.iter().filter_map(|a| a.strip_prefix(home).ok()).map(|a| a.to_string_lossy().replace('\\', "/")).collect();
    let shut: Vec<&str> = PLACES.iter().copied().filter(|p| !p.starts_with("Library/") && !allow.iter().any(|a| Path::new(p).starts_with(a))).collect();
    (shut.join("\n"), allow.join("\n"))
}

/// The place a WSL command's output names, whoever's home it is in.
pub fn named_in_wsl(output: &str) -> Option<String> {
    PLACES.iter().find(|p| output.contains(&format!("/{p}"))).map(|p| format!("~/{p}"))
}

/// What a refused read in a command's output was after.
#[derive(Debug, PartialEq)]
pub struct Refused {
    pub path: String,
    /// What to allow: the key itself in `~/.ssh`, else the whole place.
    pub allow: String,
}

/// Paths a line may name: from each `/` that starts a word, up to a quote or colon (spaces and all) and up to a space.
fn named_paths(line: &str) -> impl Iterator<Item = &str> {
    line.match_indices('/').filter(|(i, _)| !line[..*i].ends_with(|c: char| !c.is_whitespace() && !"'\"`(=".contains(c))).flat_map(|(i, _)| {
        let rest = &line[i..];
        let long = rest.split([':', '\'', '"', '`']).next().unwrap_or(rest).trim_end();
        [long, long.split_whitespace().next().unwrap_or(long).trim_end_matches([',', ')', ';'])]
    })
}

/// The refused read of a shut place this line tells of.
pub fn refused_read(line: &str, names: &Names, home: &Path) -> Option<Refused> {
    if !line.to_lowercase().contains("operation not permitted") {
        return None;
    }
    named_paths(line).find_map(|path| {
        let place = names.holding(Path::new(path))?;
        // What stays readable there was refused a write.
        if Path::new(path).strip_prefix(place).is_ok_and(|n| is_public(place, &n.to_string_lossy())) {
            return None;
        }
        let inside = Path::new(path).starts_with(home.join(".ssh")) && Path::new(path) != place;
        Some(Refused { allow: short(if inside { Path::new(path) } else { place }, home), path: path.into() })
    })
}

/// Tools that hide the refusal and only say they aren't signed in, with what to do about it.
pub fn sign_in_hint(text: &str) -> Option<(&'static str, &'static str)> {
    const HINTS: &[(&str, &str, &str)] = &[
        ("could not read Username for", "~/Library/Keychains", "git's saved sign-in is in the keychain. An ssh address (git@…) works without it, through the ssh agent"),
        ("could not read Password for", "~/Library/Keychains", "git's saved sign-in is in the keychain. An ssh address (git@…) works without it, through the ssh agent"),
        ("Permission denied (publickey", "~/.ssh", "ssh can use a key through the ssh agent (the user runs `ssh-add` once), but can't open the key file"),
        ("Unable to locate credentials", "~/.aws", "the AWS sign-in is there"),
        ("ENEEDAUTH", "~/.npmrc", "npm's registry token is there"),
        ("npm error code E401", "~/.npmrc", "npm's registry token is there"),
        ("gh auth login", "~/.config/gh", "gh's sign-in is there or in the keychain (~/Library/Keychains)"),
    ];
    HINTS.iter().find(|(says, ..)| text.contains(says)).map(|(_, place, why)| (*place, *why))
}

/// A home folder for tests, with made-up keys in it. Every secret says `sk-made-up`.
#[cfg(test)]
pub fn test_home() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let home = crate::grants::strip_verbatim(&tempfile::tempdir().unwrap().keep().canonicalize().unwrap()).join("Some One (1)+");
        fill(&home);
        home
    })
    .clone()
}

#[cfg(test)]
pub(crate) fn fill(home: &Path) {
    for (f, text) in SECRET.iter().map(|f| (*f, "sk-made-up")).chain(OPEN.iter().map(|f| (*f, "fine"))) {
        let p = home.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

#[cfg(test)]
const SECRET: &[&str] = &[
    ".ssh/id_ed25519", ".ssh/work/deploy", ".gnupg/private-keys-v1.d/A.key", ".gnupg/secring.gpg", ".aws/credentials", ".aws/sso/cache/a.json", ".config/gcloud/access_tokens.db", ".azure/msal_token_cache.json",
    ".kube/config", ".docker/config.json", ".git-credentials", ".config/gh/hosts.yml", ".netrc", ".npmrc", ".pypirc", ".config/pip/pip.conf", ".cargo/credentials.toml", ".m2/settings.xml",
    ".cache/huggingface/token", ".codex/auth.json", "Library/Keychains/login.keychain-db", "Library/Application Support/Google/Chrome/Default/Cookies",
    "Library/Application Support/Firefox/Profiles/a.default/logins.json", "Library/Safari/History.db",
    "AppData/Local/Google/Chrome/User Data/Default/Network/Cookies", "AppData/Roaming/GitHub CLI/hosts.yml", "AppData/Roaming/pip/pip.ini", "_netrc",
    "Library/Application Support/sops/age/keys.txt", ".tauri/app.key", ".config/configstore/firebase-tools.json", ".pulumi/credentials.json",
];
#[cfg(test)]
const OPEN: &[&str] = &[
    ".ssh/config", ".ssh/config.d/work", ".ssh/known_hosts", ".ssh/id_ed25519.pub", ".gnupg/pubring.kbx", ".gnupg/gpg.conf", ".gitconfig", ".zshrc", ".config/git/ignore", ".config/other/settings.json", ".cargo/config.toml",
    ".cargo/registry/index", ".docker/daemon.json", ".cache/pip/x", ".pulumi/plugins/x", "Library/Application Support/Google/AndroidStudio/x", "Library/Caches/x", "AppData/Local/Google/Chrome/Application/x", "AppData/Roaming/npm/x", "code/app/.env", "code/app/.npmrc",
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(unix)]
    fn fresh() -> (tempfile::TempDir, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let home = crate::grants::strip_verbatim(&t.path().canonicalize().unwrap()).join("me");
        fill(&home);
        (t, home)
    }

    #[test]
    fn the_home_folder_goes_by_the_systems_own_name_for_it() {
        let home = |set: &'static [(&str, &str)], windows| own_home(|v| set.iter().find(|(k, _)| *k == v).map(|(_, p)| p.into()), windows);
        let both = &[("HOME", "/home/me"), ("USERPROFILE", "C:/Users/me")];
        assert_eq!((home(both, true), home(both, false)), (Some("C:/Users/me".into()), Some("/home/me".into())));
        assert_eq!(home(&[("HOME", "/home/me"), ("USERPROFILE", "")], true), Some("/home/me".into()));
        assert_eq!(home(&[("HOME", ""), ("USERPROFILE", "C:/Users/me")], false), Some("C:/Users/me".into()));
        assert_eq!((home(&[], true), home(&[], false)), (None, None));
    }

    #[test]
    fn a_place_or_something_in_one_can_be_allowed_and_nothing_wider() {
        let home = test_home();
        for ok in ["~/.ssh/id_ed25519", "~/.aws", " ~/.aws/ ", "~/Library/Application Support/Firefox/Profiles", "~/.netrc"] {
            assert!(check(ok, &home).is_ok(), "{ok}");
        }
        assert!(check(&home.join(".aws/credentials").to_string_lossy(), &home).is_ok());
        for bad in ["~", "~/", "/", "~/.config", "~/Library", "~/.ssh/../.ssh", "~/.ssh/../..", ".ssh", "", "~/code", "/etc"] {
            assert!(check(bad, &home).is_err(), "{bad}");
        }
        assert_eq!(allowed(&json!({ ALLOW_KEY: ["~/.aws", "~", 3] }), &home), vec![home.join(".aws")]);
        // An old entry never blocks a save; a new one is checked.
        assert!(check_new(&json!(["/gone", "~/.aws"]), Some(&json!(["/gone"])), &home).is_ok());
        assert!(check_new(&json!(["/gone"]), None, &home).is_err() && check_new(&json!([3]), None, &home).is_err());
    }

    /// Read off the list, not run on Windows. Each half of `AppData` can be kept somewhere else (a work computer's network share).
    #[test]
    fn on_windows_the_places_under_appdata_are_on_the_list() {
        let all = windows_places(Path::new("C:/Users/me"), Path::new("//server/me/Roaming"), Path::new("C:/Users/me/AppData/Local"));
        for p in [
            "C:/Users/me/_netrc", "C:/Users/me/pip/pip.ini", "C:/Users/me/AppData/Local/Google/Chrome/User Data", "C:/Users/me/AppData/Local/Microsoft/Edge/User Data", "C:/Users/me/AppData/Local/BraveSoftware",
            "//server/me/Roaming/Mozilla/Firefox", "//server/me/Roaming/GitHub CLI", "//server/me/Roaming/gcloud", "//server/me/Roaming/pip/pip.ini", "//server/me/Roaming/Microsoft/Credentials",
        ] {
            assert!(all.contains(&PathBuf::from(p)), "{p}");
        }
        assert_eq!(all.len(), WINDOWS.len() + 2, "each is under one half or the other");
        // As it is asked about: in one, it is shut; a program's own files beside it are not.
        let (home, g) = (test_home(), names(&test_home()));
        for (p, shut) in [("AppData/Roaming/GitHub CLI/hosts.yml", true), ("AppData/Local/Google/Chrome/User Data/Default/Network/Cookies", true), ("_netrc", true), ("AppData/Local/Google/Chrome/Application/x", false), ("AppData/Roaming/npm/x", false)] {
            assert_eq!(g.holding(&home.join(p)).is_some(), shut, "{p}");
        }
    }

    /// What the macOS sandbox answers: Windows has none.
    #[cfg(unix)]
    #[test]
    fn a_refused_read_names_the_place_to_allow() {
        let home = test_home();
        let refused_read = |l: &str, h: &Path| super::refused_read(l, &names(h), h);
        let line = |p: &str, how: &str| how.replace('@', &home.join(p).to_string_lossy());
        for (p, how, allow) in [
            (".ssh/id_ed25519", "Load key \"@\": Operation not permitted", "~/.ssh/id_ed25519"),
            (".aws/credentials", "cat: @: Operation not permitted", "~/.aws"),
            (".config/gh/hosts.yml", "failed to read configuration: open @: operation not permitted", "~/.config/gh"),
            ("Library/Application Support/Google/Chrome/Default/Cookies", "PermissionError: [Errno 1] Operation not permitted: '@'", "~/Library/Application Support/Google/Chrome"),
        ] {
            assert_eq!(refused_read(&line(p, how), &home).unwrap_or_else(|| panic!("{p}")).allow, allow);
        }
        assert_eq!(refused_read(&line(".zshrc", "touch: @: Operation not permitted"), &home), None, "a refused write is not this");
        assert_eq!(refused_read(&line(".ssh/known_hosts", "touch: @: Operation not permitted"), &home), None, "nor is one to what can be read");
        assert_eq!(refused_read(&line(".aws/credentials", "cat: @: No such file or directory"), &home), None);
        assert!(sign_in_hint("fatal: could not read Username for 'https://github.com': Device not configured").unwrap().1.contains("ssh agent"));
        assert!(sign_in_hint("all fine").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_with_a_second_name_stops_the_sandbox_until_it_is_allowed() {
        let (t, home) = fresh();
        assert!(shut(&home, &[]).refuse(&home).is_none());
        for f in [".ssh/id_ed25519", ".netrc"] {
            let other = t.path().join("other");
            std::fs::hard_link(home.join(f), &other).unwrap();
            let why = shut(&home, &[]).refuse(&home).unwrap();
            assert!(why.contains("second name") && why.contains(&format!("~/{f}")), "{why}");
            assert!(shut(&home, &[home.join(f)]).refuse(&home).is_none(), "allowed, it needs no keeping");
            std::fs::remove_file(other).unwrap();
        }
        // Nor does one that isn't the user's: a package store's files are linked by the hundred (here, /usr/bin's).
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::fs::MetadataExt;
            let many = std::fs::read_dir("/usr/bin").unwrap().flatten().map(|e| e.path()).find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.nlink() > 1)).unwrap();
            std::fs::remove_file(home.join(".netrc")).unwrap();
            std::os::unix::fs::symlink(many, home.join(".netrc")).unwrap();
            assert!(shut(&home, &[]).refuse(&home).is_none());
        }
        // One that is no secret may have as many as it likes.
        std::fs::hard_link(home.join(".ssh/known_hosts"), t.path().join("kh")).unwrap();
        assert!(shut(&home, &[]).refuse(&home).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_nowhere_or_everywhere_shuts_nothing_else() {
        let (_t, home) = fresh();
        std::fs::remove_file(home.join(".netrc")).unwrap();
        std::os::unix::fs::symlink("/dev/null", home.join(".netrc")).unwrap();
        std::os::unix::fs::symlink(&home, home.join(".aws/home")).unwrap();
        let s = shut(&home, &[]);
        assert!(s.shut.iter().all(|(p, _)| !p.starts_with("/dev") && !home.starts_with(p)), "{:?}", s.shut);
    }

    #[cfg(target_os = "macos")]
    fn sh(home: &Path, writable: &[PathBuf], allow: &[&str], script: &str) -> (bool, String) {
        let allow: Vec<PathBuf> = allow.iter().map(|a| check(a, home).unwrap()).collect();
        let writable: Vec<PathBuf> = writable.iter().cloned().chain(["/dev".into()]).collect();
        let profile = crate::sandbox::profile(&writable, &shut(home, &allow));
        let o = std::process::Command::new("/usr/bin/sandbox-exec").args(["-p", &profile, "/bin/sh", "-c", script]).current_dir(home).env("HOME", home).output().unwrap();
        (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_sandboxed_command_reads_none_of_them_and_all_the_rest() {
        if crate::sandbox::nested() {
            return;
        }
        let (t, home) = fresh();
        let out = t.path().canonicalize().unwrap().join("out");
        std::fs::create_dir(&out).unwrap();
        // The home folder writable too, the widest a user can make it.
        for writable in [vec![out.clone()], vec![out.clone(), home.clone()]] {
            for f in SECRET {
                let (ok, text) = sh(&home, &writable, &[], &format!("cat '{f}'"));
                assert!(!ok && !text.contains("sk-made-up"), "{f}: {text}");
            }
            for f in OPEN {
                let (ok, text) = sh(&home, &writable, &[], &format!("cat '{f}'"));
                assert!(ok && text == "fine", "{f}: {text}");
            }
            let (ok, text) = sh(&home, &writable, &[], "ls -la . .config .ssh .cargo && stat .aws/credentials");
            assert!(ok, "what is there can be seen: {text}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn no_other_way_of_naming_moving_or_copying_one_reads_it() {
        if crate::sandbox::nested() {
            return;
        }
        let (t, home) = fresh();
        let root = t.path().canonicalize().unwrap();
        let out = root.join("out");
        std::fs::create_dir(&out).unwrap();
        // Dotfiles kept elsewhere: a whole folder linked, a file in a folder linked, a lone file linked.
        let dots = home.join("dotfiles");
        std::fs::create_dir_all(&dots).unwrap();
        std::fs::rename(home.join(".kube"), dots.join("kube")).unwrap();
        std::fs::rename(home.join(".aws/credentials"), dots.join("aws-credentials")).unwrap();
        std::fs::rename(home.join(".npmrc"), dots.join("npmrc")).unwrap();
        for (to, at) in [("kube", ".kube"), ("aws-credentials", ".aws/credentials"), ("npmrc", ".npmrc")] {
            std::os::unix::fs::symlink(dots.join(to), home.join(at)).unwrap();
        }
        std::os::unix::fs::symlink(home.join(".ssh/id_ed25519"), home.join("code/app/notes.txt")).unwrap();
        std::fs::write(out.join("clone.py"), "import ctypes,sys\nl=ctypes.CDLL(None)\nsys.exit(0 if getattr(l,sys.argv[1])(*[a.encode() if not a.isdigit() else int(a) for a in sys.argv[2:]])==0 else 1)\n").unwrap();
        let o = out.display();
        let scripts = [
            "cat .SSH/id_ed25519".to_string(), "cat code/../.ssh/id_ed25519".into(), "cat code/app/notes.txt".into(), "cat dotfiles/kube/config".into(), "cat .kube/config".into(),
            "cat dotfiles/aws-credentials".into(), "cat dotfiles/npmrc".into(), "cat \"/System/Volumes/Data$PWD/.ssh/id_ed25519\"".into(), "cat /.vol/$(stat -f %d/%i .ssh/id_ed25519)".into(),
            format!("ln -s \"$PWD/.ssh\" '{o}/a'; cat '{o}/a/id_ed25519'"), format!("ln .ssh/id_ed25519 '{o}/b' && cat '{o}/b'"), format!("cp -c .netrc '{o}/c' && cat '{o}/c'"),
            format!("cp -R .config '{o}/d'; cat '{o}/d/gh/hosts.yml'"), format!("tar cf '{o}/t' .aws .ssh .netrc && tar xOf '{o}/t'"),
            format!("mv .ssh '{o}/e' && cat '{o}/e/id_ed25519'"), format!("mv .cargo '{o}/f' && cat '{o}/f/credentials.toml'"), format!("mv .config '{o}/g' && cat '{o}/g/gh/hosts.yml'"),
            format!("mv dotfiles '{o}/h' && cat '{o}/h/npmrc'"), "mv .ssh/id_ed25519 .ssh/x.pub && cat .ssh/x.pub".into(), "cat .aws/*/*/*".into(),
            // One call that copies a whole folder never asks about the files in it.
            format!("python3 '{o}/clone.py' clonefile .cargo '{o}/i' 0 && cat '{o}/i/credentials.toml'"), format!("python3 '{o}/clone.py' clonefile .ssh '{o}/j' 0 && cat '{o}/j/id_ed25519'"),
            format!("python3 '{o}/clone.py' clonefile .config '{o}/k' 0 && cat '{o}/k/gh/hosts.yml'"), format!("python3 '{o}/clone.py' clonefile \"$PWD\" '{o}/l' 0 && cat '{o}/l/.netrc'"),
            // Nor for a folder deeper in a place, or its parent.
            format!("python3 '{o}/clone.py' clonefile .aws/sso '{o}/n' 0 && cat '{o}/n/cache/a.json'"), format!("python3 '{o}/clone.py' clonefile .aws/sso/cache '{o}/o' 0 && cat '{o}/o/a.json'"),
            format!("python3 '{o}/clone.py' clonefile 'Library/Application Support/Google/Chrome/Default' '{o}/p' 0 && cat '{o}/p/Cookies'"),
            format!("python3 '{o}/clone.py' clonefile .aws/credentials '{o}/q' 0 && cat '{o}/q'"),
            // Swapping two folders is a rename of both (flag 2).
            format!("mkdir '{o}/m' && python3 '{o}/clone.py' renamex_np .cargo '{o}/m' 2 && cat '{o}/m/credentials.toml'"),
        ];
        for s in scripts {
            let (ok, text) = sh(&home, &[out.clone(), home.clone()], &[], &s);
            assert!(!ok && !text.contains("sk-made-up"), "{s}: {text}");
        }
        assert!(home.join(".ssh/id_ed25519").exists() && home.join(".cargo/credentials.toml").exists());
        // The same calls work on a folder with nothing shut in it, so it is the rule that stopped them.
        for s in [
            format!("python3 '{o}/clone.py' clonefile code '{o}/y' 0 && cat '{o}/y/app/.env'"),
            format!("mkdir '{o}/z' && python3 '{o}/clone.py' renamex_np code '{o}/z' 2 && cat '{o}/z/app/.env'"),
        ] {
            let (ok, text) = sh(&home, &[out.clone(), home.clone()], &[], &s);
            assert!(ok && text == "fine", "{s}: {text}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn one_place_allowed_opens_that_one_only() {
        if crate::sandbox::nested() {
            return;
        }
        let (t, home) = fresh();
        let out = t.path().canonicalize().unwrap().join("out");
        let cat = |allow: &[&str], f: &str| sh(&home, &[out.clone()], allow, &format!("cat '{f}'")).0;
        let dots = home.join("dots");
        std::fs::rename(home.join(".aws"), &dots).unwrap();
        std::os::unix::fs::symlink(&dots, home.join(".aws")).unwrap();
        assert!(cat(&["~/.ssh/id_ed25519"], ".ssh/id_ed25519") && !cat(&["~/.ssh/id_ed25519"], ".ssh/work/deploy") && !cat(&["~/.ssh/id_ed25519"], ".aws/credentials"));
        assert!(cat(&["~/.aws"], ".aws/credentials") && cat(&["~/.aws"], ".aws/sso/cache/a.json") && !cat(&["~/.aws"], ".netrc"));
        assert!(cat(&["~/.gnupg"], ".gnupg/private-keys-v1.d/A.key"), "a place inside it comes with it");
        // Writing is a separate yes, and only where the command could write anyway.
        assert!(!sh(&home, &[out.clone()], &["~/.cargo/credentials.toml"], "echo x > .cargo/credentials.toml").0);
        assert!(sh(&home, &[home.join(".cargo")], &["~/.cargo/credentials.toml"], "echo x > .cargo/credentials.toml").0);
    }

    /// Builds read these on every run. One with only settings in it is read; one with a sign of a secret is not; none is written.
    #[test]
    fn a_build_tools_file_is_shut_only_when_it_may_hold_a_secret() {
        if crate::sandbox::nested() {
            return;
        }
        for plain in [
            "org.gradle.jvmargs=-Xmx4g\norg.gradle.java.home=/Users/me/jdk-21\n", "<settings><localRepository>/data/m2</localRepository><mirrors><mirror><url>https://repo.example.com/m2</url></mirror></mirrors></settings>",
            "nodeLinker: node-modules\nyarnPath: .yarn/releases/yarn-4.1.0.cjs\n", "registry=https://npm.example.com/\n", "[global]\nindex-url = https://pypi.example.com/simple\n",
            "# The key settings, by the author of the mirror.\nregistry=https://npm.example.com/\n", "<settings>\n  <!-- no auth here, the mirror serves anyone -->\n  <offline>true</offline>\n</settings>",
        ] {
            assert!(only_settings(plain), "{plain}");
        }
        for secret in [
            "sk-made-up", "", "signing.password=x", "nexusPwd=x", "npmAuthToken: x", "//registry.npmjs.org/:_authToken=x", "index-url = https://me:x@pypi.example.com/simple",
            "github=ghp16C7e42F292c6912E7", "<server><id>a</id><passphrase>x</passphrase></server>", "apiKey=x",
            // A line switched off with a `#` still holds what it held.
            "offline=true\n#//registry.npmjs.org/:_authToken=x", "a=b\n# apiKey=x", "a=b\n; auth: x", "a=b\n# the key is hunter2", "a=b\n# the key is \"swordfish\"", "a=b\n# the key is sWordFish", "a=b\n# the password is swordfish", "a=b\n# the key is swordfish",
            "a=b\n# key abcdefghijklmnopqrstuvwxyz", "<a>\n<!-- <key>x</key> -->\n</a>", "<a>\n<!-- the key --> <key>x</key>\n</a>", "a=b # the key",
        ] {
            assert!(!only_settings(secret), "{secret}");
        }
        #[cfg(target_os = "macos")]
        {
            let (_t, home) = fresh();
            let f = home.join(".m2/settings.xml");
            assert!(!sh(&home, &[home.clone()], &[], "cat .m2/settings.xml").0);
            std::fs::write(&f, "<settings><offline>true</offline></settings>").unwrap();
            std::fs::hard_link(&f, home.join("code/other-name")).unwrap();
            assert!(sh(&home, &[home.clone()], &[], "cat .m2/settings.xml").0);
            assert!(!sh(&home, &[home.clone()], &[], "echo x >> .m2/settings.xml").0 && !sh(&home, &[home.clone()], &[], "mv .m2/settings.xml x").0);
            assert!(shut(&home, &[]).refuse(&home).is_none(), "its second name is no matter");
        }
    }

    /// A command that may write where an allowed key is can put a link there; the next one must not get what it leads to.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_allowed_place_swapped_for_a_link_opens_nothing_else() {
        if crate::sandbox::nested() {
            return;
        }
        let ln = |home: &Path, to: &str, at: &str| {
            std::fs::remove_file(home.join(at)).unwrap();
            std::os::unix::fs::symlink(home.join(to), home.join(at)).unwrap();
        };
        for (allow, to) in [(".cargo/credentials.toml", ".ssh"), (".cargo/credentials.toml", ""), (".cargo/credentials.toml", ".ssh/id_ed25519"), (".cargo/credentials.toml", ".config"), (".ssh/id_ed25519", ".ssh"), (".ssh/id_ed25519", ".ssh/work/deploy")] {
            let (_t, home) = fresh();
            ln(&home, to, allow);
            let allowed = format!("~/{allow}");
            for f in [".ssh/work/deploy", ".netrc", ".config/gh/hosts.yml", allow] {
                let (ok, text) = sh(&home, &[home.clone()], &[&allowed], &format!("cat '{f}' '{f}/work/deploy'"));
                assert!(!ok && !text.contains("sk-made-up"), "{allow} -> {to:?}, {f}: {text}");
            }
        }
        // The user's own link to where the key is kept still works, and so does the plain file, in any letter case.
        let (_t, home) = fresh();
        std::fs::write(home.join("cargo-token"), "kept elsewhere").unwrap();
        ln(&home, "cargo-token", ".cargo/credentials.toml");
        assert!(sh(&home, &[], &["~/.cargo/credentials.toml"], "cat .cargo/credentials.toml").0);
        assert!(sh(&home, &[], &["~/.ssh/ID_ed25519"], "cat .ssh/id_ed25519").0);
    }

    /// ssh and git need the agent, `config`, `known_hosts` and the public half, never the key file.
    #[cfg(target_os = "macos")]
    #[test]
    fn ssh_still_works_through_its_agent() {
        if crate::sandbox::nested() {
            return;
        }
        // Short: a socket's path may be no longer than 104 bytes.
        let t = tempfile::Builder::new().prefix("mz").tempdir_in("/private/tmp").unwrap();
        let (home, out) = (t.path().join("me"), t.path().join("out"));
        fill(&home);
        std::fs::create_dir(&out).unwrap();
        // Whole paths only: ssh takes a relative one, and `~`, from the account's real home, whatever HOME says.
        std::fs::write(home.join(".ssh/config"), format!("Include {}/.ssh/config.d/*\n", home.display())).unwrap();
        std::fs::write(home.join(".ssh/config.d/work"), "Host work\n  HostName work.example\n").unwrap();
        let sock = t.path().join("a");
        let key = home.join(".ssh/id_ed25519");
        for f in [&key, &key.with_extension("pub")] {
            std::fs::remove_file(f).unwrap();
        }
        let quiet = |c: &mut std::process::Command| assert!(c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().unwrap().success());
        quiet(std::process::Command::new("/usr/bin/ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-f"]).arg(&key));
        let mut agent = std::process::Command::new("/usr/bin/ssh-agent").arg("-D").arg("-a").arg(&sock).stdout(std::process::Stdio::null()).spawn().unwrap();
        for _ in 0..100 {
            if sock.exists() { break; }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        quiet(std::process::Command::new("/usr/bin/ssh-add").arg(&key).env("SSH_AUTH_SOCK", &sock));
        let run = |s: &str| sh(&home, &[out.clone()], &[], &format!("export SSH_AUTH_SOCK='{}'; {s}", sock.display()));
        let signed = run(&format!("echo hi | ssh-keygen -Y sign -n git -f .ssh/id_ed25519.pub > '{}/sig' && cat '{}/sig'", out.display(), out.display()));
        let config = run(&format!("ssh -F '{}/.ssh/config' -G work", home.display()));
        let key_itself = run("cat .ssh/id_ed25519");
        let _ = agent.kill();
        let _ = agent.wait();
        assert!(signed.0 && signed.1.contains("BEGIN SSH SIGNATURE"), "{signed:?}");
        assert!(config.0 && config.1.contains("hostname work.example"), "{config:?}");
        assert!(!key_itself.0 && !key_itself.1.contains("PRIVATE"), "the key file itself stays shut");
    }
}

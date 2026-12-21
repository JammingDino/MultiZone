//! Keeps an agent's own tools out of places with saved keys ([`secret_places`]) unless the user said so (docs/SANDBOX.md).
//!
//! One question, [`needs`], asked about every tool call twice. The turn loop asks it to put the call to the user, or to
//! refuse it where nobody is there or commands are sandboxed. `tools::dispatch` asks it again and runs nothing that still
//! needs a yes. The user's yes is for that one call ([`approve`]); `sandboxReadAllow` is the standing one.

use crate::approvals::{call_paths, category_for, Category};
use crate::own_data::{id, real, Id};
use crate::secret_places::{self, entries, is_public, links, short};
use crate::tools::filesystem;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// The paths the user said yes to for this one call. In the call's own copy of the zone config, never in the turn's.
pub const APPROVED_KEY: &str = "saved_keys_approved";

/// Something a call would open or reach that only the user can say yes to.
#[derive(Debug, Clone, PartialEq)]
pub struct Need {
    pub path: PathBuf,
    /// What to allow in Settings: the key itself in `~/.ssh`, else the whole place. `None` for a folder that has such places in it.
    pub allow: Option<String>,
}

struct Place {
    name: PathBuf,
    real: PathBuf,
    id: Option<Id>,
    /// Links straight inside it, with where each leads.
    links: Vec<(PathBuf, PathBuf)>,
}

/// The places as they are on disk now, and what the user has allowed. Take one for a whole call.
pub struct Guard {
    home: PathBuf,
    places: Vec<Place>,
    allow: Vec<PathBuf>,
}

impl Guard {
    pub fn new(zone_config: &Value) -> Self {
        let home = secret_places::home();
        let listed = |v: Option<&Value>| v.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect::<Vec<_>>();
        // A file the user handed the chat is their yes to that file; a folder is not one to every key in it.
        let handed = listed(zone_config.pointer("/file_system/granted_roots")).into_iter().filter(|p| p.is_file());
        let allow = secret_places::allowed(zone_config, &home).into_iter().chain(listed(zone_config.get(APPROVED_KEY))).chain(handed).map(|p| real(&p)).collect();
        let places = secret_places::places(&home).into_iter().map(|p| Place { real: real(&p), id: id(&p), links: links(&p, &home), name: p }).collect();
        Self { home, places, allow }
    }

    /// The shut place this path is in, however it is spelled. What is no secret there (ssh's `config`, `*.pub`) may be read, not written.
    pub fn holding(&self, path: &Path, write: bool) -> Option<&Path> {
        let to = real(path);
        if self.allow.iter().any(|a| to.starts_with(a)) {
            return None;
        }
        // `/System/Volumes/Data/…` and the like are other names for the same folder.
        let above: Vec<(Id, &Path)> = to.ancestors().filter_map(|a| Some((id(a)?, a))).collect();
        let plain = !path.components().any(|c| c == Component::ParentDir);
        let inside = |p: &Place| -> Option<PathBuf> {
            let at = above.iter().find(|(i, _)| Some(i) == p.id.as_ref()).map(|(_, a)| *a);
            to.strip_prefix(&p.real).ok().or_else(|| to.strip_prefix(at?).ok()).map(Path::to_path_buf)
                .or_else(|| p.links.iter().find(|(_, l)| to.starts_with(l)).and_then(|(e, _)| Some(e.strip_prefix(&p.name).ok()?.to_path_buf())))
                .or_else(|| path.strip_prefix(&p.name).ok().filter(|_| plain).map(Path::to_path_buf))
        };
        let shut = |p: &&Place| inside(p).is_some_and(|name| write || !is_public(&p.name, &name.to_string_lossy()));
        self.places.iter().find(shut).map(|p| p.name.as_path()).or_else(|| self.linked(&to))
    }

    /// The place whose file this is under a second name (a hard link).
    fn linked(&self, to: &Path) -> Option<&Path> {
        if !secret_places::second_name(to) {
            return None;
        }
        let i = id(to)?;
        let has = |p: &&Place| entries(&p.name, &self.home).iter().chain([&p.name]).any(|e| id(e).as_ref() == Some(&i) && !e.file_name().is_some_and(|n| is_public(&p.name, &n.to_string_lossy())));
        self.places.iter().find(has).map(|p| p.name.as_path())
    }

    /// Is there a shut place somewhere below this folder?
    pub fn above_one(&self, dir: &Path) -> bool {
        let to = real(dir);
        let i = id(dir);
        let over = |p: &Path| p.starts_with(&to) || i.is_some() && p.ancestors().any(|a| id(a) == i);
        let open = |p: &Path| self.allow.iter().any(|a| p.starts_with(a));
        self.places.iter().filter(|p| p.id.is_some()).any(|p| [&p.real].into_iter().chain(p.links.iter().map(|(_, l)| l)).any(|at| !open(at) && over(at)))
    }

    /// Would a chat given this folder reach the shut places: one of them, the home folder, or anything above either?
    fn too_wide(&self, dir: &Path) -> bool {
        real(&self.home).starts_with(real(dir)) || self.above_one(dir)
    }

    fn need(&self, path: &Path, place: &Path) -> Need {
        // As `secret_places::refused_read`: one key in `~/.ssh`, else the place.
        let one = place == self.home.join(".ssh") && path.starts_with(place) && path != place;
        Need { path: path.into(), allow: Some(short(if one { path } else { place }, &self.home)) }
    }
}

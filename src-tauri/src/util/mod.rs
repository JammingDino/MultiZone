pub mod atomic;
pub mod children;
pub mod folder_read;
pub mod names;
pub mod program;

/// A named test profile from `MULTIZONE_PROFILE` (letters, digits, `-` and `_`,
/// up to 32): its own data folder and no single-instance hand-off, so several
/// copies of the app can run side by side, each on its own database. Anything
/// else in the variable is ignored rather than turned into a path.
pub fn profile() -> Option<String> {
    profile_name(std::env::var("MULTIZONE_PROFILE").ok()?)
}

fn profile_name(name: String) -> Option<String> {
    let ok = !name.is_empty()
        && name.len() <= 32
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then_some(name)
}

/// The app on a phone by itself, where nothing can start a program
/// (docs/PHONE_STANDALONE.md). A debug build also takes `MULTIZONE_PHONE=1`, to
/// drive the phone's rules on a computer; it only ever takes abilities away.
pub fn on_phone() -> bool {
    #[cfg(test)]
    if TEST_PHONE.get() {
        return true;
    }
    cfg!(mobile) || (cfg!(debug_assertions) && std::env::var_os("MULTIZONE_PHONE").is_some())
}

#[cfg(test)]
thread_local! {
    /// A test's own phone: `#[tokio::test]` stays on one thread, so others never see it.
    pub static TEST_PHONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The app's data folder: the platform's, or `profiles/<name>` inside it.
pub fn data_dir(app: &tauri::AppHandle) -> Result<std::path::PathBuf, tauri::Error> {
    use tauri::Manager;
    let base = app.path().app_data_dir()?;
    Ok(match profile() {
        Some(name) => base.join("profiles").join(name),
        None => base,
    })
}

#[cfg(test)]
mod profile_tests {
    use super::profile_name;

    #[test]
    fn a_profile_name_is_a_plain_word_never_a_path() {
        assert_eq!(profile_name("agent-2".into()).as_deref(), Some("agent-2"));
        assert_eq!(profile_name("w_1".into()).as_deref(), Some("w_1"));
        for bad in ["", "../x", "a/b", "a b", ".", &"x".repeat(33)] {
            assert_eq!(profile_name(bad.into()), None, "{bad:?}");
        }
    }
}

//! Windows toasts that can be taken away again (R25).
//!
//! The notification plugin can show a toast on Windows but not remove one, so a
//! chat's notices piled up in Action Center. A chat's toasts are shown here with
//! the chat's id as their group, and opening the chat removes that group. Other
//! systems have the plugin (or the phone's own path) and these do nothing.

/// Show a toast in the chat's group. An error means "use the plugin instead".
#[tauri::command(root = "crate")]
pub fn toast_show(app: tauri::AppHandle, chat_id: String, title: String, body: Option<String>) -> Result<(), String> {
    #[cfg(windows)]
    return imp::show(&app.config().identifier, &chat_id, &title, body.as_deref().unwrap_or("")).map_err(|e| e.to_string());
    #[cfg(not(windows))]
    {
        let _ = (app, chat_id, title, body);
        Err("not Windows".into())
    }
}

/// Remove every toast of the chat from Action Center.
#[tauri::command(root = "crate")]
pub fn toast_clear(app: tauri::AppHandle, chat_id: String) -> Result<(), String> {
    #[cfg(windows)]
    return imp::clear(&app.config().identifier, &chat_id).map_err(|e| e.to_string());
    #[cfg(not(windows))]
    {
        let _ = (app, chat_id);
        Ok(())
    }
}

/// The group and tag: short, and the same number the phone uses for the chat.
#[cfg_attr(not(windows), allow(dead_code))]
fn group_of(chat_id: &str) -> String {
    format!("chat-{}", crate::phone_notify::chat_note_id(chat_id))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

#[cfg(windows)]
mod imp {
    use super::{group_of, xml_escape};
    use windows::{
        core::HSTRING,
        Data::Xml::Dom::XmlDocument,
        UI::Notifications::{ToastNotification, ToastNotificationManager},
    };

    pub fn show(aumid: &str, chat_id: &str, title: &str, body: &str) -> windows::core::Result<()> {
        let xml = format!(
            "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
            xml_escape(title),
            xml_escape(body)
        );
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        let group = HSTRING::from(group_of(chat_id));
        toast.SetGroup(&group)?;
        toast.SetTag(&group)?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(aumid))?.Show(&toast)
    }

    pub fn clear(aumid: &str, chat_id: &str) -> windows::core::Result<()> {
        ToastNotificationManager::History()?.RemoveGroupWithId(&HSTRING::from(group_of(chat_id)), &HSTRING::from(aumid))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_is_stable_and_xml_is_escaped() {
        assert_eq!(group_of("abc"), group_of("abc"));
        assert_ne!(group_of("abc"), group_of("abd"));
        assert_eq!(xml_escape("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&apos;");
    }
}

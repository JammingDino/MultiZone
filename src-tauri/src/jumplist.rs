//! The taskbar and Start-menu list (R27): start MultiZone on the built-in chip, the
//! graphics card, or with no graphics chip at all. Each entry is MultiZone itself with
//! `--graphics=…` (see `graphics`), for that start only. Windows only, best-effort:
//! a list that can't be built is simply not there. A copy already running takes the
//! click as "show me the window" and keeps its own graphics until it is closed.

use windows::core::{Interface, Result, HSTRING, PWSTR};
use windows::Win32::Storage::EnhancedStorage::PKEY_Title;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ShellLink};

const ENTRIES: [(&str, &str); 3] = [
    ("Start on built-in graphics", "--graphics=builtIn"),
    ("Start on graphics card", "--graphics=card"),
    ("Start without graphics (safe mode)", "--graphics=off"),
];

/// Own thread, own COM apartment; never blocks or fails the start.
pub fn install() {
    if crate::util::profile().is_some() {
        return;
    }
    std::thread::spawn(|| {
        if let Err(e) = unsafe { build() } {
            tracing::info!("no taskbar list: {e}");
        }
    });
}

unsafe fn build() -> Result<()> {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let exe = HSTRING::from(std::env::current_exe().map_err(|e| windows::core::Error::new(windows::core::HRESULT(-1), e.to_string()))?.as_os_str());
    let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
    let mut slots = 0u32;
    let _removed: IObjectArray = list.BeginList(&mut slots)?;
    let tasks: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
    for (title, arg) in ENTRIES {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&exe)?;
        link.SetArguments(&HSTRING::from(arg))?;
        link.SetIconLocation(&exe, 0)?;
        let store: IPropertyStore = link.cast()?;
        // A by-hand string value (the shell wants VT_LPWSTR); forgotten so its clear doesn't free our buffer.
        let text: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let mut value = PROPVARIANT::default();
        let inner = &mut *value.Anonymous.Anonymous;
        inner.vt = VT_LPWSTR;
        inner.Anonymous.pwszVal = PWSTR(text.as_ptr() as *mut u16);
        let set = store.SetValue(&PKEY_Title, &value);
        std::mem::forget(value);
        set?;
        store.Commit()?;
        tasks.AddObject(&link)?;
    }
    list.AddUserTasks(&tasks.cast::<IObjectArray>()?)?;
    list.CommitList()
}

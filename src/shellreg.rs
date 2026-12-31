//! What Windows knows of the app: the file type it opens, and that it starts with Windows.
//! Both are the person's own settings (HKEY_CURRENT_USER) and need no administrator.

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW,
    RegSetKeyValueW,
};

/// The name of the app's documents among the file types.
const KIND: &str = "SymphonyCanvas.Document";
const NAME: &str = "Symphony Canvas";

/// Under which all of it is: the tests have a place of their own, and never write where
/// Windows looks.
fn under(path: &str) -> String {
    if cfg!(test) {
        format!(
            "Software\\SymphonyCanvasTest-{}\\{path}",
            std::process::id()
        )
    } else {
        format!("Software\\{path}")
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn said(code: u32) -> Result<(), String> {
    match code {
        ERROR_SUCCESS => Ok(()),
        code => Err(std::io::Error::from_raw_os_error(code as i32).to_string()),
    }
}

/// Writes a text value (`name` empty: the key's own), making the key.
fn set(key: &str, name: &str, value: &str) -> Result<(), String> {
    let (key, name, value) = (wide(&under(key)), wide(name), wide(value));
    // SAFETY: the strings end with a zero and live through the call; the size is in bytes.
    said(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            (value.len() * 2) as u32,
        )
    })
}

fn get(key: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(&under(key)), wide(name));
    let mut buf = [0u16; 2048];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: the buffer and its size in bytes match; the strings end with a zero.
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    (code == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..len]))
}

/// Takes a value away; one that is not there is as good.
fn drop_value(key: &str, name: &str) -> Result<(), String> {
    let (key, name) = (wide(&under(key)), wide(name));
    // SAFETY: the strings end with a zero and live through the call.
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        code => said(code),
    }
}

/// Takes a key of the app's own away with all under it.
fn drop_key(key: &str) -> Result<(), String> {
    let key = wide(&under(key));
    // SAFETY: as above.
    match unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        code => said(code),
    }
}

fn exe() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(exe.display().to_string())
}

const RUN: &str = "Microsoft\\Windows\\CurrentVersion\\Run";

/// Whether Windows opens the app's files with this copy of it, and starts it.
pub(crate) fn state() -> (bool, bool) {
    let Ok(exe) = exe() else {
        return (false, false);
    };
    let of_this = |s: Option<String>| s.is_some_and(|s| s.starts_with(&format!("\"{exe}\"")));
    let ours = get(&format!("Classes\\.{}", crate::recent::EXTENSION), "");
    let opens = get(&format!("Classes\\{KIND}\\shell\\open\\command"), "");
    (
        ours.as_deref() == Some(KIND) && of_this(opens),
        of_this(get(RUN, NAME)),
    )
}

/// Has Windows open the app's files with it, or no longer.
pub(crate) fn open_files(on: bool) -> Result<(), String> {
    let ours = format!("Classes\\.{}", crate::recent::EXTENSION);
    let kind = format!("Classes\\{KIND}");
    // A `.json` file is offered to it, and stays with the program it has.
    let json = "Classes\\.json\\OpenWithProgids";
    if on {
        let exe = exe()?;
        set(&kind, "", NAME)?;
        set(&format!("{kind}\\DefaultIcon"), "", &format!("\"{exe}\",0"))?;
        let command = format!("\"{exe}\" \"%1\"");
        set(&format!("{kind}\\shell\\open\\command"), "", &command)?;
        set(json, KIND, "")?;
        set(&ours, "", KIND)?;
    } else {
        // Another program may have taken the type over since.
        if get(&ours, "").as_deref() == Some(KIND) {
            drop_key(&ours)?;
        }
        drop_value(json, KIND)?;
        drop_key(&kind)?;
    }
    #[cfg(not(test))]
    // SAFETY: tells the file manager that types changed; no pointers.
    unsafe {
        use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
        SHChangeNotify(
            SHCNE_ASSOCCHANGED as i32,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
    Ok(())
}

pub(crate) fn start_with_windows(on: bool) -> Result<(), String> {
    if on {
        let command = format!("\"{}\" {}", exe()?, crate::recent::MINIMIZED);
        set(RUN, NAME, &command)
    } else {
        drop_value(RUN, NAME)
    }
}

/// Takes away what the tests wrote.
#[cfg(test)]
pub(crate) fn clean() {
    let key = wide(under("").trim_end_matches('\\'));
    // SAFETY: the string ends with a zero and lives through the call.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The registry of the tests is one place: one test for all of it.
    #[test]
    fn windows_opens_the_files_and_starts_the_app_while_asked_to() {
        assert!(under("x").contains("SymphonyCanvasTest-"));
        assert_eq!(state(), (false, false));
        open_files(true).unwrap();
        assert_eq!(state(), (true, false));
        start_with_windows(true).unwrap();
        assert_eq!(state(), (true, true));
        assert!(get(RUN, NAME).unwrap().ends_with("\" --minimized"));
        let command = get(&format!("Classes\\{KIND}\\shell\\open\\command"), "");
        assert!(command.unwrap().ends_with(".exe\" \"%1\""));
        // Off twice is as good as once.
        for _ in 0..2 {
            open_files(false).unwrap();
            start_with_windows(false).unwrap();
            assert_eq!(state(), (false, false));
        }
        assert_eq!(get("Classes\\.json\\OpenWithProgids", KIND), None);
        // A type another program took over stays that one's.
        open_files(true).unwrap();
        let ours = format!("Classes\\.{}", crate::recent::EXTENSION);
        set(&ours, "", "Other.App").unwrap();
        open_files(false).unwrap();
        assert_eq!(get(&ours, "").as_deref(), Some("Other.App"));
        clean();
        assert_eq!(get(&ours, ""), None);
    }
}

//! One copy of the app per save file.
//!
//! Two copies both autosaved the same file (each overwriting the other's canvas), and the
//! second offered to "resume" the run the first was still making, paying for it twice. A
//! lock is taken at start (a named mutex on Windows, a locked file elsewhere); a second
//! copy brings the first window forward when it can, says so, and exits. On Windows a
//! locked file next to the save file is taken too: the mutex is seen only in its own
//! session, and the save file is the same from every one.

/// What starting found.
#[derive(Debug)]
pub enum Start {
    /// This is the only copy; the lock is held while the value lives.
    First(Lock),
    /// Another copy holds the lock.
    AlreadyRunning,
}

/// The held lock. Released (by the system, too, on a crash) when the process ends.
#[derive(Debug)]
pub struct Lock {
    #[cfg(windows)]
    handle: isize,
    /// The locked file; None when no lock could be had.
    _file: Option<std::fs::File>,
}

impl Lock {
    /// A start without a lock: better than not starting at all.
    fn none() -> Self {
        Lock {
            #[cfg(windows)]
            handle: 0,
            _file: None,
        }
    }
}

/// Takes the locks for the save file `store`: `acquire` of its `lock_name`, and on Windows
/// also a locked file next to it (`<save>.lock`), which a copy in another session (another
/// Remote Desktop or switched-to login of the same person) holds too.
pub fn acquire_for(store: &std::path::Path) -> Start {
    with_file_lock(acquire(&lock_name(store)), store)
}

#[cfg(windows)]
fn with_file_lock(start: Start, store: &std::path::Path) -> Start {
    match start {
        Start::First(mut lock) => match lock_file(&store.with_extension("lock")) {
            Ok(file) => {
                lock._file = file;
                Start::First(lock)
            }
            Err(Taken) => Start::AlreadyRunning,
        },
        other => other,
    }
}

#[cfg(not(windows))]
fn with_file_lock(start: Start, _store: &std::path::Path) -> Start {
    start
}

/// Another process holds the file lock.
#[cfg(any(windows, test))]
#[derive(Debug)]
struct Taken;

/// Locks the file at `path` (made if missing) while the returned file lives. Ok(None): no
/// lock to be had (the folder cannot be written), which does not stop a start.
#[cfg(any(windows, test))]
fn lock_file(path: &std::path::Path) -> Result<Option<std::fs::File>, Taken> {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
    else {
        return Ok(None);
    };
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Err(Taken),
        Err(std::fs::TryLockError::Error(_)) => Ok(None),
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.handle != 0 {
            // SAFETY: the handle came from CreateMutexW and is closed once, here.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle as _);
            }
        }
    }
}

/// The lock name for this user's save file: per session (`Local\`), and per save file so
/// a copy with another settings folder is not counted.
pub fn lock_name(store: &std::path::Path) -> String {
    let digest = crate::skills::sha256_hex(store.to_string_lossy().to_lowercase().as_bytes());
    format!("Local\\SymphonyCanvas-{}", &digest[..16])
}

/// Takes the lock `name`, or says another process (or an earlier call) has it.
#[cfg(windows)]
pub fn acquire(name: &str) -> Start {
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: `wide` is a NUL-terminated UTF-16 string alive for the call.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
    if handle.is_null() {
        // SAFETY: reads the calling thread's last error, set by CreateMutexW just above.
        if unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
            // The mutex is there, made by a copy this one may not open: one run as
            // administrator. Taken for "no lock", the second copy started anyway.
            return Start::AlreadyRunning;
        }
        // No lock to be had (out of handles, a name taken by another kind of object):
        // starting anyway is better than not starting at all.
        return Start::First(Lock::none());
    }
    // SAFETY: reads the calling thread's last error, set by CreateMutexW just above.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let lock = Lock {
        handle: handle as isize,
        _file: None,
    };
    if existed {
        drop(lock);
        Start::AlreadyRunning
    } else {
        Start::First(lock)
    }
}

/// Takes the lock `name` as a locked file in this user's runtime (or temporary) folder.
/// The system drops the lock when the process ends, a crash included.
#[cfg(not(windows))]
pub fn acquire(name: &str) -> Start {
    // `Local\` scopes a Windows name to the session; here the folder does.
    let file_name = name.rsplit('\\').next().unwrap_or(name);
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .filter(|d| d.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let opened = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(format!("{file_name}.lock")));
    let Ok(file) = opened else {
        return Start::First(Lock::none());
    };
    match file.try_lock() {
        Ok(()) => Start::First(Lock { _file: Some(file) }),
        Err(std::fs::TryLockError::WouldBlock) => Start::AlreadyRunning,
        Err(std::fs::TryLockError::Error(_)) => Start::First(Lock::none()),
    }
}

/// The full path of a running process's program (None: gone, or not ours to ask).
#[cfg(windows)]
fn image_of(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    // SAFETY: plain query calls on a handle opened and closed here.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut code = 0u32;
        let alive = GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE as u32;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let named = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if !alive {
            return None;
        }
        Some(if named != 0 {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        })
    }
}

/// Whether process `pid` is still running.
#[cfg(windows)]
pub fn process_alive(pid: u32) -> bool {
    pid != 0 && image_of(pid).is_some()
}

#[cfg(unix)]
pub fn process_alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid == 0 {
        return false;
    }
    // SAFETY: signal 0 sends nothing; it only asks whether the process exists. A process
    // of another user exists too, though it may not be signalled (EPERM).
    let sent = unsafe { libc::kill(pid, 0) };
    sent == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(any(windows, unix)))]
pub fn process_alive(pid: u32) -> bool {
    pid != 0 && std::path::Path::new(&format!("/proc/{pid}")).exists()
}

/// Whether `pid` is a running copy of this program (same file name): a pid of an ended
/// copy that Windows gave to some other program does not count.
pub fn is_running_copy(pid: u32) -> bool {
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    #[cfg(windows)]
    {
        let Some(image) = image_of(pid) else {
            return false;
        };
        let name = |p: &str| {
            std::path::Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
        };
        let ours = std::env::current_exe()
            .ok()
            .and_then(|p| name(&p.to_string_lossy()));
        // Unknown names (access refused) count as a copy: offering a resume of a run that
        // is still going costs money, not offering it costs a click.
        image.is_empty() || ours.is_none() || name(&image) == ours
    }
    #[cfg(target_os = "linux")]
    {
        if !process_alive(pid) {
            return false;
        }
        // Linux names the program of a process; elsewhere (and when it is not ours to
        // read) a live process counts as a copy, as on Windows.
        let name = |p: &std::path::Path| p.file_name().map(|n| n.to_os_string());
        match (
            std::fs::read_link(format!("/proc/{pid}/exe")),
            std::env::current_exe(),
        ) {
            (Ok(image), Ok(ours)) => name(&image) == name(&ours),
            _ => true,
        }
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        process_alive(pid)
    }
}

/// Brings the other copy's main window to the front. False when none was found.
#[cfg(windows)]
pub fn show_other_copy() -> bool {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SW_RESTORE, SetForegroundWindow, ShowWindow,
    };
    struct Found {
        me: u32,
        hwnd: HWND,
    }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
        // SAFETY: `data` is the `Found` passed to EnumWindows below, alive for the call.
        let found = unsafe { &mut *(data as *mut Found) };
        let mut buf = [0u16; 512];
        // SAFETY: the buffer and its length match.
        let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        let title = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
        // The title is the app's name, after the document's name when one is open.
        if !(title == "Symphony Canvas" || title.ends_with(" — Symphony Canvas")) {
            return TRUE;
        }
        let mut pid = 0u32;
        // SAFETY: plain query on a window handle from the enumeration.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        // SAFETY: as above.
        if pid == found.me || unsafe { IsWindowVisible(hwnd) } == 0 || !is_running_copy(pid) {
            return TRUE;
        }
        found.hwnd = hwnd;
        0
    }
    let mut found = Found {
        me: std::process::id(),
        hwnd: std::ptr::null_mut(),
    };
    // SAFETY: the callback only reads windows and writes into `found`, which outlives the
    // call.
    unsafe {
        EnumWindows(Some(visit), &mut found as *mut Found as LPARAM);
    }
    if found.hwnd.is_null() {
        return false;
    }
    // SAFETY: plain window calls on a handle from the enumeration; a window that closed
    // meanwhile only makes them fail.
    unsafe {
        if IsIconic(found.hwnd) != 0 {
            ShowWindow(found.hwnd, SW_RESTORE);
        }
        SetForegroundWindow(found.hwnd);
    }
    true
}

#[cfg(not(windows))]
pub fn show_other_copy() -> bool {
    false
}

/// Tells the person why nothing opened (the other copy's window was not found).
#[cfg(windows)]
pub fn say_already_running() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_OK, MessageBoxW};
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let text = wide(
        "Symphony Canvas가 이미 실행 중입니다. 작업 표시줄에서 그 창을 여세요.\n\
         Symphony Canvas is already running. Open its window from the taskbar.",
    );
    let title = wide("Symphony Canvas");
    // SAFETY: both strings are NUL-terminated and alive for the call; no owner window.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// A Mac or Linux app has no console either: the message goes in a window.
#[cfg(not(windows))]
pub fn say_already_running() {
    let text = "Symphony Canvas가 이미 실행 중입니다. Dock이나 작업 표시줄에서 그 창을 여세요.\n\
                Symphony Canvas is already running. Open its window from the Dock or the taskbar.";
    eprintln!("{text}");
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Info)
        .set_title("Symphony Canvas")
        .set_description(text)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The second take of one name finds the first, and the name is free again once the
    /// first lock is dropped.
    #[test]
    fn a_second_copy_finds_the_first() {
        let name = format!(
            "Local\\SymphonyCanvasTest-{}-{}",
            std::process::id(),
            crate::otel::random_hex(4)
        );
        let first = acquire(&name);
        assert!(matches!(first, Start::First(_)));
        assert!(matches!(acquire(&name), Start::AlreadyRunning));
        drop(first);
        assert!(matches!(acquire(&name), Start::First(_)), "not released");
    }

    /// F6: a copy in another session (its `Local\` mutex is its session's own) finds the
    /// first by the locked file next to the save file; it is free again once dropped.
    #[test]
    fn a_copy_in_another_session_finds_the_first_by_its_file() {
        let dir = crate::store::TestDir::new("pc_instance_file");
        let store = dir.path().join("save.json");
        let lock = store.with_extension("lock");
        // The first copy as another session sees it: its file lock only.
        let other = lock_file(&lock)
            .expect("setup: taken")
            .expect("setup: no lock");
        assert!(
            matches!(lock_file(&lock), Err(Taken)),
            "a second lock was had"
        );
        #[cfg(windows)]
        assert!(
            matches!(acquire_for(&store), Start::AlreadyRunning),
            "the copy in the other session was not found"
        );
        drop(other);
        let first = acquire_for(&store);
        assert!(matches!(first, Start::First(_)));
        assert!(matches!(acquire_for(&store), Start::AlreadyRunning));
        drop(first);
        assert!(
            matches!(acquire_for(&store), Start::First(_)),
            "not released"
        );
    }

    /// F6: a first copy run as administrator: its mutex is one this copy may not open, and
    /// that was taken for "no lock" (the second copy started).
    #[cfg(windows)]
    #[test]
    fn a_mutex_this_copy_may_not_open_is_a_running_copy() {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::Security::{
            ACL, ACL_REVISION, InitializeAcl, InitializeSecurityDescriptor, SECURITY_ATTRIBUTES,
            SECURITY_DESCRIPTOR, SetSecurityDescriptorDacl,
        };
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let name = format!(
            "Local\\SymphonyCanvasTest-{}-{}",
            std::process::id(),
            crate::otel::random_hex(4)
        );
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // An empty access list: nobody may open it, as a copy run as administrator's
        // mutex is to one that is not.
        let mut acl = [0u64; 8];
        let mut sd = SECURITY_DESCRIPTOR::default();
        // SAFETY: the list, the descriptor and the name outlive the calls; the handle is
        // closed below.
        let handle = unsafe {
            let acl = acl.as_mut_ptr().cast::<ACL>();
            assert_ne!(InitializeAcl(acl, 64, ACL_REVISION), 0);
            let sd = (&mut sd as *mut SECURITY_DESCRIPTOR).cast();
            // 1: SECURITY_DESCRIPTOR_REVISION.
            assert_ne!(InitializeSecurityDescriptor(sd, 1), 0);
            assert_ne!(SetSecurityDescriptorDacl(sd, 1, acl, 0), 0);
            let sa = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: 0,
            };
            CreateMutexW(&sa, 0, wide.as_ptr())
        };
        assert!(!handle.is_null(), "setup: no mutex");
        let second = acquire(&name);
        // SAFETY: the handle from CreateMutexW above, closed once.
        unsafe { CloseHandle(handle) };
        assert!(matches!(second, Start::AlreadyRunning), "{second:?}");
    }

    #[test]
    fn this_process_is_alive_and_not_another_copy() {
        assert!(process_alive(std::process::id()));
        assert!(!is_running_copy(std::process::id()));
        assert!(!process_alive(0));
        // A lock name is the same for the same save file, whatever the case of its path.
        let a = lock_name(std::path::Path::new("C:/Users/A/x.json"));
        assert_eq!(a, lock_name(std::path::Path::new("c:/users/a/X.json")));
        assert_ne!(a, lock_name(std::path::Path::new("C:/Users/B/x.json")));
    }
}

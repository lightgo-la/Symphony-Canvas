//! Ties a child process and everything it starts to one handle.
//!
//! Killing a child only ends that process: `npx` (cmd.exe → node) or a Python script that starts
//! its own workers leave those running after a disconnect or cancel. On Windows the child goes
//! into a Job Object with kill-on-close, so dropping the handle ends the whole tree
//! (also when the app itself exits, since the OS closes the handle then).
//!
//! Elsewhere the child leads a process group of its own, and dropping the handle kills the
//! group. Nothing does that when the app itself is killed.

use std::process::{Child, Command};

/// No console window for the child (the release build has none of its own).
#[cfg(windows)]
pub(crate) const NO_WINDOW: u32 = 0x0800_0000;

/// Starts `cmd` (with `flags`) already inside its job: started first and assigned after, a
/// child could start a grandchild (cmd.exe → node, a script's worker) in between, and that
/// one stayed out of the job and outlived a cancel or disconnect. It starts suspended, goes
/// into the job, then runs.
#[cfg(windows)]
pub(crate) fn spawn_in_tree(
    cmd: &mut Command,
    flags: u32,
) -> std::io::Result<(Child, Option<ProcessTree>)> {
    spawn_in_tree_limited(cmd, flags, None)
}

/// `spawn_in_tree`, each process of the tree held to `memory` bytes (committed memory):
/// one that asks for more is refused it, and fails instead of taking the PC's memory.
#[cfg(windows)]
pub(crate) fn spawn_in_tree_limited(
    cmd: &mut Command,
    flags: u32,
    memory: Option<usize>,
) -> std::io::Result<(Child, Option<ProcessTree>)> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_SUSPENDED: u32 = 0x0000_0004;
    cmd.creation_flags(flags | CREATE_SUSPENDED);
    let mut child = cmd.spawn()?;
    let tree = ProcessTree::attach_limited(&child, memory);
    // A child that must be held to a limit does not run without one.
    if memory.is_some() && tree.is_none() {
        let _ = child.kill();
        let _ = child.wait();
        return Err(std::io::Error::other("could not limit the process"));
    }
    if !resume(child.id()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(std::io::Error::other("could not start the process"));
    }
    Ok((child, tree))
}

#[cfg(not(windows))]
pub(crate) fn spawn_in_tree(
    cmd: &mut Command,
    _flags: u32,
) -> std::io::Result<(Child, Option<ProcessTree>)> {
    use std::os::unix::process::CommandExt as _;
    // 0: a new group, led by the child.
    cmd.process_group(0);
    let child = cmd.spawn()?;
    let tree = ProcessTree::attach(&child);
    Ok((child, tree))
}

/// On Linux the child's heap and private mappings are held to `memory` (RLIMIT_DATA): an
/// allocation past it fails, as under the Windows job limit. macOS does not hold mappings
/// to that limit, so there a child's bounds are its caller's (input size, time).
#[cfg(not(windows))]
pub(crate) fn spawn_in_tree_limited(
    cmd: &mut Command,
    flags: u32,
    memory: Option<usize>,
) -> std::io::Result<(Child, Option<ProcessTree>)> {
    #[cfg(target_os = "linux")]
    if let Some(bytes) = memory {
        use std::os::unix::process::CommandExt as _;
        let bytes = bytes as libc::rlim_t;
        let limit = libc::rlimit {
            rlim_cur: bytes,
            rlim_max: bytes,
        };
        // SAFETY: runs in the child between fork and exec, and only calls setrlimit, which is
        // async-signal-safe, on a value copied in.
        unsafe {
            cmd.pre_exec(move || {
                if libc::setrlimit(libc::RLIMIT_DATA, &limit) == 0 {
                    Ok(())
                } else {
                    Err(std::io::Error::last_os_error())
                }
            });
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = memory;
    spawn_in_tree(cmd, flags)
}

/// Resumes every thread of process `pid` (a suspended start has one). False when none was.
#[cfg(windows)]
fn resume(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};
    // SAFETY: a snapshot handle and thread handles opened here, each closed once; the entry
    // struct is sized as the API asks.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut entry = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..std::mem::zeroed()
        };
        let mut resumed = false;
        let mut more = Thread32First(snap, &mut entry) != 0;
        while more {
            if entry.th32OwnerProcessID == pid {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                if !thread.is_null() {
                    resumed |= ResumeThread(thread) != u32::MAX;
                    CloseHandle(thread);
                }
            }
            more = Thread32Next(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
        resumed
    }
}

/// Owns the job a child was put in. Dropping it terminates every process still in the job.
pub(crate) struct ProcessTree {
    #[cfg(windows)]
    job: windows_sys::Win32::Foundation::HANDLE,
    #[cfg(not(windows))]
    group: libc::pid_t,
}

// The job handle is a kernel handle, usable from any thread.
#[cfg(windows)]
unsafe impl Send for ProcessTree {}
#[cfg(windows)]
unsafe impl Sync for ProcessTree {}

impl ProcessTree {
    /// Puts `child` in a new kill-on-close job. None when the OS refused; the caller then
    /// still kills the child itself.
    #[cfg(windows)]
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn attach(child: &Child) -> Option<Self> {
        Self::attach_limited(child, None)
    }

    /// `attach`, with each process of the job held to `memory` bytes when given.
    #[cfg(windows)]
    pub(crate) fn attach_limited(child: &Child, memory: Option<usize>) -> Option<Self> {
        use std::os::windows::io::AsRawHandle as _;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        // SAFETY: plain Win32 calls on a handle created here and the child's own process handle;
        // the job handle is closed on every failure path and otherwise owned by the result.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if let Some(bytes) = memory {
                info.BasicLimitInformation.LimitFlags |= JOB_OBJECT_LIMIT_PROCESS_MEMORY;
                info.ProcessMemoryLimit = bytes;
            }
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const core::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if set == 0 || AssignProcessToJobObject(job, child.as_raw_handle() as _) == 0 {
                CloseHandle(job);
                return None;
            }
            Some(Self { job })
        }
    }

    /// The group `child` leads. None when it leads none: its group would be the app's own.
    #[cfg(not(windows))]
    fn attach(child: &Child) -> Option<Self> {
        let pid = libc::pid_t::try_from(child.id()).ok().filter(|p| *p > 1)?;
        // SAFETY: a plain query about a process id. The child is not waited for yet, so the
        // id is still its own.
        let leads = unsafe { libc::getpgid(pid) } == pid;
        leads.then_some(Self { group: pid })
    }
}

#[cfg(windows)]
impl Drop for ProcessTree {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateJobObjectW and is closed exactly once, here.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.job);
        }
    }
}

#[cfg(not(windows))]
impl Drop for ProcessTree {
    fn drop(&mut self) {
        // SAFETY: signals the group made for this child (an id over 1, never the app's own
        // group). With nobody left in it this does nothing.
        unsafe {
            libc::kill(-self.group, libc::SIGKILL);
        }
    }
}

#[cfg(all(test, not(windows)))]
mod unix_tests {
    use super::*;
    use std::io::Read as _;
    use std::process::Stdio;
    use std::time::Duration;

    /// The shell starts sleep as a grandchild that shares the stdout pipe. Killing the shell
    /// alone leaves the pipe open for a minute; dropping the tree must end it at once.
    #[test]
    fn dropping_the_tree_ends_grandchildren() {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", "sleep 60 & echo ready; wait"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let (mut child, tree) = spawn_in_tree(&mut cmd, 0).unwrap();
        assert!(tree.is_some(), "in a group of its own");
        let mut out = child.stdout.take().unwrap();
        let mut first = [0u8; 6];
        out.read_exact(&mut first).unwrap();
        assert_eq!(&first, b"ready\n");
        let _ = child.kill();
        let _ = child.wait();
        drop(tree);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut rest = Vec::new();
            let _ = out.read_to_end(&mut rest);
            let _ = tx.send(());
        });
        assert!(
            rx.recv_timeout(Duration::from_secs(10)).is_ok(),
            "grandchild still alive"
        );
    }

    /// A child in the app's own group is never taken for a tree: dropping that would kill
    /// the app.
    #[test]
    fn a_child_in_our_own_group_is_no_tree() {
        let mut child = Command::new("/bin/sleep").arg("5").spawn().unwrap();
        assert!(ProcessTree::attach(&child).is_none());
        let _ = child.kill();
        let _ = child.wait();
    }

    /// On Linux a limited child has its data limit (the PDF reader's child is held to one);
    /// one started without keeps the app's.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_limited_child_has_the_data_limit() {
        let limit_kb = |memory: Option<usize>| {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", "ulimit -d"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            let (mut child, _tree) = spawn_in_tree_limited(&mut cmd, 0, memory).unwrap();
            let mut out = String::new();
            child
                .stdout
                .take()
                .unwrap()
                .read_to_string(&mut out)
                .unwrap();
            assert!(child.wait().unwrap().success(), "it still runs");
            out.trim().to_string()
        };
        assert_eq!(limit_kb(Some(256 * 1024 * 1024)), "262144");
        assert_ne!(limit_kb(None), "262144");
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::io::Read as _;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// Started inside its job: the child runs (it was started suspended) and its output
    /// comes through.
    #[test]
    fn a_child_started_in_its_tree_runs() {
        let mut cmd = Command::new("cmd");
        cmd.args(["/c", "echo ready"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let (mut child, tree) = spawn_in_tree(&mut cmd, NO_WINDOW).unwrap();
        assert!(tree.is_some(), "in a job");
        let mut out = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        assert!(child.wait().unwrap().success());
        assert!(out.contains("ready"), "{out}");
    }

    /// A tree started with a memory limit has it on its job (the PDF reader's child is
    /// held to one); one started without has none.
    #[test]
    fn a_limited_tree_holds_its_processes_to_the_memory_limit() {
        use windows_sys::Win32::System::JobObjects::{
            JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JobObjectExtendedLimitInformation, QueryInformationJobObject,
        };
        let limit = |tree: &ProcessTree| {
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            // SAFETY: the job handle is open while `tree` lives; the struct is sized as asked.
            let ok = unsafe {
                QueryInformationJobObject(
                    tree.job,
                    JobObjectExtendedLimitInformation,
                    &mut info as *mut _ as *mut core::ffi::c_void,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                    std::ptr::null_mut(),
                )
            };
            assert_ne!(ok, 0);
            (info.BasicLimitInformation.LimitFlags & JOB_OBJECT_LIMIT_PROCESS_MEMORY != 0)
                .then_some(info.ProcessMemoryLimit)
        };
        for memory in [Some(256 * 1024 * 1024), None] {
            let mut cmd = Command::new("cmd");
            cmd.args(["/c", "echo ready"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let (mut child, tree) = spawn_in_tree_limited(&mut cmd, NO_WINDOW, memory).unwrap();
            assert_eq!(limit(tree.as_ref().expect("in a job")), memory);
            assert!(child.wait().unwrap().success(), "it still runs");
        }
    }

    /// cmd.exe starts ping as a grandchild that shares the stdout pipe. Killing cmd alone leaves
    /// ping holding the pipe open for a minute; dropping the tree must end it at once.
    #[test]
    fn dropping_the_tree_ends_grandchildren() {
        let mut child = Command::new("cmd")
            .args(["/c", "ping -n 60 127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let tree = ProcessTree::attach(&child).expect("job object");
        let mut out = child.stdout.take().unwrap();
        // Wait until ping is running (its first line came through the shared pipe).
        let mut first = [0u8; 16];
        let _ = out.read(&mut first).unwrap();
        let _ = child.kill();
        let _ = child.wait();
        drop(tree);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut rest = Vec::new();
            let _ = out.read_to_end(&mut rest);
            let _ = tx.send(());
        });
        let started = Instant::now();
        assert!(
            rx.recv_timeout(Duration::from_secs(10)).is_ok(),
            "grandchild still alive after {:?}",
            started.elapsed()
        );
    }
}

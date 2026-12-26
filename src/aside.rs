//! Threads for work beside the window.

/// Runs `work` on a thread of its own. False when the PC has no room for one more:
/// `std::thread::spawn` panics then. The work is dropped, and the sender it holds with it, so
/// who waits for its answer hears that none will come.
pub(crate) fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> bool {
    match std::thread::Builder::new()
        .name(name.to_string())
        .spawn(work)
    {
        Ok(_) => true,
        Err(e) => {
            eprintln!("thread '{name}' did not start: {e}");
            false
        }
    }
}

/// `spawn` for work that ends before `s` does.
pub(crate) fn spawn_in<'s, 'e, T: Send + 's>(
    s: &'s std::thread::Scope<'s, 'e>,
    work: impl FnOnce() -> T + Send + 's,
) -> Option<std::thread::ScopedJoinHandle<'s, T>> {
    std::thread::Builder::new().spawn_scoped(s, work).ok()
}

/// The first `most` bytes `from` gives, read to its end: a program with more to say is never
/// stuck on a full pipe, and what is past the cut is not kept (300 MB of output were 800 MB
/// of memory, for the 50,000 characters shown of it).
pub(crate) fn read_first(mut from: impl std::io::Read, most: usize) -> Vec<u8> {
    use std::io::Read as _;
    let mut kept = Vec::new();
    let _ = (&mut from).take(most as u64).read_to_end(&mut kept);
    let _ = std::io::copy(&mut from, &mut std::io::sink());
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_of_a_long_output_is_kept() {
        struct Long(usize);
        impl std::io::Read for Long {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = buf.len().min(self.0);
                buf[..n].fill(b'x');
                self.0 -= n;
                Ok(n)
            }
        }
        let mut long = Long(5_000_000);
        assert_eq!(read_first(&mut long, 1000), vec![b'x'; 1000]);
        assert_eq!(long.0, 0, "read to its end");
        assert_eq!(read_first(&b"short"[..], 1000), b"short");
    }

    #[test]
    fn work_that_never_ran_is_heard_of() {
        let (tx, rx) = std::sync::mpsc::channel::<u8>();
        assert!(spawn("t", move || drop(tx)));
        assert!(rx.recv().is_err());
    }
}

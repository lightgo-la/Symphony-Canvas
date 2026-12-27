//! The window's size and place from one start to the next. eframe writes them down, and of a
//! window that is closed while minimized Windows tells 0 × 0 at −32,000: the next one opened
//! at 80 × 103 (12-27, A1).

/// What eframe keeps them under.
const KEY: &str = "window";

/// The size in `kept` is one a window of this app can have. Written in another way (a later
/// eframe), it is not judged here.
fn is_real(kept: &str) -> bool {
    let size = kept.split_once("inner_size_points:(x:").map(|(_, s)| s);
    let Some((x, rest)) = size.and_then(|s| s.split_once(",y:")) else {
        return true;
    };
    let y = rest.split(')').next().unwrap_or_default();
    let at_least = |n: &str, least: f32| n.trim().parse::<f32>().is_ok_and(|n| n >= least);
    at_least(x, 200.0) && at_least(y, 150.0)
}

/// What is kept of `now`, when `good` is the last that was real. None: there is none, and the
/// next start opens as the first did.
fn to_keep(now: &str, good: Option<&str>) -> Option<String> {
    if is_real(now) {
        return Some(now.to_string());
    }
    let good = good?;
    // Filling the screen again, its size from before is still the one of a minimized window.
    let flags = |s: &str| s.find(",fullscreen:");
    match (flags(now), flags(good)) {
        (Some(a), Some(b)) if now[a..].contains(":true") => {
            Some(format!("{}{}", &good[..b], &now[a..]))
        }
        _ => Some(good.to_string()),
    }
}

/// Puts right what eframe has just written, before it goes to the disk.
pub(crate) fn mend(storage: &mut dyn eframe::Storage, good: &mut Option<String>) {
    let Some(now) = storage.get_string(KEY) else {
        return;
    };
    match to_keep(&now, good.as_deref()) {
        Some(keep) => {
            if keep != now {
                storage.set_string(KEY, keep.clone());
            }
            *good = Some(keep);
        }
        None => storage.remove_string(KEY),
    }
}

/// What the last start left, when it is a real window's.
pub(crate) fn last(storage: Option<&dyn eframe::Storage>) -> Option<String> {
    storage?.get_string(KEY).filter(|kept| is_real(kept))
}

/// The window opened at the size an earlier version wrote down of a minimized one.
pub(crate) fn opened_too_small(storage: Option<&dyn eframe::Storage>) -> bool {
    storage
        .and_then(|s| s.get_string(KEY))
        .is_some_and(|kept| !is_real(&kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Kept(std::collections::HashMap<String, String>);
    impl eframe::Storage for Kept {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_string(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }

    fn window(at: f32, size: (f32, f32), full: bool) -> String {
        format!(
            "(normal_geometry:(outer_position_pixels:Some((x:{at:?},y:{at:?})),scale_factor:1.0,\
             inner_size_points:(x:{:?},y:{:?})),fullscreen:false,maximized:{full})",
            size.0, size.1
        )
    }

    /// 12-27, A1: a window closed while minimized comes back as it was before.
    #[test]
    fn a_minimized_window_is_not_kept_as_tiny() {
        let mut kept = Kept::default();
        let mut good = None;
        let mut write = |now: &str| {
            eframe::Storage::set_string(&mut kept, KEY, now.to_string());
            mend(&mut kept, &mut good);
            eframe::Storage::get_string(&kept, KEY)
        };
        let gone = window(-32000.0, (0.0, 0.0), false);
        assert_eq!(
            write(&gone),
            None,
            "nothing to go back to: as the first start"
        );
        let normal = window(242.0, (1936.0, 1037.0), false);
        assert_eq!(write(&normal), Some(normal.clone()));
        assert_eq!(write(&gone), Some(normal.clone()));
        assert_eq!(write(&gone), Some(normal.clone()), "closed later");
        // Filling the screen after that: its size from before is not the tiny one.
        let full = window(-32000.0, (0.0, 0.0), true);
        let back = window(242.0, (1936.0, 1037.0), true);
        assert_eq!(write(&full), Some(back));
        // Written in another way: left as it is.
        assert_eq!(write("(size:(1,2))"), Some("(size:(1,2))".to_string()));
    }

    #[test]
    fn a_tiny_window_of_an_earlier_version_is_seen() {
        let mut kept = Kept::default();
        assert!(!opened_too_small(Some(&kept)) && !opened_too_small(None));
        kept.0.insert(KEY.into(), window(0.0, (80.0, 103.0), false));
        assert!(opened_too_small(Some(&kept)));
        kept.0
            .insert(KEY.into(), window(0.0, (800.0, 500.0), false));
        assert!(!opened_too_small(Some(&kept)));
    }
}

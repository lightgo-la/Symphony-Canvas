//! Start scheduling: schedule a batch run at a date/time, repeating once, daily, or on an interval.

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Timelike};

/// Repeat mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SchedRepeat {
    /// Run once at the scheduled time.
    #[default]
    Once,
    /// Run every day at the same time, on the weekdays that are switched on.
    Daily,
    /// Run every N days at the same time, counted from the start date.
    EveryDays,
    /// Run every N hours/minutes, on the weekdays that are switched on.
    Interval,
}

impl SchedRepeat {
    pub const ALL: [SchedRepeat; 4] = [
        SchedRepeat::Once,
        SchedRepeat::Daily,
        SchedRepeat::EveryDays,
        SchedRepeat::Interval,
    ];

    /// Korean source label. Wrapped with t() on screen.
    pub fn label(&self) -> &'static str {
        match self {
            SchedRepeat::Once => "한 번만",
            SchedRepeat::Daily => "매일 (요일 선택)",
            SchedRepeat::EveryDays => "며칠마다",
            SchedRepeat::Interval => "간격 반복",
        }
    }

    /// Whether the weekday switches apply to this mode.
    pub fn uses_weekdays(&self) -> bool {
        matches!(self, SchedRepeat::Daily | SchedRepeat::Interval)
    }
}

/// Korean source labels for Monday..Sunday. Wrapped with t() on screen.
pub const WEEKDAY_LABELS: [&str; 7] = ["월", "화", "수", "목", "금", "토", "일"];

/// Schedule settings. Saved to the config file as a whole (except `last_run`).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Schedule {
    #[serde(default)]
    pub enabled: bool,
    /// "YYYY-MM-DD". Treated as today when empty.
    #[serde(default)]
    pub date: String,
    /// "HH:MM" (24-hour).
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub repeat: SchedRepeat,
    /// Minute part of the interval repeat (1 or more).
    #[serde(default = "default_interval_mins")]
    pub interval_mins: u32,
    /// Hour part of the interval repeat. Combined with minutes.
    #[serde(default)]
    pub interval_hours: u32,
    /// Days switched OFF, bit 0 = Monday .. bit 6 = Sunday. Stored as "off" so that 0
    /// (older files, new configs) means every day.
    #[serde(default)]
    pub skip_days: u8,
    /// "Every N days" step (1 or more).
    #[serde(default)]
    pub every_days: u32,
    /// Stop after this many runs. 0 = no limit.
    #[serde(default)]
    pub max_runs: u32,
    /// Runs fired since the schedule was (re)armed. Saved, so a limit survives restarts.
    #[serde(default)]
    pub runs_done: u32,
    /// Last day to run on, "YYYY-MM-DD". Empty = no end.
    #[serde(default)]
    pub end_date: String,
    /// Moves each run out of DeepSeek's weekday peak hours, to when its prices are halved.
    #[serde(default)]
    pub offpeak_only: bool,
    /// The day a schedule with no start date was switched on ("YYYY-MM-DD"), saved: its
    /// "every N days" counts from it. Memory-only, a restart counted from the launch day
    /// and ran again the next morning. Cleared by `reset` (an edit starts a new cycle).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub anchor_day: String,
    /// Last fired time. Memory-only; not persisted.
    #[serde(skip)]
    pub last_run: Option<DateTime<Local>>,
    /// When this session started watching the schedule (first tick after launch or after
    /// it was switched on). Repeating slots before it are treated as missed, not run on
    /// startup. Memory-only.
    #[serde(skip)]
    pub armed_at: Option<DateTime<Local>>,
}

fn default_interval_mins() -> u32 {
    60
}

/// Why a switched-on schedule has no next run (for the UI).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedIdle {
    /// Date or time doesn't parse.
    BadTime,
    /// Every weekday is switched off.
    NoDays,
    /// The run limit was reached.
    LimitReached,
    /// The end date has passed.
    Ended,
    /// A one-shot time that was already past when armed.
    Missed,
}

/// What of a schedule went by while the app was closed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Missed {
    pub(crate) count: usize,
    /// The last of them.
    pub(crate) last: DateTime<Local>,
}

impl Missed {
    pub(crate) fn words(&self, lang: crate::i18n::Lang) -> String {
        let words = if self.count == 1 {
            "앱이 꺼져 있어 예약을 놓쳤습니다: {at}"
        } else {
            "앱이 꺼져 있어 예약 {n}번을 놓쳤습니다 (마지막 {at})"
        };
        crate::i18n::t(lang, words)
            .replace("{n}", &self.count.to_string())
            .replace("{at}", &self.last.format("%m-%d %H:%M").to_string())
    }
}

impl Schedule {
    fn day_on(&self, d: NaiveDate) -> bool {
        !self.repeat.uses_weekdays()
            || self.skip_days & (1 << d.weekday().num_days_from_monday()) == 0
    }

    pub fn weekday_on(&self, i: usize) -> bool {
        self.skip_days & (1 << i) == 0
    }

    pub fn set_weekday(&mut self, i: usize, on: bool) {
        if on {
            self.skip_days &= !(1 << i);
        } else {
            self.skip_days |= 1 << i;
        }
    }

    fn limit_reached(&self) -> bool {
        self.max_runs > 0 && self.runs_done >= self.max_runs
    }

    fn end_day(&self) -> Option<NaiveDate> {
        let e = self.end_date.trim();
        if e.is_empty() {
            None
        } else {
            NaiveDate::parse_from_str(e, "%Y-%m-%d").ok()
        }
    }

    /// Something is typed in the end-date box that is not a date.
    pub fn end_date_invalid(&self) -> bool {
        !self.end_date.trim().is_empty() && self.end_day().is_none()
    }

    fn step(&self) -> TimeDelta {
        TimeDelta::minutes((self.interval_hours as i64 * 60 + self.interval_mins as i64).max(1))
    }

    /// Next run time. None when disabled, finished or malformed.
    /// A time at or before `now` means "due now" (`tick` fires it).
    pub fn next_due(&self, now: DateTime<Local>) -> Option<DateTime<Local>> {
        if !self.enabled || self.limit_reached() {
            return None;
        }
        if self.repeat.uses_weekdays() && self.skip_days & 0x7F == 0x7F {
            return None;
        }
        // An unreadable end date is not "no end": that would repeat forever.
        if self.end_date_invalid() {
            return None;
        }
        // Shown as 0h 0m. Rounding it up to a minute would run a paid model every minute.
        if matches!(self.repeat, SchedRepeat::Interval)
            && self.interval_hours == 0
            && self.interval_mins == 0
        {
            return None;
        }
        // No date is "the day it was switched on", not "today" asked again at every check:
        // every 3 days ran daily, and a once already missed ran the next day.
        let anchored = (self.date.trim().is_empty() && !self.anchor_day.is_empty())
            .then(|| parse_target(&self.anchor_day, &self.time, now))
            .flatten();
        let day_of = if self.date.trim().is_empty() {
            self.armed_at.unwrap_or(now)
        } else {
            now
        };
        let base = match anchored {
            Some(base) => base,
            None => parse_target(&self.date, &self.time, day_of)?,
        };
        // Slots at or before this moment were already run, or predate this session.
        let floor = self.last_run.or(self.armed_at).unwrap_or(now);
        let slot = match self.repeat {
            SchedRepeat::Once => {
                // A time already past when the schedule was armed (or last edited) is missed,
                // like a daily slot: typing "10:30" passes through "10:3" = 10:03.
                if self.last_run.is_some() || base < floor {
                    None
                } else {
                    Some(base)
                }
            }
            SchedRepeat::Daily => {
                // The first slot (from the start date on, on a day switched on) after `floor`.
                // It can be <= now, which is exactly when it should fire.
                let mut day = base.date_naive().max(floor.date_naive());
                let mut found = None;
                // A DST gap day has no such local time: skip it like an off day.
                for _ in 0..400 {
                    if self.day_on(day)
                        && let Some(slot) = local_at(day, base.time())
                        && slot > floor
                    {
                        found = Some(slot);
                        break;
                    }
                    day = day.succ_opt()?;
                }
                found
            }
            SchedRepeat::EveryDays => {
                let n = self.every_days.max(1) as i64;
                let start = base.date_naive();
                let behind = (floor.date_naive() - start).num_days().max(0);
                let mut found = None;
                for k in (behind / n..).take(400) {
                    let day = start.checked_add_signed(TimeDelta::days(k * n))?;
                    if let Some(slot) = local_at(day, base.time())
                        && slot > floor
                    {
                        found = Some(slot);
                        break;
                    }
                }
                found
            }
            SchedRepeat::Interval => {
                let step = self.step();
                let anchor = self.last_run.unwrap_or(base);
                let first = match self.last_run {
                    Some(last) => last.checked_add_signed(step),
                    // First slot on the start + k*interval grid that is not before `floor`,
                    // so an old start time doesn't fire again on every launch.
                    None if base >= floor => Some(base),
                    None => grid_at_or_after(base, step, floor),
                }?;
                // Off days: jump to the first grid slot of the next day that is on.
                let mut slot = first;
                for _ in 0..16 {
                    if self.day_on(slot.date_naive()) {
                        break;
                    }
                    let mut day = slot.date_naive().succ_opt()?;
                    for _ in 0..7 {
                        if self.day_on(day) {
                            break;
                        }
                        day = day.succ_opt()?;
                    }
                    let day_start = day_start(day)?;
                    slot = grid_at_or_after(anchor, step, day_start)?;
                }
                self.day_on(slot.date_naive()).then_some(slot)
            }
        }?;
        let slot = if self.offpeak_only {
            deepseek_offpeak_from(slot)
        } else {
            slot
        };
        if self.end_day().is_some_and(|end| slot.date_naive() > end) {
            return None;
        }
        Some(slot)
    }

    /// Why there is no next run while switched on (None when one is scheduled or it's off).
    pub fn idle_reason(&self, now: DateTime<Local>) -> Option<SchedIdle> {
        if !self.enabled || self.next_due(now).is_some() {
            return None;
        }
        Some(if self.limit_reached() {
            SchedIdle::LimitReached
        } else if parse_target(&self.date, &self.time, now).is_none() {
            SchedIdle::BadTime
        } else if self.repeat.uses_weekdays() && self.skip_days & 0x7F == 0x7F {
            SchedIdle::NoDays
        } else if self.repeat == SchedRepeat::Once {
            SchedIdle::Missed
        } else {
            SchedIdle::Ended
        })
    }

    /// The next `n` run times, as the schedule would fire them from `now`.
    pub fn upcoming(&self, now: DateTime<Local>, n: usize) -> Vec<DateTime<Local>> {
        let mut sim = self.clone();
        if sim.armed_at.is_none() {
            sim.armed_at = Some(now);
        }
        let mut out = Vec::new();
        while out.len() < n {
            let Some(due) = sim.next_due(now) else { break };
            out.push(due);
            if sim.repeat == SchedRepeat::Once {
                break;
            }
            sim.last_run = Some(due.max(now));
            sim.runs_done = sim.runs_done.saturating_add(1);
        }
        out
    }

    /// The slots between `seen` and `now` that nobody was there to run: the app was closed.
    pub(crate) fn missed(&self, seen: DateTime<Local>, now: DateTime<Local>) -> Option<Missed> {
        /// Counted no further: a slot a minute over a long holiday.
        const MOST: usize = 1_000;
        let mut sim = self.clone();
        (sim.armed_at, sim.last_run) = (Some(seen), None);
        let mut missed: Option<Missed> = None;
        while let Some(at) = sim.next_due(now).filter(|at| *at <= now) {
            let count = missed.map_or(1, |m| m.count + 1);
            missed = Some(Missed { count, last: at });
            if sim.repeat == SchedRepeat::Once || count >= MOST {
                break;
            }
            sim.last_run = Some(at);
            sim.runs_done = sim.runs_done.saturating_add(1);
        }
        missed
    }

    /// Forgets run history after the settings changed (re-arms from the next tick).
    pub fn reset(&mut self) {
        self.last_run = None;
        self.armed_at = None;
        self.anchor_day.clear();
        self.runs_done = 0;
    }

    /// Checks whether it is due now. Stamps last_run and returns true when due.
    pub fn tick(&mut self, now: DateTime<Local>) -> bool {
        if !self.enabled {
            self.armed_at = None;
            self.anchor_day.clear();
            return false;
        }
        if self.armed_at.is_none() {
            self.armed_at = Some(now);
        }
        // The day it was switched on is kept with the settings (they are saved when it
        // fires), so the cycle goes on over a restart.
        if self.date.trim().is_empty() && self.anchor_day.is_empty() {
            let day = self.armed_at.unwrap_or(now).date_naive();
            self.anchor_day = day.format("%Y-%m-%d").to_string();
        }
        let Some(due) = self.next_due(now) else {
            return false;
        };
        if due <= now {
            self.last_run = Some(now);
            self.runs_done = self.runs_done.saturating_add(1);
            if self.repeat == SchedRepeat::Once || self.limit_reached() {
                self.enabled = false;
            }
            true
        } else {
            false
        }
    }
}

/// First `anchor + k*step` (k >= 0) at or after `at`.
fn grid_at_or_after(
    anchor: DateTime<Local>,
    step: TimeDelta,
    at: DateTime<Local>,
) -> Option<DateTime<Local>> {
    if anchor >= at {
        return Some(anchor);
    }
    let behind = (at - anchor).num_seconds();
    let step_secs = step.num_seconds().max(1);
    let k = (behind + step_secs - 1) / step_secs;
    anchor.checked_add_signed(TimeDelta::seconds(k.checked_mul(step_secs)?))
}

/// Per-node schedule: runs only this node after N minutes/hours.
/// Can combine a loop count with stop conditions (output text, success).
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NodeSched {
    #[serde(default)]
    pub enabled: bool,
    /// Minute part of the first-run/loop interval.
    #[serde(default)]
    pub wait_mins: u32,
    /// Hour part of the first-run/loop interval. Combined with minutes.
    #[serde(default)]
    pub wait_hours: u32,
    /// Total run count. 1 means run once then turn off.
    #[serde(default = "default_loop_count")]
    pub loop_count: u32,
    /// Stops the loop when the output contains this text. Unused when empty.
    #[serde(default)]
    pub stop_when_contains: String,
    /// Stops when a non-error output appears.
    #[serde(default)]
    pub stop_on_success: bool,
    /// Each run also runs the nodes after this one, in link order.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub with_downstream: bool,
    /// Next run time. Memory-only; not persisted.
    #[serde(skip)]
    pub next_due: Option<DateTime<Local>>,
    /// Runs done by this schedule. Saved, so "run 3 times" closed after 2 runs once more
    /// after a restart, and the stop conditions still apply to its first run then.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub runs_done: u32,
    /// How many answers the node had (`run_count`) when this last ran it: as many the next
    /// time, and that run gave none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<u32>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn default_loop_count() -> u32 {
    1
}

impl NodeSched {
    /// Wait duration. Raised to 1 minute when 0 to avoid runaway.
    pub fn wait(&self) -> TimeDelta {
        let mins = self.wait_hours as i64 * 60 + self.wait_mins as i64;
        TimeDelta::minutes(mins.max(1))
    }

    /// Arms the wait from now when enabled but no time is set.
    pub fn arm(&mut self, now: DateTime<Local>) {
        if self.enabled && self.next_due.is_none() {
            self.next_due = now.checked_add_signed(self.wait());
        }
    }

    /// Checks whether it is due now (without firing).
    pub fn due(&self, now: DateTime<Local>) -> bool {
        self.enabled && self.next_due.is_some_and(|d| d <= now)
    }

    /// When due, evaluates stop conditions and returns whether to run.
    /// Conditions are judged from the previous run's output (empty: it gave none), so the
    /// first run always fires.
    /// After firing or hitting a condition, schedules the next time or turns off.
    pub fn fire(&mut self, now: DateTime<Local>, latest_output: &str) -> bool {
        if !self.due(now) {
            return false;
        }
        if self.runs_done > 0 {
            if !self.stop_when_contains.is_empty()
                && latest_output.contains(&self.stop_when_contains)
            {
                self.enabled = false;
                self.next_due = None;
                return false;
            }
            if self.stop_on_success && is_ok_output(latest_output) {
                self.enabled = false;
                self.next_due = None;
                return false;
            }
        }
        self.runs_done = self.runs_done.saturating_add(1);
        if self.runs_done >= self.loop_count.max(1) {
            self.enabled = false;
            self.next_due = None;
        } else {
            self.next_due = now.checked_add_signed(self.wait());
        }
        true
    }
}

/// Treats non-empty, non-error-shaped output as success.
fn is_ok_output(s: &str) -> bool {
    !s.trim().is_empty() && !crate::node::is_error_output(s)
}

/// Converts "YYYY-MM-DD"+"HH:MM" to local time.
/// Empty date means today; past times are returned as-is (due immediately).
/// The first moment at or after `t` outside DeepSeek's peak hours: weekdays 01:00-04:00
/// and 06:00-10:00 UTC (10:00-13:00 and 15:00-19:00 KST); the rest of the time is the
/// half-price discount. Chinese public holidays are not modelled.
pub fn deepseek_offpeak_from(t: DateTime<Local>) -> DateTime<Local> {
    use chrono::{Timelike, Utc};
    let u = t.with_timezone(&Utc);
    if u.weekday().num_days_from_monday() >= 5 {
        return t;
    }
    let end_hour = match u.hour() {
        1..=3 => 4,
        6..=9 => 10,
        _ => return t,
    };
    let end = u
        .date_naive()
        .and_hms_opt(end_hour, 0, 0)
        .map(|n| n.and_utc().with_timezone(&Local));
    end.unwrap_or(t)
}

/// Whether DeepSeek charges its discount price at `t`.
#[cfg(test)]
pub fn deepseek_offpeak(t: DateTime<Local>) -> bool {
    deepseek_offpeak_from(t) == t
}

pub fn parse_target(date: &str, time: &str, now: DateTime<Local>) -> Option<DateTime<Local>> {
    // Two-digit minutes only: chrono reads "10:3" as 10:03, a half-typed "10:30".
    let time = time.trim();
    if time.split(':').nth(1).is_none_or(|m| m.len() != 2) {
        return None;
    }
    let t = NaiveTime::parse_from_str(time, "%H:%M").ok()?;
    let d = if date.trim().is_empty() {
        now.date_naive()
    } else {
        NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok()?
    };
    local_at(d, t)
}

/// Local time for a date+time. In a DST fold takes the earlier one; in a gap, none.
/// The first moment of a day. Where the clocks go forward at midnight (Chile, Cuba) a day
/// has no 00:00, and an interval schedule that looked for it stopped.
fn day_start(d: NaiveDate) -> Option<DateTime<Local>> {
    first_hour(|t| local_at(d, t))
}

fn first_hour<T>(at: impl Fn(NaiveTime) -> Option<T>) -> Option<T> {
    (0..4).find_map(|h| at(NaiveTime::from_hms_opt(h, 0, 0)?))
}

fn local_at(d: NaiveDate, t: NaiveTime) -> Option<DateTime<Local>> {
    NaiveDateTime::new(d, t)
        .and_local_timezone(Local)
        .earliest()
}

/// "YYYY-MM-DD HH:MM" for display.
pub fn fmt_when(dt: DateTime<Local>) -> String {
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 12-26, C12: a day whose clocks skip midnight starts at its first hour there is.
    #[test]
    fn a_day_without_a_midnight_starts_an_hour_later() {
        let one = NaiveTime::from_hms_opt(1, 0, 0).unwrap();
        assert_eq!(first_hour(|t| (t >= one).then_some(t)), Some(one));
        assert_eq!(first_hour(Some), Some(NaiveTime::MIN));
    }

    /// DeepSeek's peaks (weekday 01-04 and 06-10 UTC) push a run to the end of the peak;
    /// other hours and weekends stay. A schedule with the option lands only off-peak.
    #[test]
    fn offpeak_moves_runs_out_of_deepseek_peaks() {
        use chrono::{TimeZone, Utc};
        let at = |y, mo, d, h, mi| {
            Utc.with_ymd_and_hms(y, mo, d, h, mi, 0)
                .unwrap()
                .with_timezone(&Local)
        };
        // 2026-11-04 is a Wednesday.
        assert_eq!(
            deepseek_offpeak_from(at(2026, 11, 4, 2, 30)),
            at(2026, 11, 4, 4, 0)
        );
        assert_eq!(
            deepseek_offpeak_from(at(2026, 11, 4, 6, 0)),
            at(2026, 11, 4, 10, 0)
        );
        assert_eq!(
            deepseek_offpeak_from(at(2026, 11, 4, 9, 59)),
            at(2026, 11, 4, 10, 0)
        );
        for free in [
            at(2026, 11, 4, 4, 0),
            at(2026, 11, 4, 0, 59),
            at(2026, 11, 4, 12, 0),
            at(2026, 11, 7, 2, 0),
        ] {
            assert_eq!(deepseek_offpeak_from(free), free);
            assert!(deepseek_offpeak(free));
        }
        assert!(!deepseek_offpeak(at(2026, 11, 4, 7, 0)));
        let now = at(2026, 11, 3, 12, 0);
        let mut s = Schedule {
            enabled: true,
            repeat: SchedRepeat::Interval,
            interval_hours: 1,
            interval_mins: 0,
            offpeak_only: true,
            ..Default::default()
        };
        let peak = at(2026, 11, 4, 7, 0).with_timezone(&Local);
        s.date = peak.format("%Y-%m-%d").to_string();
        s.time = peak.format("%H:%M").to_string();
        s.armed_at = Some(now);
        for due in s.upcoming(now, 3) {
            assert!(deepseek_offpeak(due), "{due}");
        }
        assert_eq!(s.next_due(now), Some(at(2026, 11, 4, 10, 0)));
    }
    use chrono::TimeZone;

    /// Monday 2026-11-02 at hh:mm, local time.
    fn mon(h: u32, m: u32) -> DateTime<Local> {
        Local
            .with_ymd_and_hms(2026, 11, 2, h, m, 0)
            .single()
            .unwrap()
    }

    fn sched_on(repeat: SchedRepeat, date: &str, time: &str) -> Schedule {
        Schedule {
            enabled: true,
            date: date.to_string(),
            time: time.to_string(),
            repeat,
            interval_mins: 60,
            ..Default::default()
        }
    }

    /// Daily with only Wed and Fri on: from Monday the next runs are Wed, Fri, then next Wed.
    #[test]
    fn daily_runs_only_on_switched_on_weekdays() {
        let mut s = sched_on(SchedRepeat::Daily, "2026-11-02", "09:00");
        s.skip_days = 0x7F;
        s.set_weekday(2, true); // Wed
        s.set_weekday(4, true); // Fri
        let next = s.upcoming(mon(10, 0), 3);
        let days: Vec<String> = next
            .iter()
            .map(|d| d.format("%m-%d %a %H:%M").to_string())
            .collect();
        assert_eq!(
            days,
            ["11-04 Wed 09:00", "11-06 Fri 09:00", "11-11 Wed 09:00"]
        );
        // Every day off: nothing to run, and the UI says why.
        s.skip_days = 0x7F;
        assert_eq!(s.next_due(mon(10, 0)), None);
        assert_eq!(s.idle_reason(mon(10, 0)), Some(SchedIdle::NoDays));
    }

    /// Every 3 days from the start date keeps its rhythm.
    #[test]
    fn slots_nobody_was_there_for_are_counted() {
        let mut s = sched_on(SchedRepeat::Daily, "", "09:00");
        let (seen, now) = (mon(18, 0), mon(18, 0) + TimeDelta::days(3));
        let missed = s.missed(seen, now).unwrap();
        assert_eq!(
            (missed.count, missed.last),
            (3, mon(9, 0) + TimeDelta::days(3))
        );
        assert!(missed.words(crate::i18n::Lang::Ko).contains("3번"));
        // Closed after the day's run and open again before the next.
        assert_eq!(s.missed(seen, mon(23, 0)), None);
        // Of two runs left, no more than two are missed.
        (s.max_runs, s.runs_done) = (5, 3);
        assert_eq!(s.missed(seen, now).unwrap().count, 2);
        s.enabled = false;
        assert_eq!(s.missed(seen, now), None);
        let date = mon(9, 0).format("%Y-%m-%d").to_string();
        let once = sched_on(SchedRepeat::Once, &date, "09:00");
        assert_eq!(once.missed(mon(8, 0), now).unwrap().count, 1);
        assert_eq!(
            once.missed(mon(10, 0), now),
            None,
            "past when it was closed"
        );
        let mut often = sched_on(SchedRepeat::Interval, &date, "09:00");
        (often.interval_hours, often.interval_mins) = (0, 1);
        assert_eq!(often.missed(seen, now).unwrap().count, 1_000);
    }

    #[test]
    fn every_n_days_counts_from_the_start_date() {
        let mut s = sched_on(SchedRepeat::EveryDays, "2026-11-01", "08:30");
        s.every_days = 3;
        let next = s.upcoming(mon(10, 0), 3);
        let days: Vec<String> = next
            .iter()
            .map(|d| d.format("%m-%d %H:%M").to_string())
            .collect();
        assert_eq!(days, ["11-04 08:30", "11-07 08:30", "11-10 08:30"]);
    }

    /// Shown as 0h 0m, so it must not quietly become "every minute".
    #[test]
    fn zero_interval_never_comes_due() {
        let mut s = sched_on(SchedRepeat::Interval, "2026-11-06", "18:00");
        s.interval_hours = 0;
        s.interval_mins = 0;
        assert!(s.upcoming(mon(10, 0), 3).is_empty());
        s.interval_mins = 1;
        assert!(!s.upcoming(mon(10, 0), 3).is_empty());
    }

    /// A date that cannot be read is not "no end date".
    #[test]
    fn unreadable_end_date_does_not_repeat_forever() {
        let mut s = sched_on(SchedRepeat::Interval, "2026-11-06", "18:00");
        s.interval_hours = 1;
        s.interval_mins = 0;
        s.end_date = "2026-13-99".to_string();
        assert!(s.end_date_invalid());
        assert!(s.upcoming(mon(10, 0), 3).is_empty());
        s.end_date.clear();
        assert!(!s.end_date_invalid());
        assert!(!s.upcoming(mon(10, 0), 3).is_empty());
    }

    /// Interval limited to weekdays skips the weekend and resumes on the grid on Monday.
    #[test]
    fn interval_skips_switched_off_days() {
        let mut s = sched_on(SchedRepeat::Interval, "2026-11-06", "18:00"); // Friday
        s.interval_hours = 4;
        s.interval_mins = 0;
        s.skip_days = 0b110_0000; // Sat, Sun off
        let fri = Local
            .with_ymd_and_hms(2026, 11, 6, 17, 0, 0)
            .single()
            .unwrap();
        let next = s.upcoming(fri, 3);
        let at: Vec<String> = next
            .iter()
            .map(|d| d.format("%a %H:%M").to_string())
            .collect();
        assert_eq!(at, ["Fri 18:00", "Fri 22:00", "Mon 02:00"]);
    }

    /// A run limit turns the schedule off after the last run; an end date stops it too.
    #[test]
    fn run_limit_and_end_date_stop_the_schedule() {
        let mut s = sched_on(SchedRepeat::Interval, "2026-11-02", "09:00");
        s.interval_mins = 30;
        s.max_runs = 2;
        s.armed_at = Some(mon(8, 0));
        assert!(s.tick(mon(9, 0)));
        assert!(s.tick(mon(9, 30)));
        assert!(!s.enabled, "kept running past the limit");
        assert_eq!(s.runs_done, 2);
        let mut e = sched_on(SchedRepeat::Daily, "2026-11-02", "09:00");
        e.end_date = "2026-11-03".to_string();
        let next = e.upcoming(mon(8, 0), 5);
        assert_eq!(next.len(), 2, "{next:?}");
        e.end_date = "2026-11-01".to_string();
        assert_eq!(e.idle_reason(mon(8, 0)), Some(SchedIdle::Ended));
    }

    /// A config saved before these options existed still runs every day without limits.
    #[test]
    fn older_saved_schedule_keeps_every_day() {
        let s: Schedule = serde_json::from_str(
            r#"{"enabled":true,"date":"","time":"09:00","repeat":"daily","interval_mins":60}"#,
        )
        .unwrap();
        assert_eq!((s.skip_days, s.max_runs, s.every_days), (0, 0, 0));
        assert_eq!(s.upcoming(mon(10, 0), 2).len(), 2);
    }

    fn now() -> DateTime<Local> {
        Local::now()
    }

    #[test]
    fn parse_accepts_time_only_as_today() {
        let n = now();
        let t = parse_target("", "23:59", n).unwrap();
        assert_eq!(t.date_naive(), n.date_naive());
        assert_eq!((t.hour(), t.minute()), (23, 59));
    }

    /// Typing "10:30" passes through "10:3"; a one-shot time already past when armed (or
    /// edited) is missed instead of firing a paid batch on the spot.
    #[test]
    fn once_in_the_past_when_armed_does_not_fire() {
        let n = now();
        let past = n - TimeDelta::minutes(5);
        let mut s = Schedule {
            enabled: true,
            date: past.format("%Y-%m-%d").to_string(),
            time: past.format("%H:%M").to_string(),
            repeat: SchedRepeat::Once,
            interval_mins: 60,
            interval_hours: 0,
            last_run: None,
            armed_at: None,
            ..Default::default()
        };
        assert!(!s.tick(n), "a time already past fired on arming");
        assert!(s.enabled);
        assert!(
            parse_target("", "10:3", n).is_none(),
            "half-typed minutes accepted"
        );
        assert!(parse_target("", "10:30", n).is_some());
    }

    #[test]
    fn parse_rejects_bad_shapes() {
        let n = now();
        assert!(parse_target("", "9시", n).is_none());
        assert!(parse_target("2026-13-40", "10:00", n).is_none());
        assert!(parse_target("", "", n).is_none());
    }

    #[test]
    fn once_fires_then_disables() {
        let n = now();
        let due = n - TimeDelta::minutes(1);
        let mut s = Schedule {
            enabled: true,
            date: due.format("%Y-%m-%d").to_string(),
            time: due.format("%H:%M").to_string(),
            repeat: SchedRepeat::Once,
            interval_mins: 60,
            interval_hours: 0,
            last_run: None,
            // Armed before the target time: reaching it fires.
            armed_at: Some(n - TimeDelta::minutes(10)),
            ..Default::default()
        };
        assert!(s.tick(n));
        assert!(!s.enabled);
        assert!(s.last_run.is_some());
        assert!(!s.tick(n));
    }

    #[test]
    fn daily_always_points_to_future() {
        let n = now();
        let s = Schedule {
            enabled: true,
            date: String::new(),
            time: "00:00".to_string(),
            repeat: SchedRepeat::Daily,
            interval_mins: 60,
            interval_hours: 0,
            last_run: None,
            armed_at: None,
            ..Default::default()
        };
        let due = s.next_due(n).unwrap();
        assert!(due > n);
        // Must be tomorrow 00:00.
        assert_eq!((due.hour(), due.minute()), (0, 0));
    }

    #[test]
    fn interval_counts_from_last_run() {
        let n = now();
        let s = Schedule {
            enabled: true,
            date: String::new(),
            time: "00:00".to_string(),
            repeat: SchedRepeat::Interval,
            interval_mins: 30,
            interval_hours: 0,
            last_run: Some(n),
            armed_at: None,
            ..Default::default()
        };
        let due = s.next_due(n).unwrap();
        assert_eq!((due - n).num_minutes(), 30);
    }

    #[test]
    fn disabled_never_fires() {
        let n = now();
        let mut s = Schedule::default();
        assert!(!s.tick(n));
        assert!(s.next_due(n).is_none());
    }

    #[test]
    fn interval_hours_add_to_mins() {
        let n = now();
        let s = Schedule {
            enabled: true,
            date: String::new(),
            time: "00:00".to_string(),
            repeat: SchedRepeat::Interval,
            interval_mins: 30,
            interval_hours: 1,
            last_run: Some(n),
            armed_at: None,
            ..Default::default()
        };
        let due = s.next_due(n).unwrap();
        assert_eq!((due - n).num_minutes(), 90);
    }

    fn at(h: u32, m: u32) -> DateTime<Local> {
        local_at(
            NaiveDate::from_ymd_opt(2026, 11, 3).unwrap(),
            NaiveTime::from_hms_opt(h, m, 0).unwrap(),
        )
        .unwrap()
    }

    fn sched(repeat: SchedRepeat, time: &str) -> Schedule {
        Schedule {
            enabled: true,
            date: "2026-11-03".to_string(),
            time: time.to_string(),
            repeat,
            interval_mins: 30,
            ..Schedule::default()
        }
    }

    #[test]
    fn daily_fires_at_its_time_then_moves_to_tomorrow() {
        let mut s = sched(SchedRepeat::Daily, "09:00");
        // Watched from 08:59: nothing yet, then the 09:00 slot fires exactly once.
        assert!(!s.tick(at(8, 59)));
        assert!(s.tick(at(9, 0)));
        assert!(!s.tick(at(9, 1)));
        let next = s.next_due(at(9, 1)).unwrap();
        assert_eq!(next.date_naive(), at(9, 0).date_naive().succ_opt().unwrap());
        assert_eq!((next.hour(), next.minute()), (9, 0));
        // And it fires again the next day.
        assert!(s.tick(next));
    }

    #[test]
    fn daily_does_not_fire_a_missed_slot_on_launch() {
        let mut s = sched(SchedRepeat::Daily, "09:00");
        // App opened at 15:00: today's 09:00 is missed, not run late.
        assert!(!s.tick(at(15, 0)));
        assert!(s.next_due(at(15, 0)).unwrap() > at(15, 0));
    }

    #[test]
    fn interval_with_old_start_does_not_fire_on_launch() {
        let mut s = sched(SchedRepeat::Interval, "09:00");
        // Opened at 15:10 with a 30-minute grid from 09:00: next slot is 15:30.
        assert!(!s.tick(at(15, 10)));
        assert_eq!(s.next_due(at(15, 10)), Some(at(15, 30)));
        assert!(s.tick(at(15, 30)));
        assert_eq!(s.next_due(at(15, 31)), Some(at(16, 0)));
    }

    fn node_sched() -> NodeSched {
        NodeSched {
            enabled: true,
            wait_mins: 30,
            ..NodeSched::default()
        }
    }

    #[test]
    fn node_fires_once_after_wait_then_disables() {
        let n = now();
        let mut s = node_sched();
        s.arm(n);
        assert!(!s.due(n));
        let later = n + TimeDelta::minutes(31);
        assert!(s.due(later));
        assert!(s.fire(later, ""));
        assert_eq!(s.runs_done, 1);
        // loop_count defaults to 1, so it turns off after one run.
        assert!(!s.enabled);
        assert!(!s.fire(later, ""));
    }

    #[test]
    fn node_wait_hours_add_up_and_zero_becomes_one_minute() {
        let s = NodeSched {
            wait_hours: 1,
            wait_mins: 30,
            ..NodeSched::default()
        };
        assert_eq!(s.wait(), TimeDelta::minutes(90));
        let zero = NodeSched::default();
        assert_eq!(zero.wait(), TimeDelta::minutes(1));
    }

    #[test]
    fn node_loops_count_times() {
        let n = now();
        let mut s = node_sched();
        s.loop_count = 3;
        s.arm(n);
        for i in 0..3 {
            let at = n + TimeDelta::minutes(31 * (i + 1));
            assert!(s.fire(at, ""), "fire {i} should run");
        }
        assert_eq!(s.runs_done, 3);
        assert!(!s.enabled);
    }

    #[test]
    fn node_stops_when_output_contains_marker() {
        let n = now();
        let mut s = node_sched();
        s.loop_count = 99;
        s.stop_when_contains = "완료".to_string();
        s.arm(n);
        assert!(s.fire(n + TimeDelta::minutes(31), ""));
        // Stops at the next turn when the marker appears in the previous output.
        assert!(!s.fire(n + TimeDelta::minutes(62), "작업 완료"));
        assert!(!s.enabled);
        assert_eq!(s.runs_done, 1);
    }

    #[test]
    fn node_stops_on_success_but_retries_errors() {
        let n = now();
        let mut s = node_sched();
        s.loop_count = 99;
        s.stop_on_success = true;
        s.arm(n);
        assert!(s.fire(n + TimeDelta::minutes(31), ""));
        // Keeps running on error output, stops on normal output.
        assert!(s.fire(n + TimeDelta::minutes(62), "[오류] 키 없음"));
        assert!(!s.fire(n + TimeDelta::minutes(93), "정상 결과"));
        assert!(!s.enabled);
        assert_eq!(s.runs_done, 2);
    }

    fn dec(day: u32, h: u32, m: u32) -> DateTime<Local> {
        Local
            .with_ymd_and_hms(2026, 12, day, h, m, 0)
            .single()
            .unwrap()
    }

    /// No date is the day it was switched on: every 3 days from Dec 1 runs on the 1st,
    /// 4th and 7th, not daily ("today" was asked again at every check).
    #[test]
    fn every_n_days_with_no_date_keeps_its_rhythm() {
        let mut s = sched_on(SchedRepeat::EveryDays, "", "09:00");
        s.every_days = 3;
        assert!(!s.tick(dec(1, 8, 0)), "armed before the slot");
        let mut fired = Vec::new();
        for day in 1..=7 {
            if s.tick(dec(day, 9, 0)) {
                fired.push(day);
            }
        }
        assert_eq!(fired, [1, 4, 7]);
    }

    /// A once with no date switched on after its time is missed, and stays missed: it ran
    /// the next day at that time.
    #[test]
    fn a_missed_once_with_no_date_does_not_run_the_next_day() {
        let mut s = sched_on(SchedRepeat::Once, "", "09:00");
        assert!(!s.tick(dec(1, 10, 0)));
        assert_eq!(s.idle_reason(dec(1, 10, 0)), Some(SchedIdle::Missed));
        assert!(!s.tick(dec(2, 9, 0)), "ran the next day");
        assert!(!s.tick(dec(2, 9, 1)));
    }

    /// A node schedule's run count is saved: "run 3 times" closed after 2 runs once more.
    #[test]
    fn a_node_schedules_run_count_is_saved() {
        let sched = NodeSched {
            enabled: true,
            loop_count: 3,
            runs_done: 2,
            ..Default::default()
        };
        let back: NodeSched =
            serde_json::from_str(&serde_json::to_string(&sched).unwrap()).unwrap();
        assert_eq!(back.runs_done, 2);
        let fresh: NodeSched = serde_json::from_str("{}").unwrap();
        assert_eq!(fresh.runs_done, 0);
    }

    /// R13: "every 3 days" with no start date keeps its cycle over a restart (the day it
    /// was switched on was memory only, so the cycle started again from each launch).
    #[test]
    fn every_n_days_without_a_date_survives_a_restart() {
        use chrono::TimeZone;
        let at = |d: u32, h: u32, m: u32| {
            Local
                .with_ymd_and_hms(2026, 3, d, h, m, 0)
                .single()
                .unwrap()
        };
        let mut s = Schedule {
            enabled: true,
            date: String::new(),
            time: "09:00".to_string(),
            repeat: SchedRepeat::EveryDays,
            every_days: 3,
            ..Default::default()
        };
        assert!(!s.tick(at(10, 8, 0)), "day 1 before 09:00");
        assert!(
            s.tick(at(10, 9, 0) + TimeDelta::seconds(30)),
            "setup: day 1 09:00 runs"
        );
        // Restart: saved and read back.
        let json = serde_json::to_string(&s).unwrap();
        let mut s: Schedule = serde_json::from_str(&json).unwrap();
        assert!(!s.tick(at(11, 8, 0)), "day 2 launch");
        assert!(
            !s.tick(at(11, 9, 0) + TimeDelta::seconds(30)),
            "day 2 09:00"
        );
        assert!(
            !s.tick(at(12, 9, 0) + TimeDelta::seconds(30)),
            "day 3 09:00"
        );
        assert!(
            s.tick(at(13, 9, 0) + TimeDelta::seconds(30)),
            "day 4 09:00 is the next"
        );
        // An edit starts the cycle over from the next tick.
        s.reset();
        let json = serde_json::to_string(&s).unwrap();
        let mut s: Schedule = serde_json::from_str(&json).unwrap();
        assert!(!s.tick(at(14, 8, 0)));
        assert!(
            s.tick(at(14, 9, 0) + TimeDelta::seconds(30)),
            "re-anchored on day 5"
        );
    }
}

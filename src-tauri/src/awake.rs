//! Whether Vorssaint, another menu bar app, keeps the Mac awake.
//!
//! This only looks. macOS tells any app that asks which others keep the Mac awake, and nothing here
//! asks for more than that or has a way to change it.

use std::ptr;

use objc2::{
    rc::{autoreleasepool, Retained},
    runtime::AnyObject,
};
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSArray, NSDate, NSDictionary, NSNumber, NSString};
use objc2_io_kit::{kIOReturnSuccess, IOPMCopyAssertionsByProcess};
use serde::Serialize;

pub const VORSSAINT: &str = "com.vorssaint.utils";

/// What an app can hold on to that keeps the display on, and with it the Mac.
const DISPLAY_HOLDS: [&str; 2] = ["PreventUserIdleDisplaySleep", "NoDisplaySleepAssertion"];
/// What an app can hold on to that keeps only the Mac awake.
const MAC_HOLDS: [&str; 3] = [
    "PreventUserIdleSystemSleep",
    "NoIdleSleepAssertion",
    "PreventSystemSleep",
];

type Hold = NSDictionary<NSString, AnyObject>;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct KeepAwake {
    is_on: bool,
    /// Whether the display stays on as well.
    with_display: bool,
    /// When it began, in milliseconds since 1970. macOS says so without promising to.
    since: Option<i64>,
}

/// What Vorssaint is doing, or `None` if macOS won't say.
pub fn vorssaint() -> Option<KeepAwake> {
    let name = NSString::from_str(VORSSAINT);
    kept_awake_by(|pid| {
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .and_then(|app| app.bundleIdentifier())
            .is_some_and(|id| id == name)
    })
}

/// Whether Vorssaint is open or macOS knows where it is. It doesn't know of a copy that is offstage.
pub fn has_vorssaint() -> bool {
    autoreleasepool(|_| {
        let name = NSString::from_str(VORSSAINT);
        !NSRunningApplication::runningApplicationsWithBundleIdentifier(&name).is_empty()
            || NSWorkspace::sharedWorkspace()
                .URLForApplicationWithBundleIdentifier(&name)
                .is_some()
    })
}

fn kept_awake_by(is_theirs: impl Fn(libc::pid_t) -> bool) -> Option<KeepAwake> {
    autoreleasepool(|_| {
        let mut list = ptr::null();
        // SAFETY: the pointer is valid, and is only used if macOS says it filled it in.
        if unsafe { IOPMCopyAssertionsByProcess(&mut list) } != kIOReturnSuccess {
            return None;
        }
        // SAFETY: the list is ours to release, and a CFDictionary is an NSDictionary. Apple's header
        // says what is in it: for each process number, an array of dictionaries.
        let list: Retained<NSDictionary<NSNumber, NSArray<Hold>>> =
            unsafe { Retained::from_raw(list.cast_mut().cast()) }?;

        let (pids, holds) = list.to_vecs();
        let mut found = KeepAwake::default();
        for (_, holds) in pids
            .iter()
            .zip(holds)
            .filter(|(pid, _)| is_theirs(pid.as_i32()))
        {
            for hold in holds.iter() {
                found.add(&hold);
            }
        }
        Some(found)
    })
}

impl KeepAwake {
    fn add(&mut self, hold: &Hold) {
        let get = |key: &str| hold.objectForKey(&NSString::from_str(key));
        let kind = get("AssertType").and_then(|kind| kind.downcast::<NSString>().ok());
        let kind = kind.map(|kind| kind.to_string()).unwrap_or_default();
        let is_let_go = get("AssertLevel")
            .and_then(|level| level.downcast::<NSNumber>().ok())
            .is_some_and(|level| level.as_i32() == 0);
        let with_display = DISPLAY_HOLDS.contains(&kind.as_str());
        if is_let_go || !(with_display || MAC_HOLDS.contains(&kind.as_str())) {
            return;
        }
        let since = get("AssertStartWhen")
            .and_then(|date| date.downcast::<NSDate>().ok())
            .map(|date| (date.timeIntervalSince1970() * 1000.0) as i64);
        self.is_on = true;
        self.with_display |= with_display;
        self.since = [self.since, since].into_iter().flatten().min();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        process::{Child, Command},
        thread,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    /// Has a tool that comes with macOS keep the Mac awake, for as long as a test needs it.
    struct Caffeine(Child);

    impl Caffeine {
        fn new(flag: &str) -> Self {
            let tool = Command::new("/usr/bin/caffeinate")
                .args([flag, "-t", "20"])
                .spawn()
                .unwrap();
            Self(tool)
        }

        fn found(&self) -> KeepAwake {
            kept_awake_by(|pid| pid as u32 == self.0.id()).unwrap()
        }

        /// It takes a moment to start.
        fn wait(&self) -> KeepAwake {
            for _ in 0..100 {
                if self.found().is_on {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            self.found()
        }
    }

    impl Drop for Caffeine {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn sees_what_an_app_keeps_awake_and_since_when() {
        let mac = Caffeine::new("-i").wait();
        assert!(mac.is_on && !mac.with_display);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let ago = now.as_millis() as i64 - mac.since.unwrap();
        assert!((-1000..20_000).contains(&ago), "began {ago} ms ago");

        let display = Caffeine::new("-d").wait();
        assert!(display.is_on && display.with_display);
    }

    #[test]
    fn sees_when_it_stops_and_ignores_everyone_else() {
        let mut tool = Caffeine::new("-i");
        assert!(tool.wait().is_on);
        assert_eq!(kept_awake_by(|_| false), Some(KeepAwake::default()));
        tool.0.kill().unwrap();
        tool.0.wait().unwrap();
        assert_eq!(tool.found(), KeepAwake::default());
    }
}

//! What the My Stage tab remembers, in `config.json` beside the hidden apps.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use chrono::{Datelike, NaiveDateTime, NaiveTime, TimeDelta};
use serde::{Deserialize, Serialize};

const CONFIG: &str = "config.json";
/// How long Decoy Mode lasts when it is entered from the menu bar icon.
const DECOY_BREAK: TimeDelta = TimeDelta::minutes(5);
/// How long there is no way out after the panic button.
const PANIC_LOCK: TimeDelta = TimeDelta::seconds(30);

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Whatever the rest of macOS uses.
    #[default]
    Auto,
    Light,
    Dark,
}

/// What the menu bar icon passes itself off as.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mask {
    #[default]
    Default,
    Display,
    Awake,
    Clip,
    Stats,
    Ghost,
}

/// The keys that get past a decoy.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Shortcut {
    pub meta: bool,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub key: String,
}

impl Default for Shortcut {
    fn default() -> Self {
        Self {
            meta: true,
            shift: true,
            alt: false,
            ctrl: false,
            key: "o".into(),
        }
    }
}

/// A shortcut that works in every app. Those go by the key itself, not by what is printed on it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct GlobalShortcut {
    #[serde(flatten)]
    pub keys: Shortcut,
    /// The key's name in JavaScript, such as `KeyP`.
    pub code: String,
}

/// What a press of the panic shortcut does.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PanicButton {
    pub enabled: bool,
    pub shortcut: GlobalShortcut,
    /// Where the apps to hide are when they aren't hidden.
    pub apps: Vec<PathBuf>,
    /// The mask to put on, if it should change.
    mask: Option<Mask>,
    /// The mask whose decoy goes up, if that isn't the one for the mask that is on.
    decoy: Option<Mask>,
    /// Whether a triple-click on the decoy's title is a way out, besides the unlock shortcut.
    triple_click: bool,
}

impl Default for PanicButton {
    fn default() -> Self {
        Self {
            enabled: false,
            shortcut: GlobalShortcut {
                keys: Shortcut {
                    meta: true,
                    shift: false,
                    alt: true,
                    ctrl: true,
                    key: "p".into(),
                },
                code: "KeyP".into(),
            },
            apps: Vec::new(),
            mask: None,
            decoy: None,
            triple_click: true,
        }
    }
}

/// The time after the panic button was pressed, until the user finds the way out.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Panic {
    /// Until then there is none.
    locked_until: NaiveDateTime,
}

/// Whether something that was to last this long is over. More time left than there was to begin with
/// means that the clock was set back.
pub fn is_over(until: NaiveDateTime, length: TimeDelta, now: NaiveDateTime) -> bool {
    now >= until || until - now > length
}

/// A time of the week when some apps are offstage by themselves.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Schedule {
    pub id: String,
    pub enabled: bool,
    /// The days it starts on, from 0 for Sunday to 6 for Saturday.
    pub days: Vec<u8>,
    #[serde(with = "hours_and_minutes")]
    pub start_time: NaiveTime,
    /// On the next day if it isn't after the start.
    #[serde(with = "hours_and_minutes")]
    pub end_time: NaiveTime,
    /// Where the apps are when they aren't hidden.
    pub apps: Vec<PathBuf>,
    pub override_mask: Option<Mask>,
    pub override_decoy: Option<bool>,
}

impl Schedule {
    /// Its times the way the popover shows them, such as `08:30 – 15:00`.
    pub fn times(&self) -> String {
        let (start, end) = (self.start_time, self.end_time);
        format!("{} – {}", start.format("%H:%M"), end.format("%H:%M"))
    }

    pub fn is_on(&self, now: NaiveDateTime) -> bool {
        let today = now.weekday().num_days_from_sunday() as u8;
        let yesterday = (today + 6) % 7;
        let (time, start, end) = (now.time(), self.start_time, self.end_time);
        let from_today = self.days.contains(&today) && time >= start;
        self.enabled
            && if start < end {
                from_today && time < end
            } else {
                from_today || (self.days.contains(&yesterday) && time < end)
            }
    }
}

/// Times as the popover writes them, such as `08:30`.
mod hours_and_minutes {
    use chrono::NaiveTime;
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    const FORMAT: &str = "%H:%M";

    pub fn serialize<S: Serializer>(time: &NaiveTime, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(&time.format(FORMAT))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<NaiveTime, D::Error> {
        let time = String::deserialize(from)?;
        NaiveTime::parse_from_str(&time, FORMAT).map_err(D::Error::custom)
    }
}

/// A setting that a schedule has changed for as long as it is on.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct Held<T> {
    /// What the user had chosen, to go back to afterwards.
    own: T,
    /// What the schedule changed it to. The user may have changed it again since.
    held_at: T,
}

/// The snapshot of the settings that schedules have changed. It is saved with the rest, so that they
/// can still go back if Offstage quits in the meantime.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct BeforeSchedule {
    mask_preset: Option<Held<Mask>>,
    decoy_enabled: Option<Held<bool>>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Config {
    pub theme: Theme,
    pub mask_preset: Mask,
    pub decoy_enabled: bool,
    /// What the user has written on the scratchpad decoy.
    pub decoy_notes: String,
    /// Whether that is HTML, as it is once written on. Older notes are plain text.
    pub decoy_notes_formatted: bool,
    pub unlock_shortcut: Shortcut,
    pub schedules: Vec<Schedule>,
    /// The schedule that last began, or that the user last added, edited or switched.
    recent_schedule: Option<String>,
    /// When the few minutes of Decoy Mode are over.
    pub decoy_until: Option<NaiveDateTime>,
    pub before_schedule: BeforeSchedule,
    pub panic_button: PanicButton,
    /// Saved with the rest, so that quitting Offstage is no way out.
    pub panicking: Option<Panic>,
}

/// New values for some of the settings. The popover sends only what the user changed, so that it
/// can't undo what a schedule has done in the meantime.
#[derive(Debug, Default, Deserialize)]
pub struct Changes {
    theme: Option<Theme>,
    mask_preset: Option<Mask>,
    decoy_enabled: Option<bool>,
    decoy_notes: Option<String>,
    decoy_notes_formatted: Option<bool>,
    unlock_shortcut: Option<Shortcut>,
    pub schedules: Option<Vec<Schedule>>,
    pub panic_button: Option<PanicButton>,
}

impl Config {
    pub fn apply(&mut self, changes: Changes) {
        fn set<T>(setting: &mut T, new: Option<T>) {
            if let Some(new) = new {
                *setting = new;
            }
        }
        set(&mut self.theme, changes.theme);
        set(&mut self.mask_preset, changes.mask_preset);
        if changes.decoy_enabled.is_some() {
            // The user's own choice takes the place of the few minutes.
            self.decoy_until = None;
        }
        set(&mut self.decoy_enabled, changes.decoy_enabled);
        set(&mut self.decoy_notes, changes.decoy_notes);
        set(
            &mut self.decoy_notes_formatted,
            changes.decoy_notes_formatted,
        );
        set(&mut self.unlock_shortcut, changes.unlock_shortcut);
        set(&mut self.panic_button, changes.panic_button);
        if let Some(schedules) = changes.schedules {
            if let Some(used) = schedules.iter().find(|new| !self.schedules.contains(new)) {
                self.recent_schedule = Some(used.id.clone());
            }
            self.schedules = schedules;
        }
    }

    /// The mask that is on. Panic goes before the user's choice and any schedule's, without changing
    /// either, so that both still hold afterwards.
    pub fn mask(&self) -> Mask {
        let panic = self.panicking.and(self.panic_button.mask);
        panic.unwrap_or(self.mask_preset)
    }

    /// Whether the popover opens on a decoy.
    pub fn is_decoy(&self) -> bool {
        self.panicking.is_some() || self.decoy_enabled
    }

    /// Whether the panic button has only just been pressed.
    pub fn is_locked(&self, now: NaiveDateTime) -> bool {
        self.panicking
            .is_some_and(|panic| !is_over(panic.locked_until, PANIC_LOCK, now))
    }

    /// Starts the panic, unless the button is off or there is one already. Returns whether it did.
    pub fn start_panic(&mut self, now: NaiveDateTime) -> bool {
        let starts = self.panic_button.enabled && self.panicking.is_none();
        if starts {
            self.panicking = Some(Panic {
                locked_until: now + PANIC_LOCK,
            });
        }
        starts
    }

    /// Ends the panic if this is a way out by now. Returns whether it did.
    pub fn end_panic(&mut self, by_triple_click: bool, now: NaiveDateTime) -> bool {
        let is_way_out = !by_triple_click || self.panic_button.triple_click;
        let ends = self.panicking.is_some() && is_way_out && !self.is_locked(now);
        if ends {
            self.panicking = None;
        }
        ends
    }

    /// The schedule used last, or the newest one if that isn't known.
    pub fn recent_schedule(&self) -> Option<&Schedule> {
        let recent = self.recent_schedule.as_ref();
        let known = self.schedules.iter().find(|one| Some(&one.id) == recent);
        known.or(self.schedules.last())
    }

    /// Switches a schedule on or off.
    pub fn switch_schedule(&mut self, id: &str) {
        if let Some(schedule) = self.schedules.iter_mut().find(|one| one.id == id) {
            schedule.enabled = !schedule.enabled;
            self.recent_schedule = Some(id.to_owned());
        }
    }

    /// Notes which schedule was used last, given those that have just begun.
    pub fn note_begun(&mut self, begun: &[&Schedule]) {
        let recent = self.recent_schedule.as_ref();
        if let Some(last) = begun.last() {
            // Several can begin at once, such as when Offstage opens.
            if !begun.iter().any(|one| Some(&one.id) == recent) {
                self.recent_schedule = Some(last.id.clone());
            }
        }
    }

    /// Turns Decoy Mode on for a few minutes. `follow` turns it off again.
    pub fn take_decoy_break(&mut self, now: NaiveDateTime) {
        if !self.decoy_enabled {
            self.decoy_enabled = true;
            self.decoy_until = Some(now + DECOY_BREAK);
        }
    }

    /// Changes the mask and Decoy Mode to what the schedules that are on ask for, and back once none
    /// of them does. The first schedule that has a wish gets it. A few minutes of Decoy Mode are left
    /// to run out first. Returns whether anything changed.
    pub fn follow(&mut self, schedules_on: &[Schedule], now: NaiveDateTime) -> bool {
        let before = self.clone();
        let is_over = |until| is_over(until, DECOY_BREAK, now);
        if self.decoy_until.is_some_and(is_over) {
            self.decoy_until = None;
            self.decoy_enabled = false;
        }

        let mask = schedules_on.iter().find_map(|on| on.override_mask);
        let held = &mut self.before_schedule;
        hold(&mut self.mask_preset, &mut held.mask_preset, mask);
        if self.decoy_until.is_none() {
            let decoy = schedules_on.iter().find_map(|on| on.override_decoy);
            hold(&mut self.decoy_enabled, &mut held.decoy_enabled, decoy);
        }
        *self != before
    }

    /// Reads the saved config. A damaged one is set aside, since it may still hold the notes.
    pub fn load(vault: &Path) -> Self {
        let path = path_in(vault);
        let json = match fs::read(&path) {
            Ok(json) => json,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    eprintln!("{} can't be read: {error}", path.display());
                }
                return Self::default();
            }
        };
        serde_json::from_slice(&json).unwrap_or_else(|error| {
            eprintln!("{} is damaged: {error}", path.display());
            let _ = fs::rename(&path, path.with_extension("json.damaged"));
            Self::default()
        })
    }

    /// Replaces the saved config in one step, so a crash can't leave half of one.
    pub fn save(&self, vault: &Path) -> Result<(), String> {
        let path = path_in(vault);
        let draft = path.with_extension("json.new");
        fs::create_dir_all(vault)
            .and_then(|()| serde_json::to_vec_pretty(self).map_err(io::Error::from))
            .and_then(|json| fs::write(&draft, json))
            .and_then(|()| fs::rename(&draft, &path))
            .map_err(|error| format!("{} can't be saved: {error}", path.display()))
    }
}

/// Holds a setting at a value, or lets go of it if there is none. While the value stays the same, the
/// user is free to change the setting.
fn hold<T: Copy + PartialEq>(setting: &mut T, held: &mut Option<Held<T>>, value: Option<T>) {
    match (value, *held) {
        (Some(value), Some(held)) if held.held_at == value => {}
        (Some(value), before) => {
            let own = before.map_or(*setting, |held| held.own);
            *held = Some(Held {
                own,
                held_at: value,
            });
            *setting = value;
        }
        (None, Some(before)) => {
            *setting = before.own;
            *held = None;
        }
        (None, None) => {}
    }
}

fn path_in(vault: &Path) -> PathBuf {
    vault.join(CONFIG)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    /// From 08:30 to 15:00 on weekdays, as the popover would send it.
    fn school() -> Schedule {
        serde_json::from_str(
            r#"{
                "id": "1",
                "enabled": true,
                "days": [1, 2, 3, 4, 5],
                "start_time": "08:30",
                "end_time": "15:00",
                "apps": ["/Applications/Discord.app"],
                "override_mask": "clip",
                "override_decoy": true
            }"#,
        )
        .unwrap()
    }

    /// A moment in the week that starts on Sunday, 3 January 2027.
    fn on(day: u32, time: &str) -> NaiveDateTime {
        let time = NaiveTime::parse_from_str(time, "%H:%M:%S").unwrap();
        NaiveDate::from_ymd_opt(2027, 1, 3 + day)
            .unwrap()
            .and_time(time)
    }

    /// Runs a test in a vault of its own, which doesn't exist yet.
    fn in_vault(test: &str, run: impl FnOnce(&Path)) {
        let name = format!("offstage-config-{}-{test}", std::process::id());
        let vault = std::env::temp_dir().join(name);
        run(&vault);
        let _ = fs::remove_dir_all(&vault);
    }

    #[test]
    fn what_was_saved_comes_back() {
        in_vault("round-trip", |vault| {
            assert_eq!(Config::load(vault), Config::default());
            let config = Config {
                theme: Theme::Dark,
                mask_preset: Mask::Awake,
                decoy_enabled: true,
                decoy_notes: "Milk\n“Eggs”".into(),
                unlock_shortcut: Shortcut {
                    alt: true,
                    key: "7".into(),
                    ..Shortcut::default()
                },
                schedules: vec![school()],
                recent_schedule: Some("1".into()),
                decoy_until: Some(on(1, "12:05:00")),
                ..Config::default()
            };
            config.save(vault).unwrap();
            assert_eq!(Config::load(vault), config);
        });
    }

    #[test]
    fn the_file_uses_the_names_the_popover_does() {
        let config = Config {
            schedules: vec![school()],
            ..Config::default()
        };
        assert_eq!(
            serde_json::to_value(config).unwrap(),
            serde_json::json!({
                "theme": "auto",
                "mask_preset": "default",
                "decoy_enabled": false,
                "decoy_notes": "",
                "decoy_notes_formatted": false,
                "unlock_shortcut": {
                    "meta": true, "shift": true, "alt": false, "ctrl": false, "key": "o",
                },
                "schedules": [{
                    "id": "1",
                    "enabled": true,
                    "days": [1, 2, 3, 4, 5],
                    "start_time": "08:30",
                    "end_time": "15:00",
                    "apps": ["/Applications/Discord.app"],
                    "override_mask": "clip",
                    "override_decoy": true,
                }],
                "recent_schedule": null,
                "decoy_until": null,
                "before_schedule": { "mask_preset": null, "decoy_enabled": null },
                "panic_button": {
                    "enabled": false,
                    "shortcut": {
                        "meta": true, "shift": false, "alt": true, "ctrl": true, "key": "p",
                        "code": "KeyP",
                    },
                    "apps": [],
                    "mask": null,
                    "decoy": null,
                    "triple_click": true,
                },
                "panicking": null,
            })
        );
    }

    #[test]
    fn a_schedule_is_on_from_its_start_until_its_end() {
        let school = school();
        assert!(!school.is_on(on(1, "08:29:59")));
        assert!(school.is_on(on(1, "08:30:00")));
        assert!(school.is_on(on(5, "14:59:59")));
        assert!(!school.is_on(on(5, "15:00:00")));
        assert!(!school.is_on(on(0, "12:00:00")), "on Sunday");
        assert!(!school.is_on(on(6, "12:00:00")), "on Saturday");

        let off = Schedule {
            enabled: false,
            ..school
        };
        assert!(!off.is_on(on(1, "12:00:00")));
    }

    #[test]
    fn a_night_belongs_to_the_day_it_starts_on() {
        let time = |time| NaiveTime::parse_from_str(time, "%H:%M").unwrap();
        let friday_night = Schedule {
            days: vec![5],
            start_time: time("22:00"),
            end_time: time("06:00"),
            ..school()
        };
        assert!(!friday_night.is_on(on(5, "05:00:00")), "Thursday's night");
        assert!(!friday_night.is_on(on(5, "21:59:59")));
        assert!(friday_night.is_on(on(5, "22:00:00")));
        assert!(friday_night.is_on(on(6, "05:59:59")));
        assert!(!friday_night.is_on(on(6, "06:00:00")));
        assert!(!friday_night.is_on(on(6, "23:00:00")));

        // From Saturday into the next week.
        let saturday_night = Schedule {
            days: vec![6],
            ..friday_night.clone()
        };
        assert!(saturday_night.is_on(on(0, "03:00:00")));

        let all_day = Schedule {
            end_time: friday_night.start_time,
            ..friday_night
        };
        assert!(all_day.is_on(on(6, "21:59:59")));
        assert!(!all_day.is_on(on(6, "22:00:00")));
    }

    #[test]
    fn settings_go_back_to_what_they_were_before_the_schedule() {
        let mut config = Config {
            mask_preset: Mask::Stats,
            ..Config::default()
        };
        assert!(config.follow(&[school()], on(1, "12:00:00")));
        assert_eq!(
            (config.mask_preset, config.decoy_enabled),
            (Mask::Clip, true)
        );

        // The user can still choose something else, and later checks leave that alone.
        config.mask_preset = Mask::Awake;
        assert!(!config.follow(&[school()], on(1, "12:00:00")));
        assert_eq!(config.mask_preset, Mask::Awake);

        // Neither a schedule that changes its mind nor a second one counts as the user's choice.
        let edited = Schedule {
            override_mask: Some(Mask::Ghost),
            ..school()
        };
        assert!(config.follow(&[edited, school()], on(1, "12:00:00")));
        assert_eq!(config.mask_preset, Mask::Ghost);

        assert!(config.follow(&[], on(1, "12:00:00")));
        assert_eq!(
            (config.mask_preset, config.decoy_enabled),
            (Mask::Stats, false)
        );
        assert_eq!(config.before_schedule, BeforeSchedule::default());
    }

    #[test]
    fn a_schedule_without_a_wish_leaves_settings_to_the_user() {
        let quiet = Schedule {
            override_mask: None,
            ..school()
        };
        let mut config = Config::default();
        config.follow(std::slice::from_ref(&quiet), on(1, "12:00:00"));
        config.mask_preset = Mask::Awake;
        config.follow(&[], on(1, "12:00:00"));
        assert_eq!(config.mask_preset, Mask::Awake);
    }

    #[test]
    fn a_decoy_break_ends_by_itself() {
        let mut config = Config::default();
        config.take_decoy_break(on(1, "12:00:00"));
        assert!(config.decoy_enabled);
        assert!(!config.follow(&[], on(1, "12:04:59")));
        assert!(config.decoy_enabled);
        assert!(config.follow(&[], on(1, "12:05:00")));
        assert_eq!(config, Config::default());

        // Nor does it last for hours if the clock is set back.
        config.take_decoy_break(on(1, "12:00:00"));
        config.follow(&[], on(1, "11:00:00"));
        assert!(!config.decoy_enabled);
    }

    #[test]
    fn the_users_own_choice_ends_a_decoy_break() {
        for choice in [true, false] {
            let mut config = Config::default();
            config.take_decoy_break(on(1, "12:00:00"));
            config.apply(Changes {
                decoy_enabled: Some(choice),
                ..Changes::default()
            });
            config.follow(&[], on(1, "13:00:00"));
            assert_eq!(config.decoy_enabled, choice);
        }

        // It doesn't cut short a Decoy Mode that was on already.
        let mut config = Config {
            decoy_enabled: true,
            ..Config::default()
        };
        config.take_decoy_break(on(1, "12:00:00"));
        config.follow(&[], on(1, "13:00:00"));
        assert!(config.decoy_enabled);
    }

    #[test]
    fn a_decoy_break_leaves_schedules_as_they_were() {
        let (noon, later) = (on(1, "12:00:00"), on(1, "12:05:00"));

        // One that begins in the meantime gets its way once the break is over.
        let mut config = Config::default();
        config.take_decoy_break(noon);
        config.follow(&[school()], noon);
        config.follow(&[school()], later);
        assert!(config.decoy_enabled);
        config.follow(&[], on(1, "15:00:00"));
        assert!(!config.decoy_enabled);

        // One that the user had overruled stays overruled.
        config.follow(&[school()], noon);
        config.apply(serde_json::from_str(r#"{ "decoy_enabled": false }"#).unwrap());
        config.take_decoy_break(noon);
        config.follow(&[school()], later);
        assert!(!config.decoy_enabled);

        // One that ends in the meantime leaves nothing behind.
        config.take_decoy_break(noon);
        config.follow(&[], noon);
        assert!(config.decoy_enabled);
        config.follow(&[], later);
        assert!(!config.decoy_enabled);
        assert_eq!(config.before_schedule, BeforeSchedule::default());
    }

    /// A config whose panic button is on and puts on a mask.
    fn ready_to_panic() -> Config {
        Config {
            panic_button: PanicButton {
                enabled: true,
                mask: Some(Mask::Stats),
                ..PanicButton::default()
            },
            ..Config::default()
        }
    }

    #[test]
    fn there_is_no_way_out_of_a_panic_for_half_a_minute() {
        let mut config = ready_to_panic();
        assert!(config.start_panic(on(1, "12:00:00")));
        assert_eq!((config.mask(), config.is_decoy()), (Mask::Stats, true));

        // A second press doesn't start it over.
        assert!(!config.start_panic(on(1, "12:00:20")));
        for by_triple_click in [true, false] {
            assert!(!config.end_panic(by_triple_click, on(1, "12:00:29")));
        }
        assert!(config.is_decoy());

        for by_triple_click in [true, false] {
            let mut config = config.clone();
            assert!(config.end_panic(by_triple_click, on(1, "12:00:30")));
            assert_eq!(config, ready_to_panic(), "something else changed");
            assert_eq!((config.mask(), config.is_decoy()), (Mask::Default, false));
        }

        // Nor does it take hours if the clock is set back.
        assert!(config.end_panic(false, on(1, "11:00:00")));
    }

    #[test]
    fn a_triple_click_is_only_a_way_out_if_the_user_wants_it() {
        let mut config = ready_to_panic();
        config.panic_button.triple_click = false;
        config.start_panic(on(1, "12:00:00"));
        assert!(!config.end_panic(true, on(1, "13:00:00")));
        assert!(config.end_panic(false, on(1, "13:00:00")));
    }

    #[test]
    fn a_panic_button_that_is_off_does_nothing() {
        let mut config = Config::default();
        assert!(!config.start_panic(on(1, "12:00:00")));
        assert_eq!(config, Config::default());
    }

    #[test]
    fn a_panic_outlasts_what_schedules_do_in_the_meantime() {
        let mut config = ready_to_panic();
        config.follow(&[school()], on(1, "14:59:00"));
        assert_eq!(config.mask(), Mask::Clip);
        config.start_panic(on(1, "14:59:50"));
        assert_eq!(config.mask(), Mask::Stats);

        // The schedule ends, and takes its mask and decoy with it, but the panic goes on.
        config.follow(&[], on(1, "15:00:00"));
        assert_eq!((config.mask(), config.is_decoy()), (Mask::Stats, true));
        config.end_panic(false, on(1, "15:01:00"));
        assert_eq!(config, ready_to_panic());
    }

    #[test]
    fn a_panic_goes_on_after_a_restart() {
        in_vault("panic", |vault| {
            let mut config = ready_to_panic();
            config.start_panic(on(1, "12:00:00"));
            config.save(vault).unwrap();
            assert_eq!(Config::load(vault), config);
        });
    }

    #[test]
    fn the_schedule_used_last_is_the_one_on_the_menu() {
        let named = |id: &str| Schedule {
            id: id.into(),
            ..school()
        };
        let recent = |config: &Config| config.recent_schedule().map(|one| one.id.clone());
        let mut config = Config::default();
        assert_eq!(recent(&config), None);

        config.schedules = vec![named("1"), named("2"), named("3")];
        assert_eq!(recent(&config).unwrap(), "3", "the newest");
        config.note_begun(&[&named("1")]);
        assert_eq!(recent(&config).unwrap(), "1", "the one that began");
        config.note_begun(&[]);
        config.note_begun(&[&named("1"), &named("2")]);
        assert_eq!(recent(&config).unwrap(), "1", "still, when several begin");

        config.switch_schedule("2");
        assert_eq!(recent(&config).unwrap(), "2", "the one just switched");
        assert!(!config.schedules[1].enabled);

        let mut schedules = config.schedules.clone();
        schedules[2].apps.clear();
        config.apply(Changes {
            schedules: Some(schedules),
            ..Changes::default()
        });
        assert_eq!(recent(&config).unwrap(), "3", "the one just edited");

        config.schedules.pop();
        assert_eq!(recent(&config).unwrap(), "2", "once that is deleted");
    }

    #[test]
    fn only_the_settings_that_were_sent_change() {
        let mut config = Config::default();
        config.follow(&[school()], on(1, "12:00:00"));
        config.apply(serde_json::from_str(r#"{ "decoy_notes": "Milk" }"#).unwrap());
        assert_eq!(config.decoy_notes, "Milk");
        assert_eq!(config.mask_preset, Mask::Clip);
    }

    #[test]
    fn settings_missing_from_the_file_keep_their_defaults() {
        in_vault("partial", |vault| {
            fs::create_dir_all(vault).unwrap();
            fs::write(path_in(vault), r#"{ "mask_preset": "ghost" }"#).unwrap();
            let expected = Config {
                mask_preset: Mask::Ghost,
                ..Config::default()
            };
            assert_eq!(Config::load(vault), expected);
        });
    }

    #[test]
    fn a_damaged_file_is_set_aside_rather_than_lost() {
        in_vault("damaged", |vault| {
            fs::create_dir_all(vault).unwrap();
            fs::write(path_in(vault), r#"{ "decoy_notes": "Milk"#).unwrap();
            assert_eq!(Config::load(vault), Config::default());

            Config::default().save(vault).unwrap();
            let kept = fs::read_to_string(vault.join("config.json.damaged")).unwrap();
            assert!(kept.contains("Milk"));
        });
    }
}

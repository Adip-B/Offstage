//! Offstage keeps chosen apps out of Finder, Spotlight, Siri and the app launchers.
//!
//! Hiding an app moves its bundle into `~/.offstage.noindex` and removes it from Launch Services.
//! The leading dot hides that folder from Finder, and the `.noindex` suffix keeps Spotlight out.
//! A manifest beside the bundles remembers where each one came from.

mod awake;
mod config;
mod gpu;
mod hotkey;

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashSet},
    ffi::{CStr, OsStr},
    fs, io,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    process::Command,
    ptr::NonNull,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    thread::{self, Thread},
    time::{Duration, Instant},
};

use block2::RcBlock;
use chrono::{Local, NaiveDateTime, TimeDelta};
use objc2::{rc::Retained, runtime::Bool, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSAutoresizingMaskOptions, NSBezierPath, NSColor, NSCompositingOperation, NSGraphicsContext,
    NSImage, NSImageResizingMode, NSRectFill, NSRunningApplication, NSScreen,
    NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow,
    NSWindowAnimationBehavior, NSWorkspace, NSWorkspaceDidWakeNotification,
};
use objc2_core_foundation::CGAffineTransform;
use objc2_foundation::{
    NSEdgeInsets, NSNotification, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSTimer,
};
use serde::{Deserialize, Serialize};
use sysinfo::{
    ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind, MINIMUM_CPU_UPDATE_INTERVAL,
};
use tauri::{
    include_image,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent},
    ActivationPolicy, AppHandle, Emitter, Manager, PhysicalPosition, RunEvent, State,
    WebviewWindow, WindowEvent, Wry,
};
use tauri_plugin_positioner::{Position, WindowExt};

use awake::KeepAwake;
use config::{is_over, Changes, Config, Mask, PanicButton, Schedule, Theme};

const VAULT: &str = ".offstage.noindex";
const MANIFEST: &str = ".manifest.json";
const OWN_BUNDLE_ID: &str = "com.local.offstage";
const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
/// macOS files App Management under `AppBundles`; `Privacy_AppManagement` is not a page it knows.
const APP_MANAGEMENT_SETTINGS: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_AppBundles";

const POPOVER: &str = "main";
/// How long the popover's spring takes to come to rest. Most of the movement is in the first third.
const OPENING: Duration = Duration::from_millis(600);
const TRAY: &str = "offstage";
/// What the menu bar icon's menu can do. The first is followed by the schedule's ID.
const SWITCH_SCHEDULE: &str = "switch-schedule:";
const DECOY_BREAK: &str = "decoy-break";
const QUIT: &str = "quit";
/// Tells the popover to fetch both lists again.
const APPS_CHANGED: &str = "apps-changed";
/// Tells the popover that it is about to be seen. It answers with `reveal`.
const OPENED: &str = "opened";
/// Tells the popover to put its decoy back up, if it has one.
const LOCK_DECOY: &str = "lock-decoy";
/// Tells the popover which apps are being moved, each time one gets a step further.
const MOVES_CHANGED: &str = "moves-changed";
/// Tells the popover that a schedule has begun, ended or moved an app.
const SCHEDULES_CHANGED: &str = "schedule-state-changed";
/// Tells the popover that the panic button was pressed, along with the settings since then.
const PANIC: &str = "panic";
/// What the manifest has in place of a schedule's ID for apps that the panic button hid.
const PANIC_ID: &str = "panic";
/// The radius of the bite taken out of each corner of the popover. styles.css has the same number.
const BITE: f64 = 16.0;

/// How often to check whether a launched app has quit.
const POLL: Duration = Duration::from_secs(3);
/// How often to look at the schedules. Changing one has them looked at straight away.
const SCHEDULE_CHECK: Duration = Duration::from_secs(30);
/// How often to look whether an app that the panic button told to quit has done so, at first.
const PANIC_CHECK: Duration = Duration::from_millis(500);
/// How long a preview of a schedule lasts.
const PREVIEW: TimeDelta = TimeDelta::seconds(30);
/// How long a launched app may take to show up as a process.
const SLOW_LAUNCH: Duration = Duration::from_secs(30);
/// How long an app may take to quit before hiding it is called off.
const SLOW_QUIT: Duration = Duration::from_secs(15);

/// Why a command failed, in words the popover can show as they are.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Failure {
    message: String,
    /// Whether turning on App Management for Offstage would fix it.
    needs_app_management: bool,
    /// Whether the app is open, and the user has yet to agree to quit it.
    needs_quit: bool,
}

impl<T: Into<String>> From<T> for Failure {
    fn from(message: T) -> Self {
        Self {
            message: message.into(),
            needs_app_management: false,
            needs_quit: false,
        }
    }
}

#[derive(Debug, Serialize)]
struct InstalledApp {
    name: String,
    path: PathBuf,
    bundle_id: Option<String>,
}

#[derive(Debug, Serialize)]
struct HiddenApp {
    name: String,
    path: PathBuf,
    bundle_id: Option<String>,
    original_path: PathBuf,
    /// The schedule that hid it and will bring it back, unless the user hid it.
    hidden_by_schedule: Option<String>,
    is_running: bool,
}

/// A schedule that is on, and what keeps it from hiding all of its apps.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct ActiveSchedule {
    id: String,
    /// Apps that are open. They are hidden once the user quits them.
    waiting_for: Vec<String>,
    problem: Option<Failure>,
    /// When this is over if it is only a preview, in milliseconds since 1970.
    preview_until: Option<i64>,
}

/// A schedule that is on for a moment, so that the user can see what it does.
#[derive(Clone, Debug)]
struct Preview {
    schedule: String,
    until: NaiveDateTime,
}

/// The apps that a schedule or the panic button wants hidden.
#[derive(Clone, Copy)]
struct Claim<'a> {
    id: &'a str,
    apps: &'a [PathBuf],
}

/// How far a claim has got.
#[derive(Debug, Default)]
struct Hiding {
    moved: bool,
    /// Apps that are open.
    waiting_for: Vec<String>,
    problem: Option<Failure>,
}

/// How busy the Mac is, for the decoy that shows it.
#[derive(Debug, Serialize)]
struct Stats {
    /// Out of 100.
    cpu: f32,
    /// The same, or `None` if macOS doesn't say.
    gpu: Option<f32>,
    /// In bytes.
    memory_used: u64,
    memory_total: u64,
}

/// What the manifest says about each hidden app, by name.
type Manifest = BTreeMap<String, Record>;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(from = "SavedRecord")]
struct Record {
    original_path: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    hidden_by_schedule: Option<String>,
}

/// Before there were schedules, the manifest had nothing but the path of each app.
#[derive(Deserialize)]
#[serde(untagged)]
enum SavedRecord {
    Path(PathBuf),
    Full {
        original_path: PathBuf,
        hidden_by_schedule: Option<String>,
    },
}

impl From<SavedRecord> for Record {
    fn from(saved: SavedRecord) -> Self {
        let (original_path, hidden_by_schedule) = match saved {
            SavedRecord::Path(path) => (path, None),
            SavedRecord::Full {
                original_path,
                hidden_by_schedule,
            } => (original_path, hidden_by_schedule),
        };
        Self {
            original_path,
            hidden_by_schedule,
        }
    }
}

/// Runs `lsregister` with these flags on an app bundle.
type Registrar = fn(&str, &[PathBuf]);
type Listener = Box<dyn Fn(&[Move]) + Send + Sync>;

/// An app on its way into the vault or out of it.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Move {
    name: String,
    /// Where it comes from.
    path: PathBuf,
    is_hiding: bool,
    step: Step,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Step {
    /// Others go first.
    Waiting,
    Quitting,
    /// Being taken out of Launch Services.
    Leaving,
    Moving,
    /// Being put right in Launch Services where it is now.
    Arriving,
}

/// Keeps an app on the list of moves until this is dropped, so that it leaves the list however the
/// move ends.
struct Moving<'a> {
    stage: &'a Stage,
    path: PathBuf,
}

impl Moving<'_> {
    fn reach(&self, step: Step) {
        self.stage.change_moves(|moves| {
            for one in moves.iter_mut().filter(|one| one.path == self.path) {
                one.step = step;
            }
        });
    }
}

impl Drop for Moving<'_> {
    fn drop(&mut self) {
        self.stage
            .change_moves(|moves| moves.retain(|one| one.path != self.path));
    }
}

/// The folders apps are hidden from, and the vault they are hidden in.
struct Stage {
    /// An app with no recorded origin is restored to the first of these.
    folders: Vec<PathBuf>,
    vault: PathBuf,
    /// Held while the vault and its manifest change, so they always change together.
    changing: Mutex<()>,
    /// The apps that are being moved. Never locked on the main thread.
    moves: Mutex<Vec<Move>>,
    /// Hears about every change to the moves.
    on_moves: OnceLock<Listener>,
    /// Hidden apps that already have a thread waiting for them to quit.
    watched: Mutex<HashSet<String>>,
    system: Mutex<System>,
    /// Never held while anything waits for the main thread, which takes it too.
    config: Mutex<Config>,
    active_schedules: Mutex<Vec<ActiveSchedule>>,
    preview: Mutex<Option<Preview>>,
    /// How the panic button's apps are doing, for as long as the panic lasts.
    panic: Mutex<Option<Hiding>>,
    /// The thread that looks at the schedules.
    scheduler: OnceLock<Thread>,
    lsregister: Registrar,
}

impl Stage {
    fn new(folders: Vec<PathBuf>, vault: PathBuf, lsregister: Registrar) -> Self {
        Self {
            config: Mutex::new(Config::load(&vault)),
            active_schedules: Mutex::default(),
            preview: Mutex::default(),
            panic: Mutex::default(),
            scheduler: OnceLock::new(),
            folders,
            vault,
            changing: Mutex::default(),
            moves: Mutex::default(),
            on_moves: OnceLock::new(),
            watched: Mutex::default(),
            system: Mutex::new(System::new().expect("macOS always has a process list")),
            lsregister,
        }
    }

    /// Third-party apps in the Applications folders.
    fn installed_apps(&self) -> Vec<InstalledApp> {
        let mut apps: Vec<_> = self
            .folders
            .iter()
            .flat_map(|folder| find_bundles(folder, 1))
            .map(|path| InstalledApp {
                name: name_of(&path),
                bundle_id: bundle_id(&path),
                path,
            })
            .filter(|app| {
                let id = app.bundle_id.as_deref().unwrap_or_default();
                id != OWN_BUNDLE_ID && !id.starts_with("com.apple.")
            })
            .collect();
        apps.sort_by_key(|app| app.name.to_lowercase());
        apps
    }

    fn hides(&self, id: &str) -> bool {
        find_bundles(&self.vault, 0)
            .iter()
            .any(|path| bundle_id(path).as_deref() == Some(id))
    }

    fn hidden_apps(&self) -> Vec<HiddenApp> {
        let manifest = self.manifest().unwrap_or_default();
        let running = self.running_executables();
        let mut apps: Vec<_> = find_bundles(&self.vault, 0)
            .into_iter()
            .map(|path| {
                let name = name_of(&path);
                HiddenApp {
                    is_running: running
                        .iter()
                        .any(|(_, exe)| is_main_executable(exe, &path)),
                    original_path: self.origin(&manifest, &name),
                    hidden_by_schedule: manifest
                        .get(&name)
                        .and_then(|record| record.hidden_by_schedule.clone()),
                    bundle_id: bundle_id(&path),
                    name,
                    path,
                }
            })
            .collect();
        apps.sort_by_key(|app| app.name.to_lowercase());
        apps
    }

    /// Moves an app into the vault and out of Launch Services.
    ///
    /// An open app has to quit first, and only does so if `may_quit` says the user agreed to it.
    /// `schedule` is the id of the schedule that asked for this, if one did.
    fn hide(&self, path: &Path, may_quit: bool, schedule: Option<&str>) -> Result<(), Failure> {
        // Looking the app up, rather than trusting the path, limits this to apps the list shows.
        let name = self
            .installed_apps()
            .into_iter()
            .find(|app| app.path == path)
            .map(|app| app.name)
            .ok_or("That app is no longer in your Applications folders.")?;
        let hidden = self.vault.join(format!("{name}.app"));
        let is_free = || {
            if hidden.exists() {
                return Err(Failure::from(format!(
                    "Another app named {name} is already offstage. Restore that one first."
                )));
            }
            Ok(())
        };
        is_free()?;
        // Checked first, so an app that can't be moved isn't quit for nothing.
        if belongs_to_someone_else(path) {
            return Err(not_yours(path));
        }
        // Kept until the end, so that the app stays on the list between quitting and moving.
        let mut _quitting = None;
        if self.is_running(path) {
            if !may_quit {
                return Err(Failure {
                    needs_quit: true,
                    ..format!("{name} is open.").into()
                });
            }
            _quitting = Some(self.start_move(path, true, Step::Quitting));
            self.quit_and_wait(path, &name)?;
        }

        let _changing = self.changing.lock().unwrap();
        // Again, because the user and a schedule may both have been about to hide it.
        is_free()?;
        let moving = self.start_move(path, true, Step::Leaving);
        fs::create_dir_all(&self.vault)
            .map_err(|error| format!("{} can't be created: {error}", self.vault.display()))?;
        let mut manifest = self.manifest()?;
        // Recorded before the move, so a crash in between can't lose track of where it came from.
        manifest.insert(
            name.clone(),
            Record {
                original_path: path.to_owned(),
                hidden_by_schedule: schedule.map(str::to_owned),
            },
        );
        self.save(&manifest)?;
        // Unregistered on both sides of the move. Doing it only afterwards leaves records behind,
        // for the old path and for helper apps inside the bundle.
        self.unregister(path);
        moving.reach(Step::Moving);
        if let Err(error) = fs::rename(path, &hidden) {
            self.register(path);
            manifest.remove(&name);
            self.save(&manifest)?;
            return Err(explain(error, path));
        }
        moving.reach(Step::Arriving);
        self.unregister(&hidden);
        Ok(())
    }

    /// Moves a hidden app back to where it came from and registers it again.
    ///
    /// `schedule` is the id of the schedule that asked for this, if one did. It only gets back what
    /// it hid itself.
    fn restore(&self, name: &str, schedule: Option<&str>) -> Result<(), Failure> {
        let app = self.hidden_app(name)?;
        if app.is_running {
            return Err(format!("{name} is open. Quit it first, then restore it.").into());
        }

        let _changing = self.changing.lock().unwrap();
        let mut manifest = self.manifest()?;
        let hidden_by = manifest
            .get(name)
            .and_then(|record| record.hidden_by_schedule.as_deref());
        if schedule.is_some() && hidden_by != schedule {
            return Err(format!("{name} was hidden by someone else.").into());
        }
        let original = self.origin(&manifest, name);
        let folder = original.parent().unwrap_or(&self.folders[0]);
        if original.exists() {
            return Err(format!(
                "An app named {name} is already in {}. Move or rename it, then try again.",
                folder.display()
            )
            .into());
        }
        let moving = self.start_move(&app.path, false, Step::Leaving);
        // Still registered if it only just quit and its watcher hasn't noticed yet.
        self.unregister(&app.path);
        moving.reach(Step::Moving);
        fs::create_dir_all(folder)
            .and_then(|()| fs::rename(&app.path, &original))
            .map_err(|error| explain(error, &app.path))?;
        moving.reach(Step::Arriving);
        self.register(&original);
        manifest.remove(name);
        self.save(&manifest)
    }

    /// Hides the apps of the schedules that are on, brings back those of schedules that no longer
    /// are, and does the same for the mask and Decoy Mode. Returns whether anything changed, and
    /// whether the mask or Decoy Mode did.
    ///
    /// This goes by how things are now rather than by when a schedule starts or ends. So it catches
    /// up by itself after Offstage was closed, the Mac slept, or a schedule was edited or deleted.
    /// Previews and the panic button work the same way.
    fn follow_schedules(&self, now: NaiveDateTime) -> (bool, bool) {
        let were_on = self.active_schedules.lock().unwrap().clone();
        let preview = {
            let mut preview = self.preview.lock().unwrap();
            preview.take_if(|preview| is_over(preview.until, PREVIEW, now));
            preview.clone()
        };
        let (schedules_on, panic_apps, settings_changed) = {
            let mut config = self.config.lock().unwrap();
            let mut schedules_on = config.schedules.clone();
            schedules_on.retain(|schedule| schedule.is_on(now));
            let has_begun = |on: &&Schedule| !were_on.iter().any(|was| was.id == on.id);
            let begun: Vec<_> = schedules_on.iter().filter(has_begun).collect();
            let has_new = !begun.is_empty();
            config.note_begun(&begun);
            if let Some(preview) = &preview {
                // Ahead of the others, because the first one gets the mask that it wants.
                schedules_on.retain(|schedule| schedule.id != preview.schedule);
                let schedule = config
                    .schedules
                    .iter()
                    .find(|one| one.id == preview.schedule);
                schedules_on.splice(0..0, schedule.cloned());
            }
            let changed = config.follow(&schedules_on, now);
            // One that has begun may now be the one used last.
            if changed || has_new {
                if let Err(problem) = config.save(&self.vault) {
                    eprintln!("{problem}");
                }
            }
            let panic_apps = config.panicking.map(|_| config.panic_button.apps.clone());
            (schedules_on, panic_apps, changed)
        };

        let panic = panic_apps
            .as_deref()
            .map(|apps| Claim { id: PANIC_ID, apps });
        let of_schedule = |schedule: &'_ Schedule| -> (String, Vec<PathBuf>) {
            (schedule.id.clone(), schedule.apps.clone())
        };
        let wanted: Vec<_> = schedules_on.iter().map(of_schedule).collect();
        let schedules = wanted.iter().map(|(id, apps)| Claim { id, apps });
        // An app that both want belongs to the panic, which has no end of its own.
        let claims: Vec<_> = panic.into_iter().chain(schedules.clone()).collect();

        let mut moved = self.bring_back(&claims);
        let panic = panic.map(|panic| self.hide_for(panic));
        moved |= panic.as_ref().is_some_and(|panic| panic.moved);
        *self.panic.lock().unwrap() = panic;

        let mut active = Vec::new();
        for claim in schedules {
            let hiding = self.hide_for(claim);
            moved |= hiding.moved;
            let preview = preview
                .as_ref()
                .filter(|preview| preview.schedule == claim.id);
            active.push(ActiveSchedule {
                id: claim.id.to_owned(),
                waiting_for: hiding.waiting_for,
                problem: hiding.problem,
                preview_until: preview.and_then(|preview| {
                    let until = preview.until.and_local_timezone(Local).earliest()?;
                    Some(until.timestamp_millis())
                }),
            });
        }

        let mut last = self.active_schedules.lock().unwrap();
        let changed = moved || settings_changed || *last != active;
        *last = active;
        (changed, settings_changed)
    }

    /// Hides the apps of a claim, apart from those that are open.
    fn hide_for(&self, claim: Claim) -> Hiding {
        let mut hiding = Hiding::default();
        // The rest are hidden already, or not on this Mac any more.
        let visible: Vec<_> = claim.apps.iter().filter(|path| path.exists()).collect();
        let _line = self.line_up(visible.iter().copied().cloned(), true);
        for path in visible {
            match self.hide(path, false, Some(claim.id)) {
                Ok(()) => hiding.moved = true,
                Err(failure) if failure.needs_quit => hiding.waiting_for.push(name_of(path)),
                Err(failure) => hiding.problem = hiding.problem.or(Some(failure)),
            }
        }
        hiding
    }

    /// Restores every app that nothing claims any more. One that is open stays until the user has
    /// quit it. Returns whether any app moved.
    fn bring_back(&self, claims: &[Claim]) -> bool {
        let mut moved = false;
        let mut unclaimed = Vec::new();
        for (name, record) in self.manifest().unwrap_or_default() {
            let Some(id) = record.hidden_by_schedule else {
                continue;
            };
            let mut takers = claims
                .iter()
                .filter(|claim| claim.apps.contains(&record.original_path));
            if takers.clone().any(|claim| claim.id == id) {
                continue;
            }
            match takers.next() {
                Some(taker) => moved |= self.hand_over(&name, &id, taker.id).is_ok(),
                None => unclaimed.push((name, id)),
            }
        }
        let bundles = unclaimed
            .iter()
            .map(|(name, _)| self.vault.join(format!("{name}.app")));
        let _line = self.line_up(bundles.filter(|bundle| bundle.exists()), false);
        for (name, id) in &unclaimed {
            // What goes wrong here is tried again next time. Until then the app is still listed, and
            // restoring it from there says what the trouble is.
            moved |= self.restore(name, Some(id)).is_ok();
        }
        moved
    }

    /// Puts apps that are about to move on the list together, so that they fill one loading bar
    /// between them. Those that are open are left out, because they stay where they are.
    fn line_up(&self, bundles: impl Iterator<Item = PathBuf>, is_hiding: bool) -> Vec<Moving<'_>> {
        bundles
            .filter(|bundle| !self.is_running(bundle))
            .map(|bundle| self.start_move(&bundle, is_hiding, Step::Waiting))
            .collect()
    }

    /// Puts an app on the list of moves, in place of what the list says about it now.
    fn start_move(&self, bundle: &Path, is_hiding: bool, step: Step) -> Moving<'_> {
        self.change_moves(|moves| {
            moves.retain(|one| one.path != bundle);
            moves.push(Move {
                name: name_of(bundle),
                path: bundle.to_owned(),
                is_hiding,
                step,
            });
        });
        Moving {
            stage: self,
            path: bundle.to_owned(),
        }
    }

    fn change_moves(&self, change: impl FnOnce(&mut Vec<Move>)) {
        let mut moves = self.moves.lock().unwrap();
        let before = moves.clone();
        change(&mut moves);
        // Still locked, so that nobody hears about the changes in the wrong order.
        if let Some(tell) = self.on_moves.get().filter(|_| *moves != before) {
            tell(&moves);
        }
    }

    /// Gets apps out of sight at once, and asks them to quit so that they can be hidden for good. One
    /// that wants to save something first is kept out of sight while it waits for an answer.
    fn vanish(&self, apps: &[PathBuf]) {
        // One that is offstage already may have been opened there.
        let offstage = apps
            .iter()
            .filter_map(|app| Some(self.vault.join(app.file_name()?)));
        let bundles: Vec<_> = apps.iter().cloned().chain(offstage).collect();
        let open = || -> Vec<_> {
            let running = self.running_executables();
            let is_wanted =
                |exe: &Path| bundles.iter().any(|bundle| is_main_executable(exe, bundle));
            let wanted = running.into_iter().filter(|(_, exe)| is_wanted(exe));
            wanted.map(|(pid, _)| pid).collect()
        };
        let hide = |pid: &libc::pid_t| {
            NSRunningApplication::runningApplicationWithProcessIdentifier(*pid)
                .filter(|app| !app.isHidden())
                .map(|app| app.hide())
        };
        // All of them disappear before the first one is asked to quit.
        let found = open();
        for pid in &found {
            hide(pid);
        }
        for pid in found {
            ask_to_quit(pid);
        }
        let asked = Instant::now();
        while asked.elapsed() < SLOW_QUIT {
            thread::sleep(Duration::from_millis(250));
            let left = open();
            if left.is_empty() {
                break;
            }
            for pid in &left {
                hide(pid);
            }
        }
    }

    /// How long the schedules can be left alone, unless something changes.
    fn next_check(&self, now: NaiveDateTime) -> Duration {
        let (decoy_until, is_locked) = {
            let config = self.config.lock().unwrap();
            (config.decoy_until, config.is_locked(now))
        };
        let preview_until = self.preview.lock().unwrap().as_ref().map(|it| it.until);
        let until = |end: NaiveDateTime| (end - now).to_std().unwrap_or_default();
        let is_panic_waiting = {
            let panic = self.panic.lock().unwrap();
            panic.as_ref().is_some_and(|it| !it.waiting_for.is_empty())
        };
        // The longer an app has taken to quit, the less likely it is to do so any moment.
        let panic_check = if is_locked { PANIC_CHECK } else { POLL };
        [
            decoy_until.map(until),
            preview_until.map(until),
            is_panic_waiting.then_some(panic_check),
        ]
        .into_iter()
        .flatten()
        .fold(SCHEDULE_CHECK, Duration::min)
    }

    /// Leaves an app hidden for another schedule.
    fn hand_over(&self, name: &str, from: &str, to: &str) -> Result<(), Failure> {
        let _changing = self.changing.lock().unwrap();
        let mut manifest = self.manifest()?;
        if let Some(record) = manifest.get_mut(name) {
            if record.hidden_by_schedule.as_deref() == Some(from) {
                record.hidden_by_schedule = Some(to.to_owned());
            }
        }
        self.save(&manifest)
    }

    fn register(&self, bundle: &Path) {
        (self.lsregister)("-f", &[bundle.to_owned()]);
    }

    /// The helper apps inside the bundle are registered in their own right, so they are named too.
    /// `-R` would find them as well, but it looks every single file up, which takes many seconds for
    /// a large app.
    fn unregister(&self, bundle: &Path) {
        (self.lsregister)("-u", &bundles_within(bundle));
    }

    fn hidden_app(&self, name: &str) -> Result<HiddenApp, Failure> {
        self.hidden_apps()
            .into_iter()
            .find(|app| app.name == name)
            .ok_or_else(|| format!("{name} is not offstage any more.").into())
    }

    /// Every process this user can see, with the path of its executable.
    fn running_executables(&self) -> Vec<(libc::pid_t, PathBuf)> {
        let mut system = self.system.lock().unwrap();
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
        );
        system
            .processes()
            .values()
            .filter_map(|process| {
                Some((
                    process.pid().as_u32() as libc::pid_t,
                    process.exe()?.to_owned(),
                ))
            })
            .collect()
    }

    fn is_running(&self, bundle: &Path) -> bool {
        self.running_executables()
            .iter()
            .any(|(_, exe)| is_main_executable(exe, bundle))
    }

    /// Asks an app to quit, and waits for it.
    fn quit_and_wait(&self, bundle: &Path, name: &str) -> Result<(), Failure> {
        for (pid, exe) in self.running_executables() {
            if !is_main_executable(&exe, bundle) {
                continue;
            }
            ask_to_quit(pid);
        }
        let asked = Instant::now();
        while self.is_running(bundle) {
            if asked.elapsed() > SLOW_QUIT {
                return Err(format!(
                    "{name} is still open. It may be asking you to save. Close it, then hide it again."
                )
                .into());
            }
            thread::sleep(Duration::from_millis(250));
        }
        Ok(())
    }

    fn origin(&self, manifest: &Manifest, name: &str) -> PathBuf {
        manifest
            .get(name)
            .map(|record| record.original_path.clone())
            .unwrap_or_else(|| self.folders[0].join(format!("{name}.app")))
    }

    fn manifest(&self) -> Result<Manifest, Failure> {
        let path = self.vault.join(MANIFEST);
        match fs::read(&path) {
            Ok(json) => serde_json::from_slice(&json).map_err(|error| {
                format!(
                    "{} is damaged ({error}). Fix or delete it, then try again.",
                    path.display()
                )
                .into()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Manifest::new()),
            Err(error) => Err(format!("{} can't be read: {error}", path.display()).into()),
        }
    }

    /// Replaces the manifest in one step, so a crash can't leave half of one.
    fn save(&self, manifest: &Manifest) -> Result<(), Failure> {
        let path = self.vault.join(MANIFEST);
        let draft = path.with_extension("json.new");
        serde_json::to_vec_pretty(manifest)
            .map_err(io::Error::from)
            .and_then(|json| fs::write(&draft, json))
            .and_then(|()| fs::rename(&draft, &path))
            .map_err(|error| format!("{} can't be saved: {error}", path.display()).into())
    }
}

/// Asks an app to quit the way the Dock does, so it can still offer to save.
///
/// Unlike telling it to quit through `osascript`, this needs no Automation permission per app.
fn ask_to_quit(pid: libc::pid_t) {
    match NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
        Some(app) => {
            app.terminate();
        }
        // Not a Mac app as such, so there is no one to ask but the process.
        // SAFETY: sending a signal touches no memory of ours.
        None => unsafe {
            libc::kill(pid, libc::SIGTERM);
        },
    }
}

/// App bundles in `folder`, and in its subfolders down to `depth` levels.
///
/// Symlinks are skipped. That covers Safari, whose entry in `/Applications` links into `/System`.
fn find_bundles(folder: &Path, depth: usize) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| !entry.file_name().as_bytes().starts_with(b"."))
        .flat_map(|entry| match entry.path() {
            path if path.extension() == Some(OsStr::new("app")) => vec![path],
            path if depth > 0 => find_bundles(&path, depth - 1),
            _ => Vec::new(),
        })
        .collect()
}

/// A bundle and every bundle inside it, of any kind.
fn bundles_within(bundle: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![bundle.to_owned()];
    while let Some(folder) = folders.pop() {
        let entries = fs::read_dir(&folder).into_iter().flatten().flatten();
        // Symlinks lead to folders that are looked at anyway, or out of the bundle.
        let subfolders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
        folders.extend(subfolders.map(|entry| entry.path()));
        // Apps made for the iPhone have it at the top. In the rest it is in Contents, which isn't a
        // bundle itself.
        let is_flat = folder.join("Info.plist").exists() && !folder.ends_with("Contents");
        if folder == bundle || is_flat || folder.join("Contents/Info.plist").exists() {
            found.push(folder);
        }
    }
    found
}

fn name_of(bundle: &Path) -> String {
    bundle
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn bundle_id(bundle: &Path) -> Option<String> {
    let info = plist::Value::from_file(bundle.join("Contents/Info.plist")).ok()?;
    Some(
        info.as_dictionary()?
            .get("CFBundleIdentifier")?
            .as_string()?
            .to_owned(),
    )
}

/// Whether another account owns the app and hasn't opened it up to anyone else.
fn belongs_to_someone_else(bundle: &Path) -> bool {
    // SAFETY: `getuid` takes nothing and cannot fail.
    let me = unsafe { libc::getuid() };
    fs::metadata(bundle).is_ok_and(|info| info.uid() != me && info.mode() & 0o022 == 0)
}

/// Turns a refused move into something the user can act on.
///
/// The two kinds of "no" have different cures, so they are told apart by error code: macOS's app
/// protection answers EPERM, and plain file ownership answers EACCES.
fn explain(error: io::Error, bundle: &Path) -> Failure {
    let name = name_of(bundle);
    match error.raw_os_error() {
        Some(libc::EPERM) => Failure {
            needs_app_management: true,
            ..format!(
                "macOS blocked the move. Turn on Offstage under App Management, then try {name} again."
            )
            .into()
        },
        Some(libc::EACCES) => not_yours(bundle),
        Some(libc::EXDEV) => {
            format!("{name} is on a different disk from your home folder, so it can't be moved.")
                .into()
        }
        _ => format!("{name} couldn't be moved: {error}").into(),
    }
}

/// Moving a folder rewrites its `..` entry, so macOS wants write access to the bundle itself and
/// not only to the folder around it. App Management makes no difference to that.
fn not_yours(bundle: &Path) -> Failure {
    let quoted = bundle.display().to_string().replace('\'', r"'\''");
    format!(
        "{} belongs to another account, as apps from the App Store and installers often do. To \
         make it yours, run this in Terminal, then try again: sudo chown $USER '{quoted}'",
        name_of(bundle)
    )
    .into()
}

/// Whether `exe` is the app itself rather than a helper elsewhere in the bundle. Some helpers
/// outlive their app, which would otherwise look open forever.
fn is_main_executable(exe: &Path, bundle: &Path) -> bool {
    if let Ok(inside) = exe.strip_prefix(bundle) {
        return inside.starts_with("Contents/MacOS");
    }
    // Gatekeeper may run a downloaded app from a random read-only path that keeps the bundle's
    // name: /private/var/folders/../AppTranslocation/<uuid>/d/Name.app/Contents/MacOS/Name
    let translocated: PathBuf = exe
        .iter()
        .skip_while(|part| *part != "AppTranslocation")
        .skip(3)
        .collect();
    bundle
        .file_name()
        .is_some_and(|name| translocated.starts_with(Path::new(name).join("Contents/MacOS")))
}

/// Best effort: `lsregister` reports failure even after doing what was asked.
fn lsregister(flag: &str, bundles: &[PathBuf]) {
    let _ = Command::new(LSREGISTER).arg(flag).args(bundles).output();
}

fn open(target: impl AsRef<OsStr>) -> Result<(), String> {
    let output = Command::new("/usr/bin/open")
        .arg(target)
        .output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

/// Waits in the background for a hidden app to quit, then unregisters it again, because launching
/// it put it back into Launch Services. Does nothing if the app is already being watched.
fn unregister_after_quit(app: &AppHandle, name: &str) {
    if !app
        .state::<Stage>()
        .watched
        .lock()
        .unwrap()
        .insert(name.to_owned())
    {
        return;
    }
    let (app, name) = (app.clone(), name.to_owned());
    thread::spawn(move || {
        let stage = app.state::<Stage>();
        let bundle = stage.vault.join(format!("{name}.app"));
        let launched = Instant::now();
        let mut opened = false;
        loop {
            thread::sleep(POLL);
            let running = stage.is_running(&bundle);
            if running && !opened {
                opened = true;
                let _ = app.emit(APPS_CHANGED, ());
            }
            if !running && (opened || launched.elapsed() > SLOW_LAUNCH) {
                break;
            }
        }
        stage.watched.lock().unwrap().remove(&name);
        if bundle.exists() {
            stage.unregister(&bundle);
        }
        let _ = app.emit(APPS_CHANGED, ());
    });
}

/// Catches up with apps that were launched or quit while Offstage wasn't running.
fn catch_up(app: &AppHandle) {
    let stage = app.state::<Stage>();
    for hidden in stage.hidden_apps() {
        if hidden.is_running {
            unregister_after_quit(app, &hidden.name);
        } else {
            stage.unregister(&hidden.path);
        }
    }
}

/// Looks at the schedules for as long as Offstage runs.
fn run_schedules(app: &AppHandle) {
    let stage = app.state::<Stage>();
    loop {
        let (changed, settings_changed) = stage.follow_schedules(Local::now().naive_local());
        if settings_changed {
            let mask = stage.config.lock().unwrap().mask();
            if let Err(error) = set_tray_mask(app.clone(), mask) {
                eprintln!("the menu bar icon could not change: {error}");
            }
        }
        if changed {
            let _ = app.emit(SCHEDULES_CHANGED, ());
        }
        // `wake_scheduler` cuts this short.
        thread::park_timeout(stage.next_check(Local::now().naive_local()));
    }
}

/// Has the schedules looked at straight away.
fn wake_scheduler(stage: &Stage) {
    if let Some(scheduler) = stage.scheduler.get() {
        scheduler.unpark();
    }
}

/// Has the schedules looked at as soon as the Mac wakes, since one may have started or ended while
/// it slept.
fn check_on_wake(app: &AppHandle) {
    let app = app.clone();
    let on_wake = RcBlock::new(move |_: NonNull<NSNotification>| {
        wake_scheduler(&app.state::<Stage>());
    });
    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: the block may run on any thread. The center keeps it for as long as Offstage runs.
    unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceDidWakeNotification),
            None,
            None,
            &on_wake,
        );
    }
}

#[tauri::command(async)]
fn list_installed_apps(stage: State<Stage>) -> Vec<InstalledApp> {
    stage.installed_apps()
}

#[tauri::command(async)]
fn list_hidden_apps(app: AppHandle, stage: State<Stage>) -> Vec<HiddenApp> {
    let apps = stage.hidden_apps();
    // A hidden app can also be opened by something else, such as a login item.
    for hidden in apps.iter().filter(|hidden| hidden.is_running) {
        unregister_after_quit(&app, &hidden.name);
    }
    apps
}

#[tauri::command(async)]
fn hide_app(stage: State<Stage>, app_path: PathBuf, may_quit: bool) -> Result<(), Failure> {
    stage.hide(&app_path, may_quit, None)
}

#[tauri::command(async)]
fn launch_hidden_app(app: AppHandle, stage: State<Stage>, app_name: String) -> Result<(), Failure> {
    let hidden = stage.hidden_app(&app_name)?;
    let is_moving = |one: &Move| one.path == hidden.path;
    if stage.moves.lock().unwrap().iter().any(is_moving) {
        return Err(format!("{app_name} is being moved. Open it once that is done.").into());
    }
    open(&hidden.path).map_err(|error| format!("{app_name} couldn't be opened: {error}"))?;
    unregister_after_quit(&app, &app_name);
    Ok(())
}

#[tauri::command(async)]
fn restore_app(stage: State<Stage>, app_name: String) -> Result<(), Failure> {
    stage.restore(&app_name, None)
}

/// Tells the popover about the moves once more, because it can't have heard of any that began before
/// it was listening.
#[tauri::command(async)]
fn repeat_moves(stage: State<Stage>) {
    // Not returned, because an answer could arrive after news that is newer.
    let moves = stage.moves.lock().unwrap();
    if let Some(tell) = stage.on_moves.get() {
        tell(&moves);
    }
}

#[tauri::command(async)]
fn open_app_management_settings() -> Result<(), Failure> {
    Ok(open(APP_MANAGEMENT_SETTINGS)?)
}

#[tauri::command(async)]
fn get_stats(stage: State<Stage>) -> Stats {
    // The CPU's use is what it did between two looks at it.
    stage.system.lock().unwrap().refresh_cpu_usage();
    thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL);
    let mut system = stage.system.lock().unwrap();
    system.refresh_cpu_usage();
    system.refresh_memory();
    Stats {
        cpu: system.global_cpu_usage(),
        gpu: gpu::usage(),
        memory_used: system.used_memory(),
        memory_total: system.total_memory(),
    }
}

/// Whether Vorssaint keeps the Mac awake, or `None` if this Mac doesn't have it.
#[tauri::command(async)]
fn get_keep_awake(stage: State<Stage>) -> Option<KeepAwake> {
    let found = awake::vorssaint()?;
    (found != KeepAwake::default() || awake::has_vorssaint() || stage.hides(awake::VORSSAINT))
        .then_some(found)
}

#[tauri::command]
fn get_config(stage: State<Stage>) -> Config {
    stage.config.lock().unwrap().clone()
}

/// Not `async`, so that saves finish in the order they were asked for.
#[tauri::command]
fn save_config(stage: State<Stage>, changes: Changes) -> Result<(), Failure> {
    let has_schedules = changes.schedules.is_some();
    if let Some(new) = &changes.panic_button {
        let config = stage.config.lock().unwrap().clone();
        if new.shortcut.keys == config.unlock_shortcut {
            return Err("That is the unlock shortcut. The panic button needs its own.".into());
        }
        if new.enabled {
            listen_for_panic(new)?;
        } else {
            if new.shortcut != config.panic_button.shortcut {
                hotkey::try_out(&new.shortcut, main_thread()?)?;
            }
            hotkey::listen_for(None, main_thread()?)?;
        }
    }
    let saved = {
        let mut config = stage.config.lock().unwrap();
        config.apply(changes);
        config.save(&stage.vault)
    };
    if has_schedules {
        wake_scheduler(&stage);
    }
    Ok(saved?)
}

fn main_thread() -> Result<MainThreadMarker, Failure> {
    MainThreadMarker::new().ok_or_else(|| "Shortcuts belong to the main thread.".into())
}

/// Has the panic button's shortcut do its work, or nothing if the button is off.
fn listen_for_panic(button: &PanicButton) -> Result<(), Failure> {
    let shortcut = button.enabled.then_some(&button.shortcut);
    Ok(hotkey::listen_for(shortcut, main_thread()?)?)
}

/// What keeps the panic button from working, if anything. Its shortcut may have been free when it was
/// chosen, and taken since.
#[tauri::command]
fn get_panic_problem(stage: State<Stage>, paused: State<PanicPaused>) -> Option<Failure> {
    if paused.0.load(Ordering::Relaxed) {
        return None;
    }
    let button = stage.config.lock().unwrap().panic_button.clone();
    listen_for_panic(&button).err()
}

/// Has the panic shortcut do nothing while the user records a new one, which may be the same.
#[tauri::command]
fn pause_panic_button(
    stage: State<Stage>,
    paused: State<PanicPaused>,
    is_paused: bool,
) -> Result<(), Failure> {
    paused.0.store(is_paused, Ordering::Relaxed);
    if is_paused {
        return Ok(hotkey::listen_for(None, main_thread()?)?);
    }
    let button = stage.config.lock().unwrap().panic_button.clone();
    listen_for_panic(&button)
}

/// Gets everything that should be out of sight out of sight, starting with the popover.
fn panic(app: &AppHandle) {
    let stage = app.state::<Stage>();
    let (config, saved) = {
        let mut config = stage.config.lock().unwrap();
        if !config.start_panic(Local::now().naive_local()) {
            return;
        }
        (config.clone(), config.save(&stage.vault))
    };
    if let Err(problem) = saved {
        eprintln!("{problem}");
    }
    let was_open = app
        .get_webview_window(POPOVER)
        .is_some_and(|popover| popover.is_visible().unwrap_or(false) && popover.hide().is_ok());
    // The settings come along, so that the popover can't open again before it knows them.
    let _ = app.emit(PANIC, &config);
    if let Err(error) = set_tray_mask(app.clone(), config.mask()) {
        eprintln!("the menu bar icon could not change: {error}");
    }
    if was_open {
        // Hands focus back to the app the user was in.
        let _ = app.hide();
    }
    let app = app.clone();
    thread::spawn(move || {
        let stage = app.state::<Stage>();
        wake_scheduler(&stage);
        stage.vanish(&config.panic_button.apps);
        wake_scheduler(&stage);
    });
}

/// What the user comes back to after a panic.
#[derive(Debug, Serialize)]
struct AfterPanic {
    config: Config,
    problem: Option<Failure>,
}

/// Ends the panic, unless it is too early or this isn't a way out. The panic button's apps come back,
/// and so do the mask and Decoy Mode from before.
#[tauri::command]
fn end_panic(
    app: AppHandle,
    stage: State<Stage>,
    by_triple_click: bool,
) -> Result<Option<AfterPanic>, Failure> {
    let config = {
        let mut config = stage.config.lock().unwrap();
        if !config.end_panic(by_triple_click, Local::now().naive_local()) {
            return Ok(None);
        }
        if let Err(problem) = config.save(&stage.vault) {
            eprintln!("{problem}");
        }
        config.clone()
    };
    set_tray_mask(app, config.mask()).map_err(|error| error.to_string())?;
    let hiding = stage.panic.lock().unwrap().take().unwrap_or_default();
    wake_scheduler(&stage);
    let stayed = hiding.waiting_for.first().map(|name| {
        format!("{name} didn't quit, so the panic button only got its windows out of sight.").into()
    });
    Ok(Some(AfterPanic {
        config,
        problem: hiding.problem.or(stayed),
    }))
}

/// Has a schedule be on for half a minute, or ends that early if there is none given.
#[tauri::command]
fn preview_schedule(stage: State<Stage>, id: Option<String>) {
    *stage.preview.lock().unwrap() = id.map(|schedule| Preview {
        schedule,
        until: Local::now().naive_local() + PREVIEW,
    });
    wake_scheduler(&stage);
}

/// The schedules that are on, as of the last look at them.
#[tauri::command]
fn get_active_schedules(stage: State<Stage>) -> Vec<ActiveSchedule> {
    stage.active_schedules.lock().unwrap().clone()
}

/// Changes the menu bar icon and the name it shows when pointed at.
#[tauri::command]
fn set_tray_mask(app: AppHandle, preset: Mask) -> tauri::Result<()> {
    let Some(tray) = app.tray_by_id(TRAY) else {
        return Ok(());
    };
    let (icon, tooltip) = match preset {
        Mask::Default => (include_image!("icons/masks/default.png"), "Offstage"),
        Mask::Display => (include_image!("icons/masks/display.png"), "Display Utility"),
        Mask::Awake => (include_image!("icons/masks/awake.png"), "Awake"),
        Mask::Clip => (include_image!("icons/masks/clip.png"), "Clip"),
        Mask::Stats => (include_image!("icons/masks/stats.png"), "Stats"),
        Mask::Ghost => (include_image!("icons/masks/ghost.png"), ""),
    };
    // A template takes its colour from the menu bar. Unlike `set_icon`, this keeps it one.
    tray.set_icon_templated(Some(icon))?;
    tray.set_tooltip(Some(tooltip).filter(|name| !name.is_empty()))
}

/// The menu that a right-click on the menu bar icon opens, with things as they are now.
fn make_menu(app: &AppHandle, schedule: Option<&Schedule>) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str, name: &str, works| MenuItem::with_id(app, id, name, works, None::<&str>);
    let switch = match schedule {
        Some(schedule) => {
            let change = if schedule.enabled { "Off" } else { "On" };
            let name = format!("Turn {change} Schedule {}", schedule.times());
            item(&format!("{SWITCH_SCHEDULE}{}", schedule.id), &name, true)?
        }
        None => item(SWITCH_SCHEDULE, "No Schedules", false)?,
    };
    Menu::with_items(
        app,
        &[
            &switch,
            &item(DECOY_BREAK, "Enter Decoy Mode for 5 Minutes", true)?,
            &PredefinedMenuItem::separator(app)?,
            &item(QUIT, "Quit Offstage", true)?,
        ],
    )
}

fn choose_from_menu(app: &AppHandle, event: MenuEvent) {
    let chosen = event.id().as_ref();
    if chosen == QUIT {
        return app.exit(0);
    }
    let stage = app.state::<Stage>();
    let saved = {
        let mut config = stage.config.lock().unwrap();
        if let Some(id) = chosen.strip_prefix(SWITCH_SCHEDULE) {
            config.switch_schedule(id);
        } else if chosen == DECOY_BREAK {
            config.take_decoy_break(Local::now().naive_local());
        } else {
            return;
        }
        config.save(&stage.vault)
    };
    if let Err(problem) = saved {
        eprintln!("{problem}");
    }
    wake_scheduler(&stage);
    // The scheduler says so itself only if this moves an app or changes a setting.
    let _ = app.emit(SCHEDULES_CHANGED, ());
}

/// Gives the popover's glass a theme of its own, or macOS's if it is on auto. The page inside sees
/// it as the theme of the whole Mac.
#[tauri::command]
fn set_theme(popover: WebviewWindow, theme: Theme) -> tauri::Result<()> {
    // SAFETY: AppKit sets these names before any of our code runs, and never changes them.
    let name = match theme {
        Theme::Auto => None,
        Theme::Light => Some(unsafe { NSAppearanceNameAqua }),
        Theme::Dark => Some(unsafe { NSAppearanceNameDarkAqua }),
    };
    let appearance = name.and_then(NSAppearance::appearanceNamed);
    native_window(&popover)?.setAppearance(appearance.as_deref());
    Ok(())
}

/// Makes the popover unseen until `reveal`, which gives the page time to draw something else.
#[tauri::command]
fn conceal(popover: WebviewWindow) -> tauri::Result<()> {
    let window = native_window(&popover)?;
    stop_spring();
    window.setAlphaValue(0.0);
    Ok(())
}

/// Shows the popover, once the page has drawn what belongs in it.
#[tauri::command]
fn reveal(popover: WebviewWindow) -> tauri::Result<()> {
    if popover.is_visible()? {
        spring_open(native_window(&popover)?);
    }
    Ok(())
}

#[tauri::command]
fn close_popover(app: AppHandle) -> tauri::Result<()> {
    if let Some(popover) = app.get_webview_window(POPOVER) {
        popover.hide()?;
    }
    // Hands focus back to the app the user was in.
    app.hide()
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

/// Whether the panic shortcut is off because the user is recording one.
#[derive(Default)]
struct PanicPaused(AtomicBool);

/// When the popover last closed because it lost focus.
#[derive(Default)]
struct LostFocus(Mutex<Option<Instant>>);

fn native_window(popover: &WebviewWindow) -> tauri::Result<Retained<NSWindow>> {
    // SAFETY: this points to Tauri's own window, which stays open until the app quits.
    Ok(unsafe { &*popover.ns_window()?.cast::<NSWindow>() }.retain())
}

/// Backs the popover with glass that can be cut to any shape.
///
/// `windowEffects` in tauri.conf.json makes glass too, but can only round its corners off. For the
/// window's shadow to follow its shape, the glass has to be the content view, with the page inside.
fn cut_glass(popover: &WebviewWindow) -> tauri::Result<()> {
    let main_thread = MainThreadMarker::new().expect("windows are set up on the main thread");
    let window = native_window(popover)?;
    let page = window.contentView().expect("Tauri has put the page here");
    let web_view = page.subviews().firstObject();

    let glass = NSVisualEffectView::new(main_thread);
    glass.setMaterial(NSVisualEffectMaterial::Popover);
    glass.setState(NSVisualEffectState::Active);
    glass.setMaskImage(Some(&ticket_shape()));
    window.setContentView(Some(&glass));
    page.setFrame(glass.bounds());
    page.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    glass.addSubview(&page);
    // `spring_open` takes care of the movement.
    window.setAnimationBehavior(NSWindowAnimationBehavior::None);
    // Taking the page out of the window took the keyboard away from it.
    window.makeFirstResponder(web_view.as_deref().map(|view| view.as_ref()));
    Ok(())
}

/// A square with a bite out of each corner, whose middle stretches to any size.
fn ticket_shape() -> Retained<NSImage> {
    let side = 2.0 * BITE + 1.0;
    let draw = RcBlock::new(move |square: NSRect| {
        NSColor::blackColor().setFill();
        NSRectFill(square);
        if let Some(context) = NSGraphicsContext::currentContext() {
            context.setCompositingOperation(NSCompositingOperation::Clear);
        }
        for (x, y) in [(0.0, 0.0), (side, 0.0), (0.0, side), (side, side)] {
            let bite = NSRect::new(
                NSPoint::new(x - BITE, y - BITE),
                NSSize::new(2.0 * BITE, 2.0 * BITE),
            );
            NSBezierPath::bezierPathWithOvalInRect(bite).fill();
        }
        Bool::YES
    });
    let shape =
        NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(side, side), false, &draw);
    shape.setCapInsets(NSEdgeInsets {
        top: BITE,
        left: BITE,
        bottom: BITE,
        right: BITE,
    });
    // AppKit refuses a mask that doesn't stretch. objc2-app-kit 0.3.2 has the values for stretch and
    // tile the wrong way round, so this one comes from Apple's NSImage.h.
    let stretch = if cfg!(target_arch = "x86_64") { 0 } else { 1 };
    shape.setResizingMode(NSImageResizingMode(stretch));
    shape
}

/// Scales the whole popover, glass and shadow included, around the middle of its top edge.
///
/// AppKit has no public way to do this. If a later macOS drops these functions, the popover still
/// opens, only without the scaling.
fn set_scale(window: &NSWindow, across: f64, down: f64) {
    type MainConnection = unsafe extern "C" fn() -> i32;
    type SetWindowTransform = unsafe extern "C" fn(i32, i32, CGAffineTransform) -> i32;
    // SAFETY: this only looks a name up.
    let find = |name: &CStr| unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    let connection = find(c"CGSMainConnectionID");
    let set_transform = find(c"CGSSetWindowTransform");
    let Some(main_screen) = NSScreen::screens(window.mtm()).firstObject() else {
        return;
    };
    if connection.is_null() || set_transform.is_null() {
        return;
    }

    let frame = window.frame();
    let top = main_screen.frame().size.height - frame.max().y;
    // This maps the screen to the window, not the window to the screen, so the scale is inverted.
    let transform = CGAffineTransform {
        a: 1.0 / across,
        b: 0.0,
        c: 0.0,
        d: 1.0 / down,
        tx: frame.size.width / 2.0 - frame.mid().x / across,
        ty: -top / down,
    };
    // SAFETY: both functions were found, and these are their signatures.
    unsafe {
        let connection: MainConnection = std::mem::transmute(connection);
        let set_transform: SetWindowTransform = std::mem::transmute(set_transform);
        set_transform(connection(), window.windowNumber() as i32, transform);
    }
}

/// How far a spring has moved from 0 to 1. It overshoots, and less so the higher `damping` is.
fn spring(seconds: f64, speed: f64, damping: f64) -> f64 {
    let swing = speed * (1.0 - damping * damping).sqrt();
    let (sin, cos) = (swing * seconds).sin_cos();
    1.0 - (-damping * speed * seconds).exp() * (cos + damping * speed / swing * sin)
}

/// Scales the popover as it is this long after it starts to open: a ticket that shoots out of the
/// menu bar icon, stretches past its full size and springs back.
fn scale_opening(window: &NSWindow, elapsed: Duration) {
    if elapsed >= OPENING {
        return set_scale(window, 1.0, 1.0);
    }
    let seconds = elapsed.as_secs_f64();
    // It starts almost flat, so that it looks pulled out of the menu bar rather than blown up.
    let across = 0.45 + 0.55 * spring(seconds, 22.0, 0.56);
    let down = 0.12 + 0.88 * spring(seconds, 23.0, 0.6);
    set_scale(window, across, down);
}

thread_local! {
    /// The timer behind the opening movement, while there is one.
    static SPRING: RefCell<Option<Retained<NSTimer>>> = const { RefCell::new(None) };
}

fn stop_spring() {
    if let Some(timer) = SPRING.take() {
        timer.invalidate();
    }
}

/// Runs the opening movement, or skips to its end if the user has asked macOS for less motion.
///
/// The popover has to be unseen when this starts. macOS moves a hidden window some time after it
/// shows, and a scale set before then ends up in the wrong place. The first tick is late enough.
///
/// AppKit can animate a window by itself, but here it starts late and then skips what it missed.
fn spring_open(window: Retained<NSWindow>) {
    const TICK: Duration = Duration::from_millis(8);
    let still = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
    let elapsed = Cell::new(if still { OPENING } else { Duration::ZERO });
    let last_tick = Cell::new(Instant::now());
    let tick = RcBlock::new(move |timer: NonNull<NSTimer>| {
        // A late tick counts as two at most, so a delay pauses the movement instead of skipping it.
        let step = last_tick.replace(Instant::now()).elapsed().min(2 * TICK);
        elapsed.set(elapsed.get() + step);
        if window.isVisible() {
            scale_opening(&window, elapsed.get());
            window.setAlphaValue(1.0);
        }
        if elapsed.get() >= OPENING || !window.isVisible() {
            // SAFETY: a timer passes itself to its block.
            unsafe { timer.as_ref() }.invalidate();
        }
    });
    // SAFETY: the timer runs on the main thread, where the window belongs. The common modes keep it
    // going while the mouse button is still down on the menu bar icon.
    unsafe {
        let timer = NSTimer::timerWithTimeInterval_repeats_block(TICK.as_secs_f64(), true, &tick);
        NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
        stop_spring();
        SPRING.set(Some(timer));
    }
}

fn show_popover(app: &AppHandle) -> tauri::Result<()> {
    let (Some(popover), Some(tray)) = (app.get_webview_window(POPOVER), app.tray_by_id(TRAY))
    else {
        return Ok(());
    };
    let window = native_window(&popover)?;
    let was_closed = !popover.is_visible()?;
    if was_closed {
        // A popover in the wrong place still beats one that never opens.
        if let Err(error) = place(&popover, &window, &tray) {
            eprintln!("the popover could not be placed: {error}");
        }
        // Unseen until the page asks for `reveal`. A page that comes back into view may first show
        // what it did when it left, and with a decoy up that could give everything away.
        window.setAlphaValue(0.0);
    }
    // Undoes the `hide` in `close_popover`. Windows of a hidden app stay hidden.
    app.show()?;
    popover.show()?;
    popover.set_focus()?;
    if was_closed {
        app.emit(OPENED, ())?;
    }
    app.emit(APPS_CHANGED, ())
}

/// Puts the popover under the menu bar icon, or under the middle of the menu bar if the icon has no
/// room there.
fn place(popover: &WebviewWindow, window: &NSWindow, tray: &TrayIcon) -> tauri::Result<()> {
    // The positioner only moves a window that is on a screen, and unplugging a display can leave
    // the popover on none. So this comes first either way.
    if let Some(screen) = NSScreen::screens(window.mtm()).firstObject() {
        let room = screen.visibleFrame();
        let x = room.mid().x - window.frame().size.width / 2.0;
        window.setFrameTopLeftPoint(NSPoint::new(x, room.max().y));
    }
    if !is_in_menu_bar(tray)? {
        return Ok(());
    }
    let Some(mut rect) = tray.rect()? else {
        return Ok(());
    };
    // The rect's origin is the icon's top edge. Handing the positioner the bottom edge instead opens
    // the popover below the menu bar rather than behind it.
    let origin: PhysicalPosition<f64> = rect.position.to_physical(1.0);
    let height = rect.size.to_physical::<f64>(1.0).height;
    rect.position = PhysicalPosition::new(origin.x, origin.y + height).into();
    let anchor = TrayIconEvent::Enter {
        id: tray.id().clone(),
        position: origin,
        rect,
    };
    tauri_plugin_positioner::on_tray_event(popover.app_handle(), &anchor);
    popover.move_window_constrained(Position::TrayBottomCenter)
}

/// Whether the icon is up in the menu bar. One without room waits in the bottom left corner of the
/// screen, and a menu bar that is hidden takes its icons above the screen.
fn is_in_menu_bar(tray: &TrayIcon) -> tauri::Result<bool> {
    let is_up_there = tray.with_inner_tray_icon(|icon| {
        let button = icon.ns_status_item()?.button(MainThreadMarker::new()?)?;
        let window = button.window()?;
        let screen = window.screen()?;
        Some(window.frame().mid().y > screen.frame().mid().y)
    })?;
    Ok(is_up_there == Some(true))
}

/// Closes the popover for a click on the icon. Returns whether it was open.
fn put_away(app: &AppHandle) -> tauri::Result<bool> {
    let Some(popover) = app.get_webview_window(POPOVER) else {
        return Ok(false);
    };
    // Clicking the icon takes focus from the popover, which closes it before this runs. Without
    // this check the same click would open it again.
    let just_closed = app
        .state::<LostFocus>()
        .0
        .lock()
        .unwrap()
        .is_some_and(|at| at.elapsed() < Duration::from_millis(250));
    let is_open = popover.is_visible()?;
    if is_open {
        popover.hide()?;
    }
    Ok(is_open || just_closed)
}

/// Opens or closes the popover, or opens the menu if this was a right-click. Decoy Mode has no menu,
/// because it would give Offstage away.
fn click_icon(tray: &TrayIcon, button: MouseButton) -> tauri::Result<()> {
    let app = tray.app_handle();
    let was_open = put_away(app)?;
    let (is_decoy, schedule) = {
        let stage = app.state::<Stage>();
        let config = stage.config.lock().unwrap();
        (config.is_decoy(), config.recent_schedule().cloned())
    };
    if button == MouseButton::Right && !is_decoy {
        tray.set_menu(Some(make_menu(app, schedule.as_ref())?))?;
        // Returns once the menu has closed. It keeps the icon from noticing that the button was let
        // go, so the icon would stay highlighted.
        tray.show_menu()?;
        tray.with_inner_tray_icon(|icon| {
            let button = icon.ns_status_item()?.button(MainThreadMarker::new()?)?;
            button.highlight(false);
            Some(())
        })?;
    } else if !was_open {
        return show_popover(app);
    }
    if was_open {
        // Hands focus back to the app the user was in. Any earlier, and the menu would never open.
        app.hide()?;
    }
    Ok(())
}

pub fn run() {
    let home = std::env::home_dir().expect("this user has no home folder");
    let folders = vec![PathBuf::from("/Applications"), home.join("Applications")];

    tauri::Builder::default()
        .plugin(tauri_plugin_positioner::init())
        .manage(Stage::new(folders, home.join(VAULT), lsregister))
        .manage(LostFocus::default())
        .manage(PanicPaused::default())
        .invoke_handler(tauri::generate_handler![
            list_installed_apps,
            list_hidden_apps,
            hide_app,
            launch_hidden_app,
            restore_app,
            repeat_moves,
            open_app_management_settings,
            get_stats,
            get_keep_awake,
            get_config,
            save_config,
            get_active_schedules,
            preview_schedule,
            get_panic_problem,
            pause_panic_button,
            end_panic,
            set_tray_mask,
            set_theme,
            conceal,
            reveal,
            close_popover,
            quit
        ])
        .setup(|app| {
            // Info.plist says the same for the built app; this covers `cargo tauri dev`.
            app.set_activation_policy(ActivationPolicy::Accessory);

            TrayIconBuilder::with_id(TRAY)
                .show_menu_on_left_click(false)
                .show_menu_on_right_click(false)
                .on_menu_event(choose_from_menu)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button,
                        button_state: MouseButtonState::Down,
                        ..
                    } = event
                    {
                        if let Err(error) = click_icon(tray, button) {
                            eprintln!("the popover or the menu could not open: {error}");
                        }
                    }
                })
                .build(app)?;
            let config = app.state::<Stage>().config.lock().unwrap().clone();
            set_tray_mask(app.handle().clone(), config.mask())?;

            let main_thread = MainThreadMarker::new().expect("apps are set up on the main thread");
            let handle = app.handle().clone();
            hotkey::set_up(move || panic(&handle), main_thread);
            if let Err(problem) = listen_for_panic(&config.panic_button) {
                eprintln!("{}", problem.message);
            }

            let handle = app.handle().clone();
            let _ = app.state::<Stage>().on_moves.set(Box::new(move |moves| {
                let _ = handle.emit(MOVES_CHANGED, moves);
            }));
            let handle = app.handle().clone();
            thread::spawn(move || catch_up(&handle));
            let handle = app.handle().clone();
            let scheduler = thread::spawn(move || run_schedules(&handle));
            let _ = app
                .state::<Stage>()
                .scheduler
                .set(scheduler.thread().clone());
            check_on_wake(app.handle());

            // Last, because an error raised by AppKit skips the rest of this function.
            if let Some(popover) = app.get_webview_window(POPOVER) {
                cut_glass(&popover)?;
                set_theme(popover, config.theme)?;
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(false) => {
                *window.state::<LostFocus>().0.lock().unwrap() = Some(Instant::now());
                let _ = window.hide();
                let _ = window.emit(LOCK_DECOY, ());
                // The page says so itself when it stops recording, but this must never stay off.
                let stage = window.state::<Stage>();
                if window.state::<PanicPaused>().0.load(Ordering::Relaxed) {
                    let _ = pause_panic_button(stage, window.state(), false);
                }
            }
            // A window that really closes is gone for good.
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = close_popover(window.app_handle().clone());
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("Offstage could not start")
        .run(|app, event| {
            // Opening Offstage again shows the popover, in case a notch or a crowded menu bar is
            // hiding the icon.
            if let RunEvent::Reopen { .. } = event {
                let _ = show_popover(app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, NaiveTime};
    use std::{
        os::unix::fs::PermissionsExt,
        process::{Child, Stdio},
        sync::Arc,
    };

    /// A stage in a temporary folder that leaves the real Launch Services database alone.
    struct Fixture {
        stage: Stage,
        root: PathBuf,
    }

    impl Fixture {
        fn new(test: &str) -> Self {
            // Running processes report their real paths, and the temporary folder sits behind a
            // symlink.
            let temporary = std::env::temp_dir().canonicalize().unwrap();
            let root = temporary.join(format!("offstage-{}-{test}", std::process::id()));
            let folders = vec![root.join("Applications"), root.join("Home Applications")];
            for folder in &folders {
                fs::create_dir_all(folder).unwrap();
            }
            Self {
                stage: Stage::new(folders, root.join(VAULT), |_, _| {}),
                root,
            }
        }

        fn install(&self, relative_path: &str, bundle_id: &str) -> PathBuf {
            let bundle = self.root.join(relative_path);
            fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
            let mut info = plist::Dictionary::new();
            info.insert("CFBundleIdentifier".into(), bundle_id.into());
            plist::Value::from(info)
                .to_file_xml(bundle.join("Contents/Info.plist"))
                .unwrap();
            bundle
        }

        /// Starts an app, with a copy of this test program standing in for its executable.
        fn open(&self, bundle: &Path) -> Child {
            let executable = bundle.join("Contents/MacOS/App");
            // macOS doesn't let an app that has run before be changed.
            if !executable.exists() {
                fs::copy(std::env::current_exe().unwrap(), &executable).unwrap();
            }
            Command::new(executable)
                .args(["--exact", "--ignored", "tests::stays_open"])
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        }

        fn visible(&self) -> Vec<String> {
            self.stage
                .installed_apps()
                .into_iter()
                .map(|app| app.name)
                .collect()
        }

        /// Adds a schedule for every day from 09:00 to 17:00.
        fn schedule(&self, id: &str, apps: &[&PathBuf]) {
            let time = |hour| NaiveTime::from_hms_opt(hour, 0, 0).unwrap();
            self.stage.config.lock().unwrap().schedules.push(Schedule {
                id: id.into(),
                enabled: true,
                days: (0..7).collect(),
                start_time: time(9),
                end_time: time(17),
                apps: apps.iter().copied().cloned().collect(),
                override_mask: None,
                override_decoy: None,
            });
        }

        /// Looks at the schedules as if it were this hour.
        fn at(&self, hour: u32) -> bool {
            let day = NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
            self.stage
                .follow_schedules(day.and_hms_opt(hour, 0, 0).unwrap())
                .0
        }

        /// Has the panic button hide these apps.
        fn press_panic(&self, apps: &[&PathBuf]) {
            let mut config = self.stage.config.lock().unwrap();
            config.panic_button.enabled = true;
            config.panic_button.apps = apps.iter().copied().cloned().collect();
            assert!(config.start_panic(Local::now().naive_local()));
        }

        /// Writes down every change to the moves from now on, as the names and steps on the list.
        fn write_down_moves(&self) -> Arc<Mutex<Vec<String>>> {
            let written = Arc::new(Mutex::new(Vec::new()));
            let log = written.clone();
            let tell = move |moves: &[Move]| {
                let on_list = moves
                    .iter()
                    .map(|one| format!("{} {:?}", one.name, one.step));
                log.lock()
                    .unwrap()
                    .push(on_list.collect::<Vec<_>>().join(", "));
            };
            assert!(self.stage.on_moves.set(Box::new(tell)).is_ok());
            written
        }

        fn active(&self) -> Vec<ActiveSchedule> {
            self.stage.active_schedules.lock().unwrap().clone()
        }

        fn hidden(&self) -> Vec<String> {
            self.stage
                .hidden_apps()
                .into_iter()
                .map(|app| app.name)
                .collect()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn lists_only_third_party_apps_in_order() {
        let fixture = Fixture::new("list");
        fixture.install("Applications/beta.app", "org.example.beta");
        fixture.install("Applications/Alpha.app", "org.example.alpha");
        fixture.install(
            "Applications/Alpha.app/Contents/Helper.app",
            "org.example.helper",
        );
        fixture.install(
            "Home Applications/Chrome Apps.localized/Gamma.app",
            "org.example.gamma",
        );
        fixture.install("Applications/Pages.app", "com.apple.Pages");
        fixture.install("Applications/Offstage.app", OWN_BUNDLE_ID);
        let elsewhere = fixture.install("System/Safari.app", "com.example.linked");
        std::os::unix::fs::symlink(elsewhere, fixture.root.join("Applications/Safari.app"))
            .unwrap();

        assert_eq!(fixture.visible(), ["Alpha", "beta", "Gamma"]);
    }

    #[test]
    fn a_hidden_app_returns_to_the_folder_it_came_from() {
        let fixture = Fixture::new("round-trip");
        let path = fixture.install("Home Applications/Tools/Alpha.app", "org.example.alpha");

        fixture.stage.hide(&path, false, None).unwrap();
        assert!(!path.exists());
        assert_eq!(
            (fixture.visible(), fixture.hidden()),
            (vec![], vec!["Alpha".into()])
        );
        assert_eq!(fixture.stage.hidden_apps()[0].original_path, path);

        // The folder may be gone by the time the app comes back.
        fs::remove_dir(path.parent().unwrap()).unwrap();
        fixture.stage.restore("Alpha", None).unwrap();
        assert!(path.join("Contents/Info.plist").exists());
        assert!(fixture.hidden().is_empty());
        assert!(fixture.stage.manifest().unwrap().is_empty());
    }

    #[test]
    #[ignore = "not a test, but what Fixture::open runs"]
    fn stays_open() {
        thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn an_open_app_is_only_quit_once_the_user_agrees() {
        let fixture = Fixture::new("open");
        let path = fixture.install("Applications/Alpha.app", "org.example.alpha");
        let mut app = fixture.open(&path);

        let failure = fixture.stage.hide(&path, false, None).unwrap_err();
        assert!(failure.needs_quit, "{}", failure.message);
        assert!(app.try_wait().unwrap().is_none(), "it was quit anyway");
        assert_eq!(fixture.visible(), ["Alpha"]);

        fixture.stage.hide(&path, true, None).unwrap();
        assert!(app.try_wait().unwrap().is_some(), "it is still open");
        assert_eq!(fixture.hidden(), ["Alpha"]);
    }

    #[test]
    fn a_preview_is_a_schedule_that_is_on_for_half_a_minute() {
        let fixture = Fixture::new("preview");
        let path = fixture.install("Applications/Alpha.app", "org.example.alpha");
        fixture.schedule("1", &[&path]);
        {
            let mut config = fixture.stage.config.lock().unwrap();
            // Even one that is switched off can be tried out.
            config.schedules[0].enabled = false;
            config.schedules[0].override_mask = Some(Mask::Stats);
            config.schedules[0].override_decoy = Some(true);
        }
        let day = NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
        let at = |second| day.and_hms_opt(20, 0, second).unwrap();
        *fixture.stage.preview.lock().unwrap() = Some(Preview {
            schedule: "1".into(),
            until: at(30),
        });

        assert_eq!(fixture.stage.follow_schedules(at(0)), (true, true));
        assert_eq!(fixture.hidden(), ["Alpha"]);
        assert!(fixture.active()[0].preview_until.is_some());
        let config = fixture.stage.config.lock().unwrap().clone();
        assert_eq!((config.mask(), config.is_decoy()), (Mask::Stats, true));
        assert_eq!(fixture.stage.next_check(at(10)), Duration::from_secs(20));

        assert_eq!(fixture.stage.follow_schedules(at(29)), (false, false));
        assert_eq!(fixture.stage.follow_schedules(at(30)), (true, true));
        assert_eq!(fixture.visible(), ["Alpha"]);
        assert!(fixture.active().is_empty());
        let config = fixture.stage.config.lock().unwrap().clone();
        assert_eq!((config.mask(), config.is_decoy()), (Mask::Default, false));
        assert!(fixture.stage.preview.lock().unwrap().is_none());
    }

    #[test]
    fn a_preview_leaves_a_schedule_that_has_begun_since_on() {
        let fixture = Fixture::new("preview-real");
        let path = fixture.install("Applications/Alpha.app", "org.example.alpha");
        fixture.schedule("1", &[&path]);
        let day = NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
        *fixture.stage.preview.lock().unwrap() = Some(Preview {
            schedule: "1".into(),
            until: day.and_hms_opt(9, 0, 10).unwrap(),
        });
        fixture
            .stage
            .follow_schedules(day.and_hms_opt(8, 59, 40).unwrap());
        assert_eq!(fixture.hidden(), ["Alpha"]);
        fixture.at(12);
        assert_eq!(fixture.hidden(), ["Alpha"]);
        assert_eq!(fixture.active()[0].preview_until, None);
    }

    #[test]
    fn a_panic_hides_its_apps_until_it_is_over() {
        let fixture = Fixture::new("panic");
        let alpha = fixture.install("Applications/Alpha.app", "org.example.alpha");
        let beta = fixture.install("Applications/Beta.app", "org.example.beta");
        let gamma = fixture.install("Applications/Gamma.app", "org.example.gamma");
        // One that the user hid before isn't the panic's to bring back.
        fixture.stage.hide(&gamma, false, None).unwrap();
        // The schedule wants one of them too. It is on from 9 to 17.
        fixture.schedule("1", &[&beta]);
        fixture.at(12);
        assert_eq!(fixture.hidden(), ["Beta", "Gamma"]);

        fixture.press_panic(&[&alpha, &beta, &gamma]);
        fixture.at(12);
        assert_eq!(fixture.hidden(), ["Alpha", "Beta", "Gamma"]);
        // The schedule ends, but its app stays for the panic.
        fixture.at(17);
        assert_eq!(fixture.hidden(), ["Alpha", "Beta", "Gamma"]);

        let later = Local::now().naive_local() + TimeDelta::seconds(31);
        assert!(fixture.stage.config.lock().unwrap().end_panic(true, later));
        fixture.at(17);
        assert_eq!(fixture.hidden(), ["Gamma"]);
        assert_eq!(fixture.visible(), ["Alpha", "Beta"]);
        assert!(fixture.stage.panic.lock().unwrap().is_none());
    }

    #[test]
    fn a_panic_quits_open_apps_and_then_hides_them() {
        let fixture = Fixture::new("panic-open");
        let path = fixture.install("Applications/Alpha.app", "org.example.alpha");
        let mut app = fixture.open(&path);
        fixture.press_panic(&[&path]);

        fixture.at(12);
        assert_eq!(fixture.visible(), ["Alpha"], "moved while it was open");
        let now = Local::now().naive_local();
        assert_eq!(fixture.stage.next_check(now), PANIC_CHECK);

        fixture.stage.vanish(std::slice::from_ref(&path));
        assert!(app.try_wait().unwrap().is_some(), "it is still open");
        fixture.at(12);
        assert_eq!(fixture.hidden(), ["Alpha"]);
        assert_eq!(fixture.stage.next_check(now), SCHEDULE_CHECK);

        // Offstage can open one that is hidden, and then that one has to go too.
        let mut app = fixture.open(&fixture.stage.hidden_apps()[0].path);
        fixture.stage.vanish(&[path]);
        assert!(
            app.try_wait().unwrap().is_some(),
            "it is still open offstage"
        );
    }

    #[test]
    fn an_app_with_no_recorded_origin_returns_to_applications() {
        let fixture = Fixture::new("no-origin");
        fixture.install(&format!("{VAULT}/Alpha.app"), "org.example.alpha");

        fixture.stage.restore("Alpha", None).unwrap();
        assert!(fixture
            .root
            .join("Applications/Alpha.app/Contents/Info.plist")
            .exists());
    }

    #[test]
    fn restoring_never_replaces_an_app_installed_since() {
        let fixture = Fixture::new("reinstalled");
        let path = fixture.install("Applications/Alpha.app", "org.example.alpha");
        fixture.stage.hide(&path, false, None).unwrap();
        fixture.install("Applications/Alpha.app", "org.example.newer");

        let failure = fixture.stage.restore("Alpha", None).unwrap_err();
        assert!(
            failure
                .message
                .starts_with("An app named Alpha is already in"),
            "{}",
            failure.message
        );
        assert_eq!(bundle_id(&path).as_deref(), Some("org.example.newer"));
        assert_eq!(fixture.hidden(), ["Alpha"]);
    }

    #[test]
    fn a_second_app_with_the_same_name_stays_put() {
        let fixture = Fixture::new("same-name");
        let first = fixture.install("Applications/Alpha.app", "org.example.alpha");
        let second = fixture.install("Home Applications/Alpha.app", "org.example.other");
        fixture.stage.hide(&first, false, None).unwrap();

        let failure = fixture.stage.hide(&second, false, None).unwrap_err();
        assert!(
            failure.message.contains("already offstage"),
            "{}",
            failure.message
        );
        assert!(second.exists());
        assert_eq!(fixture.stage.hidden_apps()[0].original_path, first);
    }

    #[test]
    fn a_blocked_move_changes_nothing_and_points_to_app_management() {
        let fixture = Fixture::new("blocked");
        let path = fixture.install("Applications/Alpha.app", "org.example.alpha");
        // A locked file is refused with EPERM, the same answer macOS's app protection gives.
        let lock = |flag| {
            Command::new("/usr/bin/chflags")
                .arg(flag)
                .arg(&path)
                .status()
                .unwrap()
        };
        lock("uchg");
        let failure = fixture.stage.hide(&path, false, None).unwrap_err();
        lock("nouchg");

        assert!(failure.needs_app_management);
        assert_eq!(
            (fixture.visible(), fixture.hidden()),
            (vec!["Alpha".into()], vec![])
        );
        assert!(fixture.stage.manifest().unwrap().is_empty());
    }

    #[test]
    fn an_app_owned_by_someone_else_is_not_blamed_on_app_management() {
        let fixture = Fixture::new("not-yours");
        let path = fixture.install("Applications/It's Alpha.app", "org.example.alpha");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o555)).unwrap();
        let failure = fixture.stage.hide(&path, false, None).unwrap_err();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();

        assert!(!failure.needs_app_management);
        assert!(
            failure.message.contains(r"It'\''s Alpha.app'"),
            "{}",
            failure.message
        );
        assert!(path.exists());

        assert!(belongs_to_someone_else(Path::new(
            "/System/Applications/Calculator.app"
        )));
        assert!(!belongs_to_someone_else(&path));
    }

    #[test]
    fn only_listed_apps_can_be_moved() {
        let fixture = Fixture::new("escape");
        fixture.install("Applications/Alpha.app", "org.example.alpha");
        let outside = fixture.install("Elsewhere/Beta.app", "org.example.beta");
        fs::create_dir_all(&fixture.stage.vault).unwrap();

        assert!(fixture.stage.hide(&outside, false, None).is_err());
        assert!(fixture
            .stage
            .restore("../Applications/Alpha", None)
            .is_err());
        assert_eq!(fixture.visible(), ["Alpha"]);
    }

    #[test]
    fn a_damaged_manifest_is_reported_and_kept() {
        let fixture = Fixture::new("damaged");
        let path = fixture.install("Applications/Alpha.app", "org.example.alpha");
        fs::create_dir_all(&fixture.stage.vault).unwrap();
        let manifest = fixture.stage.vault.join(MANIFEST);
        fs::write(&manifest, "{ not json").unwrap();

        let failure = fixture.stage.hide(&path, false, None).unwrap_err();
        assert!(
            failure.message.contains("is damaged"),
            "{}",
            failure.message
        );
        assert!(path.exists());
        assert_eq!(fs::read_to_string(&manifest).unwrap(), "{ not json");
    }

    #[test]
    fn a_schedule_only_brings_back_what_it_hid() {
        let fixture = Fixture::new("schedule");
        let alpha = fixture.install("Applications/Alpha.app", "org.example.alpha");
        let beta = fixture.install("Applications/Beta.app", "org.example.beta");
        fixture.install("Applications/Gamma.app", "org.example.gamma");
        fixture.stage.hide(&beta, false, None).unwrap();
        fixture.schedule("work", &[&alpha, &beta]);

        assert!(!fixture.at(8));
        assert_eq!(fixture.visible(), ["Alpha", "Gamma"]);

        assert!(fixture.at(9));
        assert_eq!(fixture.hidden(), ["Alpha", "Beta"]);
        let hidden_by: Vec<_> = fixture
            .stage
            .hidden_apps()
            .into_iter()
            .map(|app| app.hidden_by_schedule)
            .collect();
        assert_eq!(hidden_by, [Some("work".into()), None]);
        assert!(!fixture.at(12), "nothing new");

        assert!(fixture.at(17));
        assert_eq!(fixture.visible(), ["Alpha", "Gamma"]);
        assert_eq!(fixture.hidden(), ["Beta"]);
        assert!(fixture.active().is_empty());
    }

    #[test]
    fn a_move_is_on_the_list_until_it_is_over() {
        let fixture = Fixture::new("moves");
        let path = fixture.install("Applications/Alpha.app", "org.example.alpha");
        let mut app = fixture.open(&path);
        let written = fixture.write_down_moves();
        let take = || std::mem::take(&mut *written.lock().unwrap());

        assert!(fixture.stage.hide(&path, false, None).is_err());
        assert!(take().is_empty(), "it only asked whether it may quit");
        fixture.stage.hide(&path, true, None).unwrap();
        app.wait().unwrap();
        let steps = [
            "Alpha Quitting",
            "Alpha Leaving",
            "Alpha Moving",
            "Alpha Arriving",
            "",
        ];
        assert_eq!(take(), steps);

        fixture.stage.restore("Alpha", None).unwrap();
        assert_eq!(take(), steps[1..]);

        // Something in the way, so the move fails halfway.
        let folder = fixture.root.join("Applications");
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
        let blocked = fixture.stage.hide(&path, false, None);
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(blocked.is_err());
        assert_eq!(take(), ["Alpha Leaving", "Alpha Moving", ""]);
    }

    #[test]
    fn apps_of_a_schedule_are_on_the_list_together() {
        let fixture = Fixture::new("moves-together");
        let alpha = fixture.install("Applications/Alpha.app", "org.example.alpha");
        let beta = fixture.install("Applications/Beta.app", "org.example.beta");
        let open = fixture.install("Applications/Open.app", "org.example.open");
        let mut app = fixture.open(&open);
        fixture.schedule("work", &[&alpha, &beta, &open]);
        let written = fixture.write_down_moves();
        let take = || std::mem::take(&mut *written.lock().unwrap());

        fixture.at(9);
        let hiding = take();
        assert_eq!(hiding[1], "Alpha Waiting, Beta Waiting");
        assert_eq!(hiding[2], "Beta Waiting, Alpha Leaving");
        assert_eq!(hiding.last().unwrap(), "");
        assert!(!hiding.concat().contains("Open"), "it stays where it is");

        fixture.at(12);
        assert!(take().is_empty(), "nothing moved");
        fixture.at(17);
        assert_eq!(take()[1], "Alpha Waiting, Beta Waiting");
        assert_eq!(fixture.visible(), ["Alpha", "Beta", "Open"]);
        app.kill().unwrap();
        app.wait().unwrap();
    }

    #[test]
    fn helpers_inside_an_app_are_found() {
        let fixture = Fixture::new("helpers");
        let app = fixture.install("Applications/Alpha.app", "org.example.alpha");
        let inside = "Applications/Alpha.app/Contents";
        let helper = "Frameworks/Core.framework/Versions/A/Helpers/Helper.app";
        let helper = fixture.install(&format!("{inside}/{helper}"), "org.example.helper");
        let nested = fixture.install(
            &format!("{inside}/Frameworks/Outer.app/Contents/Library/Inner.app"),
            "org.example.inner",
        );
        let flat = fixture.root.join(inside).join("Resources/Flat.app");
        fs::create_dir_all(&flat).unwrap();
        fs::write(flat.join("Info.plist"), "").unwrap();
        let link = fixture.root.join(inside).join("Link.app");
        std::os::unix::fs::symlink(&helper, link).unwrap();

        let mut found = bundles_within(&app);
        found.sort();
        let mut expected = vec![app, helper, nested, flat];
        expected.sort();
        assert_eq!(found, expected);
    }

    #[test]
    fn a_schedule_never_quits_an_app() {
        let fixture = Fixture::new("schedule-open");
        let path = fixture.install("Applications/Alpha.app", "org.example.alpha");
        let mut app = fixture.open(&path);
        fixture.schedule("work", &[&path]);

        fixture.at(9);
        assert!(app.try_wait().unwrap().is_none(), "it was quit");
        assert_eq!(fixture.visible(), ["Alpha"]);
        assert_eq!(fixture.active()[0].waiting_for, ["Alpha"]);

        app.kill().unwrap();
        app.wait().unwrap();
        assert!(fixture.at(10));
        assert_eq!(fixture.hidden(), ["Alpha"]);
        assert!(fixture.active()[0].waiting_for.is_empty());

        // Opened from the vault, and still open when the schedule ends.
        let mut app = fixture.open(&fixture.stage.vault.join("Alpha.app"));
        fixture.at(17);
        assert!(app.try_wait().unwrap().is_none(), "it was quit");
        assert_eq!(fixture.hidden(), ["Alpha"]);
        app.kill().unwrap();
        app.wait().unwrap();
        assert!(fixture.at(18));
        assert_eq!(fixture.visible(), ["Alpha"]);
    }

    #[test]
    fn apps_come_back_when_their_schedule_is_changed_while_it_is_on() {
        let fixture = Fixture::new("schedule-edit");
        let alpha = fixture.install("Applications/Alpha.app", "org.example.alpha");
        let beta = fixture.install("Applications/Beta.app", "org.example.beta");
        let edit = |change: fn(&mut Vec<Schedule>)| {
            change(&mut fixture.stage.config.lock().unwrap().schedules)
        };
        fixture.schedule("work", &[&alpha, &beta]);
        fixture.at(9);

        edit(|schedules| drop(schedules[0].apps.pop()));
        assert!(fixture.at(9));
        assert_eq!(fixture.visible(), ["Beta"]);

        edit(|schedules| schedules[0].enabled = false);
        assert!(fixture.at(9));
        assert_eq!(fixture.visible(), ["Alpha", "Beta"]);

        edit(|schedules| schedules[0].enabled = true);
        assert!(fixture.at(9));
        assert_eq!(fixture.hidden(), ["Alpha"]);

        edit(Vec::clear);
        assert!(fixture.at(9));
        assert_eq!(fixture.visible(), ["Alpha", "Beta"]);
    }

    #[test]
    fn an_app_stays_hidden_while_another_schedule_wants_it() {
        let fixture = Fixture::new("schedule-overlap");
        let path = fixture.install("Applications/Alpha.app", "org.example.alpha");
        fixture.schedule("work", &[&path]);
        fixture.schedule("late", &[&path]);
        fixture.stage.config.lock().unwrap().schedules[1].end_time =
            NaiveTime::from_hms_opt(20, 0, 0).unwrap();

        fixture.at(9);
        fixture.at(18);
        let app = &fixture.stage.hidden_apps()[0];
        assert_eq!(app.hidden_by_schedule.as_deref(), Some("late"));
        fixture.at(20);
        assert_eq!(fixture.visible(), ["Alpha"]);
    }

    #[test]
    fn a_schedule_says_why_it_cannot_hide_an_app() {
        let fixture = Fixture::new("schedule-blocked");
        let path = fixture.install("Applications/Alpha.app", "org.example.alpha");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o555)).unwrap();
        fixture.schedule("work", &[&path]);
        fixture.at(9);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();

        let problem = fixture.active()[0].problem.clone().unwrap();
        assert!(
            problem.message.contains("belongs to another"),
            "{}",
            problem.message
        );
    }

    #[test]
    fn a_manifest_from_before_schedules_still_works() {
        let fixture = Fixture::new("old-manifest");
        fixture.install(&format!("{VAULT}/Alpha.app"), "org.example.alpha");
        let original = fixture.root.join("Home Applications/Alpha.app");
        let json = serde_json::json!({ "Alpha": original }).to_string();
        fs::write(fixture.stage.vault.join(MANIFEST), json).unwrap();

        fixture.at(9);
        assert_eq!(fixture.hidden(), ["Alpha"], "nobody's schedule hid it");
        fixture.stage.restore("Alpha", None).unwrap();
        assert!(original.exists());
    }

    #[test]
    fn running_means_the_app_itself_not_its_helpers() {
        let bundle = Path::new("/Applications/Alpha.app");
        let runs = |exe: &str| is_main_executable(Path::new(exe), bundle);

        assert!(runs("/Applications/Alpha.app/Contents/MacOS/Alpha"));
        assert!(runs(
            "/private/var/folders/x/y/X/AppTranslocation/1-2-3/d/Alpha.app/Contents/MacOS/Alpha"
        ));
        assert!(!runs(
            "/Applications/Alpha.app/Contents/Library/LoginItems/H.app/Contents/MacOS/H"
        ));
        assert!(!runs("/Applications/Alpha.app.backup/Contents/MacOS/Alpha"));
        assert!(!runs(
            "/private/var/folders/x/y/X/AppTranslocation/1-2-3/d/Beta.app/Contents/MacOS/B"
        ));
    }
}

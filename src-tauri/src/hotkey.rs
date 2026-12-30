//! The one shortcut that works in every app, and whether it is free.
//!
//! macOS's own way to do this is old, but it is the only one that needs no permission. All of it
//! belongs to the main thread.

use std::{cell::Cell, ffi::c_void, ptr};

use objc2::{
    rc::{autoreleasepool, Retained},
    MainThreadMarker,
};
use objc2_core_foundation::CFArray;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};

use crate::config::GlobalShortcut;

const CMD: u32 = 1 << 8;
const SHIFT: u32 = 1 << 9;
const OPTION: u32 = 1 << 11;
const CTRL: u32 = 1 << 12;
/// The Fn key, which no shortcut of ours has. macOS also puts it on keys such as the arrows, which
/// some keyboards need Fn for.
const FN: u32 = 1 << 17;

/// Has macOS refuse a shortcut that another app has, and keeps it from other apps after that.
const EXCLUSIVE: u32 = 1;
const PRESSED: EventType = EventType {
    class: u32::from_be_bytes(*b"keyb"),
    kind: 5,
};

/// Every key that a shortcut can end in, with its number and whether macOS puts Fn on it.
#[rustfmt::skip]
const KEYS: &[(&str, u32, bool)] = &[
    ("KeyA", 0x00, false), ("KeyS", 0x01, false), ("KeyD", 0x02, false), ("KeyF", 0x03, false),
    ("KeyH", 0x04, false), ("KeyG", 0x05, false), ("KeyZ", 0x06, false), ("KeyX", 0x07, false),
    ("KeyC", 0x08, false), ("KeyV", 0x09, false), ("KeyB", 0x0b, false), ("KeyQ", 0x0c, false),
    ("KeyW", 0x0d, false), ("KeyE", 0x0e, false), ("KeyR", 0x0f, false), ("KeyY", 0x10, false),
    ("KeyT", 0x11, false), ("KeyO", 0x1f, false), ("KeyU", 0x20, false), ("KeyI", 0x22, false),
    ("KeyP", 0x23, false), ("KeyL", 0x25, false), ("KeyJ", 0x26, false), ("KeyK", 0x28, false),
    ("KeyN", 0x2d, false), ("KeyM", 0x2e, false),
    ("Digit1", 0x12, false), ("Digit2", 0x13, false), ("Digit3", 0x14, false),
    ("Digit4", 0x15, false), ("Digit5", 0x17, false), ("Digit6", 0x16, false),
    ("Digit7", 0x1a, false), ("Digit8", 0x1c, false), ("Digit9", 0x19, false),
    ("Digit0", 0x1d, false),
    ("Equal", 0x18, false), ("Minus", 0x1b, false), ("BracketRight", 0x1e, false),
    ("BracketLeft", 0x21, false), ("Quote", 0x27, false), ("Semicolon", 0x29, false),
    ("Backslash", 0x2a, false), ("Comma", 0x2b, false), ("Slash", 0x2c, false),
    ("Period", 0x2f, false), ("Backquote", 0x32, false), ("IntlBackslash", 0x0a, false),
    ("Enter", 0x24, false), ("Tab", 0x30, false), ("Space", 0x31, false),
    ("Backspace", 0x33, false),
    ("F1", 0x7a, true), ("F2", 0x78, true), ("F3", 0x63, true), ("F4", 0x76, true),
    ("F5", 0x60, true), ("F6", 0x61, true), ("F7", 0x62, true), ("F8", 0x64, true),
    ("F9", 0x65, true), ("F10", 0x6d, true), ("F11", 0x67, true), ("F12", 0x6f, true),
    ("F13", 0x69, true), ("F14", 0x6b, true), ("F15", 0x71, true), ("F16", 0x6a, true),
    ("F17", 0x40, true), ("F18", 0x4f, true), ("F19", 0x50, true), ("F20", 0x5a, true),
    ("Home", 0x73, true), ("End", 0x77, true), ("PageUp", 0x74, true), ("PageDown", 0x79, true),
    ("Delete", 0x75, true), ("ArrowLeft", 0x7b, true), ("ArrowRight", 0x7c, true),
    ("ArrowDown", 0x7d, true), ("ArrowUp", 0x7e, true),
];

/// Shortcuts that come with macOS, the Finder or nearly every app, but that macOS doesn't list. Each
/// letter stands for its key. Those with fewer modifiers are ruled out as it is.
const BUILT_IN: &[(u32, &str)] = &[
    (CTRL | CMD, "ADFINQST"),
    (OPTION | CMD, "ACDFHILMNOPSTVWY"),
    (OPTION | SHIFT | CMD, "QSV"),
    (CTRL | SHIFT | CMD, "T"),
];

#[repr(C)]
struct EventType {
    class: u32,
    kind: u32,
}

#[repr(C)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: Handler,
        type_count: usize,
        types: *const EventType,
        data: *mut c_void,
        installed: *mut *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        code: u32,
        modifiers: u32,
        id: HotKeyId,
        target: *mut c_void,
        options: u32,
        registered: *mut *mut c_void,
    ) -> i32;
    fn UnregisterEventHotKey(registered: *mut c_void) -> i32;
    fn CopySymbolicHotKeys(list: *mut *mut CFArray) -> i32;
}

/// A shortcut the way macOS counts it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Combination {
    code: u32,
    modifiers: u32,
}

/// A combination that macOS tells Offstage about.
#[derive(Clone, Copy)]
struct Registered {
    combination: Combination,
    key: *mut c_void,
}

thread_local! {
    static CURRENT: Cell<Option<Registered>> = const { Cell::new(None) };
}

/// Calls `on_press` on the main thread for every press of the shortcut that `listen_for` was given.
pub fn set_up(on_press: impl Fn() + 'static, _: MainThreadMarker) {
    extern "C" fn handle(_: *mut c_void, _: *mut c_void, on_press: *mut c_void) -> i32 {
        // SAFETY: this is what `set_up` passed on, and it is never freed.
        unsafe { (*on_press.cast::<Box<dyn Fn()>>())() };
        0
    }
    let on_press: Box<dyn Fn()> = Box::new(on_press);
    let data = Box::into_raw(Box::new(on_press)).cast();
    // SAFETY: the types are read during the call, and `data` stays valid for as long as Offstage runs.
    let status = unsafe {
        let target = GetApplicationEventTarget();
        InstallEventHandler(target, handle, 1, &PRESSED, data, ptr::null_mut())
    };
    if status != 0 {
        eprintln!("the panic shortcut can't work: macOS answered {status}");
    }
}

/// Listens for this shortcut from now on, or for none. If it isn't free, everything stays as it was.
pub fn listen_for(
    shortcut: Option<&GlobalShortcut>,
    main_thread: MainThreadMarker,
) -> Result<(), String> {
    let new = match shortcut {
        Some(shortcut) => {
            let combination = check(shortcut)?;
            if CURRENT
                .get()
                .is_some_and(|now| now.combination == combination)
            {
                return Ok(());
            }
            Some(register(combination, main_thread)?)
        }
        None => None,
    };
    if let Some(old) = CURRENT.replace(new) {
        unregister(old);
    }
    Ok(())
}

/// Says what is wrong with a shortcut, if anything, without listening for it.
pub fn try_out(shortcut: &GlobalShortcut, main_thread: MainThreadMarker) -> Result<(), String> {
    let combination = check(shortcut)?;
    if CURRENT
        .get()
        .is_none_or(|now| now.combination != combination)
    {
        unregister(register(combination, main_thread)?);
    }
    Ok(())
}

fn register(combination: Combination, _: MainThreadMarker) -> Result<Registered, String> {
    const TAKEN: i32 = -9878;
    let id = HotKeyId {
        signature: u32::from_be_bytes(*b"offs"),
        id: 1,
    };
    let mut key = ptr::null_mut();
    // SAFETY: this is the main thread, and `key` is only used if the call says that it filled it in.
    let status = unsafe {
        RegisterEventHotKey(
            combination.code,
            combination.modifiers,
            id,
            GetApplicationEventTarget(),
            EXCLUSIVE,
            &mut key,
        )
    };
    match status {
        0 => Ok(Registered { combination, key }),
        TAKEN => {
            Err("Another app already uses this panic shortcut. Choose a different one.".into())
        }
        _ => Err(format!(
            "macOS won't allow this panic shortcut ({status}). Choose a different one."
        )),
    }
}

fn unregister(old: Registered) {
    // SAFETY: only what `register` made gets here, and only once.
    unsafe { UnregisterEventHotKey(old.key) };
}

/// Works out the combination of a shortcut, if neither macOS nor most apps have a use for it.
fn check(shortcut: &GlobalShortcut) -> Result<Combination, String> {
    let known = KEYS.iter().find(|(name, ..)| *name == shortcut.code);
    let &(name, code, has_fn) =
        known.ok_or("That key can't be part of the panic shortcut. Choose a different one.")?;
    let keys = &shortcut.keys;
    let held = [
        (keys.meta, CMD),
        (keys.alt, OPTION),
        (keys.ctrl, CTRL),
        (keys.shift, SHIFT),
    ];
    let modifiers: u32 = held
        .iter()
        .filter(|(down, _)| *down)
        .map(|(_, flag)| flag)
        .sum();

    // One modifier isn't enough: that is what the shortcuts inside of apps have, and this one would
    // take theirs away. Few apps have any with function keys.
    let is_function_key = name.starts_with('F') && has_fn;
    let needed = if is_function_key { 1 } else { 2 };
    if (modifiers & !SHIFT).count_ones() < needed {
        return Err(
            "The panic shortcut needs two of Cmd, Ctrl and Option, or it would clash with \
             shortcuts in other apps."
                .into(),
        );
    }
    let combination = Combination { code, modifiers };
    let is_built_in = name.strip_prefix("Key").is_some_and(|letter| {
        BUILT_IN
            .iter()
            .any(|(with, letters)| *with == modifiers && letters.contains(letter))
    });
    if is_built_in || system_shortcuts().contains(&combination) {
        return Err("macOS already uses this panic shortcut. Choose a different one.".into());
    }
    Ok(combination)
}

/// The shortcuts that are on in System Settings, and others that macOS keeps with them.
fn system_shortcuts() -> Vec<Combination> {
    autoreleasepool(|_| {
        let mut list = ptr::null_mut();
        // SAFETY: the call fills in `list`, and says so.
        if unsafe { CopySymbolicHotKeys(&mut list) } != 0 {
            return Vec::new();
        }
        // SAFETY: a CFArray is an NSArray, and this hands over the one reference there is.
        let list: Option<Retained<NSArray<NSDictionary<NSString, NSNumber>>>> =
            unsafe { Retained::from_raw(list.cast()) };
        let read = |entry: Retained<NSDictionary<NSString, NSNumber>>| {
            let value = |key: &str| entry.objectForKey(&NSString::from_str(key));
            let is_on = value("kHISymbolicHotKeyEnabled")?.as_bool();
            let code = value("kHISymbolicHotKeyCode")?.as_u32();
            let modifiers = value("kHISymbolicHotKeyModifiers")?.as_u32();
            let has_fn = KEYS.iter().any(|&(_, key, has_fn)| key == code && has_fn);
            let needs_fn = modifiers & FN != 0 && !has_fn;
            (is_on && !needs_fn).then_some(Combination {
                code,
                modifiers: modifiers & !FN,
            })
        };
        list.map_or_else(Vec::new, |list| list.iter().filter_map(read).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Shortcut;

    /// Writes a shortcut the short way: `^` for Ctrl, `~` for Option, `$` for Shift, `@` for Cmd.
    fn shortcut(text: &str) -> GlobalShortcut {
        let code = text.trim_start_matches(['^', '~', '$', '@']);
        GlobalShortcut {
            keys: Shortcut {
                meta: text.contains('@'),
                shift: text.contains('$'),
                alt: text.contains('~'),
                ctrl: text.contains('^'),
                key: code.to_lowercase(),
            },
            code: code.into(),
        }
    }

    #[test]
    fn what_macos_uses_is_refused() {
        for taken in ["^@KeyQ", "^@KeyF", "~@KeyH", "~@KeyV", "~$@KeyQ"] {
            let refusal = check(&shortcut(taken)).unwrap_err();
            assert!(refusal.starts_with("macOS already"), "{taken}: {refusal}");
        }
        assert!(
            check(&shortcut("~@Escape")).is_err(),
            "what opens Force Quit"
        );
    }

    #[test]
    fn what_apps_use_for_themselves_is_refused() {
        for ordinary in [
            "@KeyC", "$@KeyP", "^KeyA", "~KeyE", "$KeyA", "KeyA", "F5", "$F5",
        ] {
            let refusal = check(&shortcut(ordinary)).unwrap_err();
            assert!(refusal.contains("needs two"), "{ordinary}: {refusal}");
        }
    }

    #[test]
    fn the_rest_are_counted_the_way_macos_does() {
        let combination = check(&crate::config::PanicButton::default().shortcut);
        let expected = Combination {
            code: 0x23,
            modifiers: 0x1900,
        };
        assert_eq!(combination, Ok(expected), "the one it starts out with");
        assert_eq!(check(&shortcut("^~$@F19")).unwrap().modifiers, 0x1b00);
    }

    #[test]
    fn every_key_is_listed_once() {
        for (place, one) in KEYS.iter().enumerate() {
            let rest = &KEYS[place + 1..];
            assert!(
                rest.iter()
                    .all(|other| other.0 != one.0 && other.1 != one.1),
                "{}",
                one.0
            );
        }
    }
}

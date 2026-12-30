# Offstage

A menu bar app that keeps chosen apps out of Finder, Spotlight, Siri and the app launchers, and still lets you open them.

Click the ticket in the menu bar. **Applications** is a departures board of the apps you can hide. **Offstage** holds a ticket for each one you have hidden. An open app has a green dot, and its stub is torn off.

While an app is being moved, a ticket at the bottom of the popover gets printed from left to right. Wait to open the app until the stub says **Ready**. Apps that a schedule moves show up there too.

If the menu bar has no room for the ticket, open Offstage again from Applications. The popover then opens under the middle of the menu bar.

## My Stage

The third tab changes how Offstage looks and what it passes for.

- **Appearance** follows macOS, or stays light or dark.
- **Menu Bar Mask** swaps the ticket in the menu bar for another icon, with a matching name when you point at it. **Ghost** leaves an empty gap you can still click. If you can't find it, open Offstage again from Applications.
- **Decoy Mode** makes the popover open as something harmless. It locks again every time it closes.
- **Panic Button** hides the apps you choose and puts up a decoy when you press a shortcut, whichever app you are in.
- **Schedules** hide apps at set times, and can change the mask and Decoy Mode as well.

To get past a decoy, triple-click its title or press Cmd+Shift+O. To choose other keys, click the ones shown under Decoy Mode and press the new ones. They need Cmd, Ctrl or Option.

| Mask | Decoy | What it does |
| --- | --- | --- |
| Display | Display Calibration | The sliders move, but the screen doesn't change. **Undo** at the bottom, or Cmd+Z, takes back one move at a time |
| Awake | Prevent Sleep | Shows whether Vorssaint keeps your Mac awake. Without Vorssaint, the controls move but do nothing |
| Stats | CPU, GPU and memory | Shows the real numbers. The GPU is left out if macOS has no number for it |
| Clip, Default, Ghost | Quick Scratchpad | Keeps what you write, with bold, italic, underline, strikethrough and lists. Anything else in pasted text, such as colors and links, is left out |

### Right-click menu

Right-click the menu bar icon for a menu. It isn't there in Decoy Mode, when a right-click opens the decoy like any other click.

- **Turn On** or **Turn Off Schedule** switches the schedule you used last: the one that last began, or that you last added, edited or switched.
- **Enter Decoy Mode for 5 Minutes** turns Decoy Mode on, then off again by itself. If the decoy is open when the time is up, it stays until you close it. Switching Decoy Mode on or off in My Stage cancels the 5 minutes, and your choice stays.
- **Quit Offstage** quits without asking.

### Panic button

It is off until you switch it on. **Set Up** is where you choose the apps to hide, the mask and the decoy. The shortcut starts out as Ctrl+Option+Cmd+P.

When you press it:

- The popover closes, and the mask and decoy go up.
- The apps you chose go out of sight at once, and those that were open are asked to quit. Offstage never forces them, so one with unsaved work can still ask what to do. Its windows are kept out of sight for the first seconds, and it is hidden for good once it quits.
- For 30 seconds there is no way out. After that, your unlock shortcut works again, and so does triple-clicking the title unless you turned that off. Quitting Offstage doesn't end a panic.

Getting out brings back the apps the panic hid, the mask and Decoy Mode. Apps you hid yourself stay hidden. Apps that a schedule wants stay hidden for that schedule.

Offstage turns down a shortcut that is already used by macOS, including any you set up in System Settings, by another app for the whole Mac, or by the decoy. It checks again each time you open it, and says so under Panic Button if there is a clash. It can't see the shortcuts inside other apps' own menus. That is why it wants at least two of Cmd, Ctrl and Option, or one along with a function key.

**If you turned off triple-clicking and forgot the unlock shortcut**, quit Offstage with the power button in the decoy. Open `~/.offstage.noindex/config.json` in a text editor, change `"triple_click": false` to `true`, and open Offstage again.

### Vorssaint

If you have the Vorssaint app, the Awake decoy shows its Keep Awake: whether it is on, since when, and whether the display stays on too. While it is on, Offstage's own footer says **Awake**.

Offstage only looks. It asks macOS which apps keep the Mac awake, and has no way to turn Keep Awake on or off. It looks when you open the popover, then every 3 seconds until you close it. The time left isn't shown, because Vorssaint doesn't tell macOS.

### Schedules

A schedule hides its apps when it starts and brings them back when it ends. Apps you hid yourself stay hidden.

- **Preview** on its ticket turns a schedule on for 30 seconds, whatever the time is, so you can see what it does. Click the countdown to end it early.
- Offstage checks every 30 seconds, so apps can move up to 30 seconds late. It also checks as soon as your Mac wakes. It has to be open for both. If it was closed when a schedule ended, the apps come back the next time you open it.
- It never quits an app. One that is open is hidden once you quit it. One you opened from Offstage comes back once you quit it.
- An app you restore while its schedule is on is hidden again at the next check, unless it is open.
- If the end is earlier than the start, the schedule ends the next day. If they are the same, it runs for 24 hours. The days are the ones it starts on.
- When it ends, the mask and Decoy Mode go back to what they were before it started, even if you changed them in between.
- If two schedules are on at once and want different masks, the one higher in the list wins. The same goes for Decoy Mode.

## Set up

You need macOS 13.1 or later, Apple's command line tools, Rust, and the Tauri command line tool. Node is not needed.

```bash
xcode-select --install
```

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

```bash
cargo install tauri-cli --version "^2" --locked
```

## Build and install

Run these from this folder. To update later, quit Offstage and run them again.

```bash
cargo tauri build
```

```bash
scripts/sign.sh
```

```bash
ditto src-tauri/target/release/bundle/macos/Offstage.app /Applications/Offstage.app
```

```bash
open /Applications/Offstage.app
```

The power button at the bottom of the popover quits Offstage, after asking you first. Hidden apps stay hidden, and schedules stop until you open it again.

The info button opens the About popup, and the © button opens it at the copyright. Neither the buttons nor the popup appear in Decoy Mode.

To have it start with your Mac, add it under System Settings > General > Login Items.

While working on the code, `cargo tauri dev` runs it without installing anything.

## Signing

macOS remembers the App Management permission by who signed the app. Unsigned builds each count as a new app, so you would have to allow every one. `scripts/sign.sh` signs with a free certificate of your own, so you allow it once.

The first run creates the certificate, `Offstage Local Signing`, in your login keychain. macOS then asks whether `codesign` may use its key. Enter your Mac password and choose **Always Allow**.

To make the certificate by hand instead, open Keychain Access and choose Certificate Assistant > Create a Certificate from its menu. Name it `Offstage Local Signing`, with identity type **Self-Signed Root** and certificate type **Code Signing**. The script will find it and use it.

## When an app can't be moved

**macOS blocked the move.** Click **Open Settings** in the banner and turn on Offstage under App Management.

**The app belongs to another account.** Apps from the App Store and from installers often belong to the system. App Management doesn't help with those. The banner shows a command that makes the app yours, such as:

```bash
sudo chown $USER '/Applications/Example.app'
```

An app store or updater may take the app back later.

## How it works

Hiding an app:

1. quits it if it is open, after asking you first. It quits the same way the Dock does it, so the app can still offer to save
2. moves it to `~/.offstage.noindex/`, where the dot hides it from Finder and `.noindex` keeps Spotlight out
3. notes where it came from in `~/.offstage.noindex/.manifest.json`
4. removes it, and any helper apps inside it, from Launch Services

Your My Stage settings and the scratchpad's text are in `~/.offstage.noindex/config.json`.

Launching a hidden app puts it back into Launch Services while it is open. Offstage checks every 3 seconds and removes it again once it quits.

Restoring moves the app back to where it came from and registers it again. The app has to be closed for that.

Moving takes well under a second, even for large apps, because the app's files stay where they are on the disk. Waiting for an open app to quit can take longer.

**If you ever stop using Offstage**, restore your apps first. If it is already gone, choose Go > Go to Folder in Finder, enter `~/.offstage.noindex`, and drag the apps back to Applications.

## What it doesn't do

- It hides apps. It doesn't lock them: anyone who knows the folder can still open them.
- Decoy Mode isn't a lock either. Offstage keeps its own name in Applications and Activity Monitor.
- An app you kept in the Dock stays there. Remove it from the Dock yourself.
- Apple's own apps are left out of the list.
- Apps more than one folder deep in Applications are left out too.
- Some apps complain or stop updating when they run from outside Applications.
- A hidden app shows up in Spotlight and Siri again while it is open.

## Files

```
Offstage/
├── LICENSE
├── README.md
├── scripts/
│   └── sign.sh                    signs the built app with your own certificate
├── src/                           the popover, embedded in the app when it is built
│   ├── index.html
│   ├── styles.css
│   ├── main.js                    the lists, the tabs, and locking
│   ├── my-stage.js                the My Stage tab
│   ├── panic.js                   its panic button, and the form for it
│   ├── schedules.js               its schedules, and the form for them
│   ├── picker.js                  the board in both forms for choosing apps
│   ├── moves.js                   the ticket that shows how far apps have been moved
│   ├── awake.js                   what Vorssaint is doing, in words
│   ├── shortcut.js                names, recognises and records shortcuts
│   ├── decoy.js                   the decoys
│   ├── notes.js                   the scratchpad and its formatting
│   ├── config.js                  loads and saves the settings
│   ├── flaps.js                   the letters of the departures board
│   └── paper.js                   prints and cuts the tickets
└── src-tauri/
    ├── Cargo.toml                 Rust dependencies
    ├── build.rs
    ├── tauri.conf.json            name, bundle ID, window and bundle settings
    ├── Info.plist                 keeps the app out of the Dock
    ├── capabilities/default.json  what the popover may ask Tauri for
    ├── icons/                     app icon
    │   └── masks/                 menu bar icons, 22 points high at double resolution
    └── src/
        ├── main.rs
        ├── awake.rs               asks macOS whether Vorssaint keeps the Mac awake
        ├── config.rs              what config.json holds, and its tests
        ├── gpu.rs                 asks macOS how busy the graphics chip is
        ├── hotkey.rs              the panic shortcut, and whether it is free
        └── lib.rs                 the backend and its tests
```

Run the tests with `cargo test` in `src-tauri`. They use temporary folders and never touch your apps.

## License

MIT. See [LICENSE](LICENSE).

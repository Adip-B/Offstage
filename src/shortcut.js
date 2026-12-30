// The keys that get past a decoy and those of the panic button: naming them, recognising them, and
// recording new ones.

const { invoke } = window.__TAURI__.core;

const MODIFIERS = [
  ["ctrlKey", "ctrl", "Ctrl"],
  ["altKey", "alt", "Option"],
  ["shiftKey", "shift", "Shift"],
  ["metaKey", "meta", "Cmd"],
];

/** The keys that have a name rather than a character. */
const NAMES = { " ": "Space", arrowup: "Up", arrowdown: "Down", arrowleft: "Left", arrowright: "Right" };

/** With only Cmd, these already do something in Offstage or in any text field. */
const TAKEN = new Set("acvxzwqh");

/** Writes a shortcut out, as in "Cmd + Shift + O". */
export function nameOf(shortcut, plus = " + ") {
  // Cmd comes first when it is there, as in the way people say it.
  const held = MODIFIERS.filter(([, name]) => shortcut[name]).map(([, , label]) => label);
  if (shortcut.meta) held.unshift(held.pop());
  const { key } = shortcut;
  const label = NAMES[key] ?? key[0].toUpperCase() + key.slice(1);
  return [...held, label].join(plus);
}

/** The shortcut that a key press stands for, or null while only modifiers are down. */
function read(event) {
  if (["Shift", "Control", "Alt", "Meta", "CapsLock", "Fn"].includes(event.key)) return null;
  // Shift and Option change what a key types, so with those down it goes by the key itself.
  const plain = /^(?:Key|Digit)(.)$/.exec(event.code)?.[1];
  const shortcut = { key: ((event.shiftKey || event.altKey) && plain) || event.key };
  shortcut.key = shortcut.key.toLowerCase();
  for (const [down, name] of MODIFIERS) shortcut[name] = event[down];
  return shortcut;
}

export function matches(event, shortcut) {
  const pressed = read(event);
  return pressed !== null && Object.keys(pressed).every((part) => pressed[part] === shortcut[part]);
}

/** Whether two shortcuts are the same keys. */
export const isSame = (one, other) =>
  one.key === other.key && MODIFIERS.every(([, name]) => one[name] === other[name]);

/**
 * Turns `button` into a recorder. A click makes it listen for the next shortcut, which goes to
 * `onRecorded` along with the name of its key. That may answer with a few words on why it can't have
 * the shortcut, and then the user gets to try another. Escape, a second click or leaving the popover
 * calls it off. `onStop` is called whichever way it ends.
 */
export function setUpRecorder(button, current, onRecorded, onStop) {
  let isRecording = false;

  const show = (text) => (button.lastElementChild.textContent = text);
  const stop = () => {
    isRecording = false;
    button.classList.remove("recording");
    document.removeEventListener("keydown", listen, true);
    pausePanicButton(false);
    show(nameOf(current()));
    onStop?.();
  };

  async function listen(event) {
    // Nothing else may act on these keys, or Escape would close the popover.
    event.preventDefault();
    event.stopPropagation();
    if (event.key === "Escape") return stop();
    const shortcut = read(event);
    if (!shortcut) return;
    const { meta, ctrl, alt, shift, key } = shortcut;
    if (!meta && !ctrl && !alt) return show("Add Cmd, Ctrl or Option");
    if (meta && !ctrl && !alt && !shift && TAKEN.has(key)) {
      return show(`${nameOf(shortcut)} is taken`);
    }
    const refusal = await onRecorded(shortcut, event.code);
    if (!isRecording) return;
    if (refusal) show(refusal);
    else stop();
  }

  button.addEventListener("click", () => {
    if (isRecording) return stop();
    isRecording = true;
    button.classList.add("recording");
    show("Press keys...");
    pausePanicButton(true);
    document.addEventListener("keydown", listen, true);
  });
  window.addEventListener("blur", () => isRecording && stop());
  show(nameOf(current()));
}

/** Otherwise recording the panic button's own shortcut would set it off. */
function pausePanicButton(isPaused) {
  invoke("pause_panic_button", { isPaused }).catch(console.error);
}

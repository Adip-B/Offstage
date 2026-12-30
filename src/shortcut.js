// The keys that get past a decoy: naming them, recognising them, and recording new ones.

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

/**
 * Turns `button` into a recorder. A click makes it listen for the next shortcut, which goes to
 * `onRecorded`. Escape, a second click or leaving the popover calls it off.
 */
export function setUpRecorder(button, current, onRecorded) {
  let isRecording = false;

  const show = (text) => (button.lastElementChild.textContent = text);
  const stop = () => {
    isRecording = false;
    button.classList.remove("recording");
    document.removeEventListener("keydown", listen, true);
    show(nameOf(current()));
  };

  function listen(event) {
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
    onRecorded(shortcut);
    stop();
  }

  button.addEventListener("click", () => {
    if (isRecording) return stop();
    isRecording = true;
    button.classList.add("recording");
    show("Press keys...");
    document.addEventListener("keydown", listen, true);
  });
  window.addEventListener("blur", () => isRecording && stop());
  show(nameOf(current()));
}

// The panic button on the My Stage tab: its ticket, and the form that says what it does.
//
// The backend hears its shortcut, does what is asked, and decides when there is a way out again.

import { config } from "./config.js";
import { printTicket } from "./paper.js";
import { createPicker } from "./picker.js";
import { isSame, nameOf, setUpRecorder } from "./shortcut.js";

const { invoke } = window.__TAURI__.core;

const $ = (selector) => document.querySelector(selector);

const toggle = $("#panic-button");
const form = $("#panic-form");
const fields = form.elements;
const picker = createPicker(form.querySelector(".picker"));

let isOpen = false;
/** Why the panic button can't have its shortcut, if so. */
let trouble = null;
/** Called after the form has opened or closed. */
let onChange;

/** The form, for the popover to show and to step out of. */
export const panicForm = {
  element: form,
  isOpen: () => isOpen,
  close() {
    isOpen = false;
    onChange();
    $("#set-up-panic").focus();
  },
  stepBack() {
    if (!picker.clearFilter()) panicForm.close();
  },
};

/** `listApps` returns every app there is, as `{ name, path }`. */
export function setUpPanic({ listApps, redraw, onProblem }) {
  onChange = redraw;
  showPanicButton();

  toggle.addEventListener("change", () => save({ enabled: toggle.checked }));
  setUpRecorder(
    $("#panic-shortcut"),
    () => config.panic_button.shortcut,
    async (keys, code) => {
      if (isSame(keys, config.unlock_shortcut)) return "Unlocks the decoy";
      const refusal = await save({ shortcut: { ...keys, code } });
      return refusal && "Try another";
    },
    // Whatever was wrong with one that was turned down doesn't matter any more.
    async () => showPanicButton(await invoke("get_panic_problem")),
  );

  $("#set-up-panic").addEventListener("click", () => openForm(listApps()));
  fields.triple.addEventListener("change", describeWayOut);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const refusal = await save({
      apps: picker.read(),
      mask: fields.mask.value || null,
      decoy: fields.decoy.value || null,
      triple_click: fields.triple.checked,
    });
    onProblem(refusal);
    if (!refusal) panicForm.close();
  });
}

/** Saves these changes, unless the backend turns them down. Resolves to why it did, or to null. */
async function save(changes) {
  const panic_button = { ...config.panic_button, ...changes };
  try {
    await invoke("save_config", { changes: { panic_button } });
    config.panic_button = panic_button;
    trouble = null;
  } catch (reason) {
    trouble = reason;
  }
  showPanicButton();
  return trouble;
}

/** Brings the ticket up to date. `problem` is what the backend says keeps the shortcut from working. */
export function showPanicButton(problem = trouble) {
  trouble = problem;
  const { enabled, apps, mask, decoy } = config.panic_button;
  toggle.checked = enabled;
  const count = `${apps.length} ${apps.length === 1 ? "app" : "apps"}`;
  const name = fields.decoy.querySelector(`[value="${decoy ?? mask ?? ""}"]`)?.text;
  const screen = decoy || mask ? `the ${name ?? "Clip"} decoy` : "a decoy";
  $("#panic-note").textContent = apps.length
    ? `Hides ${count} and shows ${screen}`
    : `Shows ${screen} from any app`;
  $("#panic-hint").textContent =
    trouble?.message ?? "Locks for 30 seconds. After that, unlock as usual.";
}

function openForm(apps) {
  isOpen = true;
  onChange();
  const { apps: chosen, mask, decoy, triple_click } = config.panic_button;
  fields.mask.value = mask ?? "";
  fields.decoy.value = decoy ?? "";
  fields.triple.checked = triple_click;
  picker.fill(apps, chosen);
  describeWayOut();
  form.closest("main").scrollTop = 0;
  printTicket($(".form-actions"), "Panic");
  form.querySelector("[type=search]").focus();
}

function describeWayOut() {
  const keys = nameOf(config.unlock_shortcut, "+");
  $("#panic-way-out").textContent = fields.triple.checked
    ? `${keys} does too. Neither works for the first 30 seconds.`
    : `Only ${keys} will, after 30 seconds. Don't forget it.`;
}

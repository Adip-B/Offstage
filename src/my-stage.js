// The My Stage tab: the theme, the menu bar icon and Decoy Mode. The panic button is in panic.js, and
// the schedules are in schedules.js.

import { changeConfig, config } from "./config.js";
import { isSame, nameOf, setUpRecorder } from "./shortcut.js";

const { invoke } = window.__TAURI__.core;

const themes = document.querySelector("#themes");
const masks = document.querySelector("#masks");
const maskHint = document.querySelector("#mask-hint");
const decoyMode = document.querySelector("#decoy-mode");
const wayOut = document.querySelector("#way-out");
const systemIsDark = matchMedia("(prefers-color-scheme: dark)");

/** Wires up the settings, and passes anything that goes wrong with them to `onProblem`. */
export function setUpMyStage(onProblem) {
  applyTheme();
  showSettings();

  // The window's own theme decides what this reports, so it also changes after `set_theme`.
  systemIsDark.addEventListener("change", applyTheme);

  themes.addEventListener("change", ({ target }) => {
    const saved = changeConfig({ theme: target.value });
    applyTheme();
    // The glass behind the page has a theme of its own.
    Promise.all([saved, invoke("set_theme", { theme: target.value })]).catch(onProblem);
  });
  masks.addEventListener("change", ({ target }) => {
    const masked = invoke("set_tray_mask", { preset: target.value });
    Promise.all([masked, changeConfig({ mask_preset: target.value })]).catch(onProblem);
  });
  decoyMode.addEventListener("change", () => {
    changeConfig({ decoy_enabled: decoyMode.checked }).catch(onProblem);
  });
  setUpRecorder(
    document.querySelector("#shortcut"),
    () => config.unlock_shortcut,
    (shortcut) => {
      if (isSame(shortcut, config.panic_button.shortcut)) return "Is for panic";
      changeConfig({ unlock_shortcut: shortcut }).catch(onProblem);
      showSettings();
    },
  );
}

/** Sets every control to the saved settings, which a schedule can change too. */
export function showSettings() {
  themes.querySelector(`[value="${config.theme}"]`).checked = true;
  masks.querySelector(`[value="${config.mask_preset}"]`).checked = true;
  maskHint.textContent = config.before_schedule.mask_preset
    ? "A schedule changed this. Yours returns when it ends."
    : "Ghost is invisible. Click its gap, or open Offstage again.";
  decoyMode.checked = config.decoy_enabled;
  wayOut.textContent = `Triple-click header or ${nameOf(config.unlock_shortcut, "+")} to unlock`;
}

function applyTheme() {
  const system = systemIsDark.matches ? "dark" : "light";
  document.documentElement.dataset.theme = config.theme === "auto" ? system : config.theme;
}

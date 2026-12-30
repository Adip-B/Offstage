// What My Stage remembers. The backend keeps it in config.json.

const { invoke } = window.__TAURI__.core;

/** The settings, once `loadConfig` has filled them in. Change them through `changeConfig`. */
export const config = {};

export async function loadConfig() {
  Object.assign(config, await invoke("get_config"));
}

/** Whether the popover opens on a decoy. */
export const isDecoy = () => Boolean(config.panicking) || config.decoy_enabled;

/** The mask whose decoy that is. */
export function decoyMask() {
  const { panicking, panic_button, mask_preset } = config;
  return (panicking && (panic_button.decoy ?? panic_button.mask)) || mask_preset;
}

/** Sends only what changed, because a schedule may have changed something else in the meantime. */
export function changeConfig(changes) {
  Object.assign(config, changes);
  return invoke("save_config", { changes });
}

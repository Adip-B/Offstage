// What My Stage remembers. The backend keeps it in config.json.

const { invoke } = window.__TAURI__.core;

/** The settings, once `loadConfig` has filled them in. Change them through `changeConfig`. */
export const config = {};

export async function loadConfig() {
  Object.assign(config, await invoke("get_config"));
}

/** Sends only what changed, because a schedule may have changed something else in the meantime. */
export function changeConfig(changes) {
  Object.assign(config, changes);
  return invoke("save_config", { changes });
}

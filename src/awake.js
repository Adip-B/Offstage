// Whether Vorssaint, another menu bar app, keeps the Mac awake. There is only looking here. Turning
// it on or off is done in Vorssaint.

const { invoke } = window.__TAURI__.core;

const LOOK_AGAIN = 3000;

/** What Vorssaint was doing at the last look, or null if this Mac doesn't have it. */
export let keepAwake = null;
let timer;

export async function lookAtKeepAwake() {
  keepAwake = await invoke("get_keep_awake");
}

/** Looks now and every few seconds, and calls `show` each time. */
export function watchKeepAwake(show) {
  const look = () => lookAtKeepAwake().then(show, console.error);
  stopWatching();
  timer = setInterval(() => document.hidden || look(), LOOK_AGAIN);
  look();
}

/** For while nobody can see the window. */
export function stopWatching() {
  clearInterval(timer);
}

export const clock = (time) => time.toTimeString().slice(0, 5);

/** When it began: a time if that was today, with the day if it wasn't. */
export function began() {
  const start = new Date(keepAwake.since);
  const days = (new Date().setHours(0, 0, 0, 0) - new Date(start).setHours(0, 0, 0, 0)) / 864e5;
  if (days <= 0) return clock(start);
  const day = days < 7 ? { weekday: "short" } : { day: "numeric", month: "short" };
  return `${start.toLocaleDateString("en-GB", day)} ${clock(start)}`;
}

/** How long it has been on, such as "7 h 12 min". */
export function lasted() {
  const minutes = Math.max(0, Math.floor((Date.now() - keepAwake.since) / 60_000));
  const [days, hours] = [Math.floor(minutes / 1440), Math.floor(minutes / 60) % 24];
  if (days) return `${days} d ${hours} h`;
  return hours ? `${hours} h ${minutes % 60} min` : `${minutes} min`;
}

export function describeKeepAwake() {
  if (!keepAwake.is_on) return "Keep Awake is off in Vorssaint";
  return `Kept awake by Vorssaint${keepAwake.since ? ` since ${began()}` : ""}`;
}

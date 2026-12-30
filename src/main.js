import {
  describeKeepAwake,
  keepAwake,
  lookAtKeepAwake,
  stopWatching,
  watchKeepAwake,
} from "./awake.js";
import { config, decoyMask, isDecoy, loadConfig } from "./config.js";
import {
  dropDecoy,
  isRaisedFor,
  raiseDecoy,
  restDecoy,
  setUpDecoy,
  showKeepAwake,
  wakeDecoy,
} from "./decoy.js";
import { setFlaps } from "./flaps.js";
import { drawMoves, finishMoves, followMoves, hasMoves, movingAction } from "./moves.js";
import { setUpMyStage, showSettings } from "./my-stage.js";
import { panicForm, setUpPanic, showPanicButton } from "./panic.js";
import { printTicket } from "./paper.js";
import { renderSchedules, scheduleForm, setUpSchedules } from "./schedules.js";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (selector) => document.querySelector(selector);

const tabs = [$("#offstage"), $("#applications"), $("#my-stage")];
const panel = $("#panel");
const list = $(".list");
const search = $(".search input");
const banner = $(".banner");
const settings = $(".settings");
const dialog = $('[role="alertdialog"]');
const about = $("#about");
const yesButton = $('.stub[value="yes"]');
const forms = [scheduleForm, panicForm];

const ACTIONS = {
  launch: { label: "Launch", command: "launch_hidden_app", args: (app) => ({ appName: app.name }) },
  restore: { label: "Restore", command: "restore_app", args: (app) => ({ appName: app.name }) },
  hide: {
    label: "Hide",
    command: "hide_app",
    args: (app, mayQuit) => ({ appPath: app.path, mayQuit }),
  },
};

/** The apps on each tab that lists some, by tab id. */
let apps = { offstage: [], applications: [] };
/** The schedules that are on, with what keeps them from hiding all of their apps. */
let activeSchedules = [];
/** Whether one of them is only a preview. */
let isPreviewing = false;
/** The trouble a schedule had that was last shown, so that it isn't shown again and again. */
let reported;
let activeTab = "offstage";
/** Whether a decoy is up, with everything else out of sight. */
let isLocked = true;
/** Settles once the window can't be seen. */
let concealed;
/** Whether the window would still show what was in it before the last swap. */
let isOutdated;
/** Goes up with every swap and every opening, so that only the latest one shows the window. */
let presentations = 0;
/** Which action the user started for each app, by path, until it is over. */
const busy = new Map();

/** What an app is in the middle of, whether the user or a schedule started it. */
const doing = (app) => busy.get(app.path) ?? movingAction(app.path);

async function refresh() {
  const [offstage, applications, active, panicProblem] = await Promise.all([
    invoke("list_hidden_apps"),
    invoke("list_installed_apps"),
    invoke("get_active_schedules"),
    invoke("get_panic_problem"),
  ]);
  apps = { offstage, applications };
  activeSchedules = active;
  showPanicButton(panicProblem);
  render();

  const problem = active.find((schedule) => schedule.problem)?.problem;
  if (problem && problem.message !== reported) showProblem(problem);
  reported = problem?.message;
}

/** Shows how far moves are, and which apps can be opened again. */
async function showMoves(moves) {
  const { hasJoined, hasLeft } = followMoves(moves);
  if (hasJoined) render();
  else if (!$("#moves").hidden) drawMoves();
  if (!hasLeft) return;
  // Only now, because the lists would still show an app where it was before.
  await refresh();
  const isStillThere = (path) => Object.values(apps).flat().some((app) => app.path === path);
  finishMoves(isStillThere, render);
  render();
}

function render() {
  // Closing the dialog returns focus to the button that opened it, so leave that button in place.
  if (dialog.open || isLocked) return;

  const listsApps = activeTab in apps;
  const form = listsApps ? undefined : openForm();
  settings.hidden = listsApps || Boolean(form);
  for (const { element } of forms) element.hidden = element !== form?.element;
  $(".form-actions").hidden = !form;
  if (form) $("#save-form").setAttribute("form", form.element.id);
  $("#moves").hidden = Boolean(form) || !hasMoves();
  $("footer").hidden = Boolean(form) || hasMoves();
  if (!$("#moves").hidden) drawMoves();
  $(".search").hidden = !listsApps;

  const query = search.value.trim().toLocaleLowerCase();
  const shown = (apps[activeTab] ?? []).filter((app) =>
    app.name.toLocaleLowerCase().includes(query),
  );

  // Rows are rebuilt from scratch, so put keyboard focus back where it was.
  const focused = list.contains(document.activeElement) && {
    path: document.activeElement.closest(".row").dataset.path,
    action: document.activeElement.dataset.action,
  };
  list.classList.remove("arriving");
  list.replaceChildren(...shown.map(createRow));
  for (const ticket of list.querySelectorAll(".ticket")) {
    const name = ticket.querySelector(".name");
    name.classList.toggle("wraps", name.offsetHeight > 30);
    printTicket(ticket, name.textContent);
  }
  // Measured only now, because rows of the departures board change the width of the panel.
  if (!settings.hidden) {
    for (const ticket of settings.querySelectorAll(".choices, .feature")) {
      printTicket(ticket, ticket.id || ticket.querySelector(".name").textContent);
    }
    renderSchedules(activeSchedules);
  }
  if (focused) {
    const row = [...list.children].find((item) => item.dataset.path === focused.path);
    (row?.querySelector(`[data-action="${focused.action}"]`) ?? search).focus();
  }

  const nothingHidden = activeTab === "offstage" && apps.offstage.length === 0;
  $(".vacant").hidden = !nothingHidden;
  $(".no-match").hidden = !listsApps || nothingHidden || shown.length > 0;
  $(".no-match").textContent = query
    ? `No apps match “${search.value.trim()}”.`
    : "No third-party apps in your Applications folders.";

  const count = apps.offstage.length;
  const isOn = isPreviewing ? ", preview on" : ", schedule active";
  const also = activeSchedules.length ? isOn : "";
  $(".status").textContent = `${count || "No"} ${count === 1 ? "app" : "apps"} offstage${also}`;
}

/** The form that is open in place of the settings, if any. */
const openForm = () => forms.find((form) => form.isOpen());

function createRow(app, place) {
  const row = $(`#${activeTab}-row`).content.firstElementChild.cloneNode(true);
  row.dataset.path = app.path;
  row.dataset.doing = doing(app) ?? "";
  row.style.setProperty("--place", place);

  row.title = app.original_path ?? app.path;
  row.querySelector(".name").textContent = app.name;

  if (activeTab === "offstage") {
    fillInTicket(row, app);
  } else {
    const [name, action] = row.querySelectorAll(".flaps");
    setFlaps(name, app.name, 22);
    setFlaps(action, doing(app) ? "Hiding" : "Hide", 6);
  }

  for (const button of row.querySelectorAll("button")) {
    button.setAttribute("aria-label", `${ACTIONS[button.dataset.action].label} ${app.name}`);
    // Not `disabled`, which would drop keyboard focus.
    if (doing(app)) button.setAttribute("aria-disabled", "true");
  }
  return row;
}

/** An app that is open has a cream ticket with its stub torn off. The rest are orange and whole. */
function fillInTicket(ticket, app) {
  ticket.classList.toggle("torn", app.is_running);
  ticket.querySelector(".card").dataset.stock = app.is_running ? "cream" : "orange";
  ticket.querySelector(".stub").dataset.initial = [...app.name][0].toUpperCase();

  // The vault sits in the home folder, so its path shows which part to shorten to "~".
  const home = app.path.slice(0, app.path.indexOf("/.offstage.noindex/"));
  const folder = app.original_path
    .slice(0, app.original_path.lastIndexOf("/"))
    .replace(home, "~")
    .replace(/\.localized$/, "");
  const schedule = config.schedules.find(({ id }) => id === app.hidden_by_schedule);
  const returns = schedule ? `Returns at ${schedule.end_time}` : `Returns to ${folder}`;
  ticket.querySelector(".running").hidden = !app.is_running;
  ticket.querySelector(".note :last-child").textContent = app.is_running ? "Open now" : returns;
  ticket.querySelector('[data-action="restore"]').title = `Restore to ${folder}`;
}

function selectTab(tab) {
  // The card folds over from the side of the tab that was open.
  const cameFrom = tabs.findIndex((other) => other.id === activeTab);
  tab.dataset.hinge = cameFrom < tabs.indexOf(tab) ? "left" : "right";
  activeTab = tab.id;
  for (const other of tabs) {
    other.setAttribute("aria-selected", String(other === tab));
    other.tabIndex = other === tab ? 0 : -1;
  }
  tab.parentElement.classList.add("turned");
  panel.setAttribute("aria-labelledby", tab.id);
  panel.scrollTop = 0;
  render();
  list.classList.toggle("arriving", activeTab === "applications");
}

async function run(action, app, mayQuit = false) {
  if (doing(app)) return;
  const { command, args } = ACTIONS[action];
  busy.set(app.path, action);
  showProblem(null);
  render();
  let problem;
  try {
    await invoke(command, args(app, mayQuit));
  } catch (reason) {
    problem = reason;
  }
  busy.delete(app.path);
  await refresh();

  if (problem?.needs_quit) {
    const mayQuit = await confirm({
      question: `Quit ${app.name} and hide it?`,
      advice: "It is open right now. Save your work in it before you continue.",
      yes: "Quit and Hide",
      design: app.name,
    });
    if (mayQuit) run(action, app, true);
  } else if (problem) {
    showProblem(problem);
  }
}

/**
 * Asks for a yes. Anything but a click on the button for it means no. Only the decoy itself may ask
 * something `onDecoy`, and it can't be asked anything else.
 */
function confirm({ question, advice, yes, design, onDecoy = false }) {
  // Open only when two apps were clicked at almost the same moment. One answer can't cover both.
  // And a decoy may have gone up since the click.
  if (dialog.open || isLocked !== onDecoy) return false;
  $("#question").textContent = question;
  $("#advice").textContent = advice;
  yesButton.lastChild.data = yes;
  // Escape leaves the previous answer in place.
  dialog.returnValue = "";
  dialog.showModal();
  printTicket($("dialog form"), design);
  return new Promise((resolve) => {
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "yes"), { once: true });
  });
}

async function quit() {
  const hasSchedules = config.schedules.some(({ enabled }) => enabled);
  let advice = "It leaves the menu bar until you open it again.";
  if (hasSchedules) advice = "Hidden apps stay hidden. Schedules stop until you open it again.";
  else if (apps.offstage.length) advice = "Hidden apps stay hidden. Open it again to restore them.";
  if (await confirm({ question: "Quit Offstage?", advice, yes: "Quit", design: "Quit" })) {
    invoke("quit");
  }
}

/** Asks in the decoy's name, without a word about hidden apps. */
async function quitDecoy(name) {
  const mayQuit = await confirm({
    question: `Quit ${name}?`,
    advice: "It leaves the menu bar until you open it again.",
    yes: "Quit",
    design: "Quit",
    onDecoy: true,
  });
  if (mayQuit) invoke("quit");
}

function showProblem(problem) {
  banner.hidden = !problem;
  if (!problem) return;
  banner.querySelector("p").textContent = problem.message ?? String(problem);
  $("#open-settings").hidden = !problem.needs_app_management;
  banner.querySelector(".card").dataset.torn = problem.needs_app_management ? "bottom" : "";
  if (!isLocked) printTicket(banner, "Notice");
}

/** Swaps Offstage for its decoy, or back. The window can't be seen from then until `present`. */
function setLocked(locked) {
  // They belong to what was there before.
  dialog.close();
  about.close();
  isLocked = locked;
  isOutdated = true;
  presentations++;
  concealed = invoke("conceal");
  $("#backstage").hidden = locked;
  if (locked) {
    // Coming back would play the last change of tabs again.
    $(".tabs").classList.remove("turned");
    raiseDecoy(decoyMask());
    return;
  }
  dropDecoy();
  printTicket($(".tabs"), "Tabs");
  if (!banner.hidden) printTicket(banner, "Notice");
  render();
}

/** Puts what belongs in the popover there, for the next time it opens. Returns whether it had to. */
function settle() {
  const isRight = isDecoy() ? isRaisedFor(decoyMask()) : !isLocked;
  if (!isRight) setLocked(isDecoy());
  return !isRight;
}

/** Swaps the decoy for Offstage, if this is a way out. After a panic it may not be, or not yet. */
async function unlock(byTripleClick) {
  if (config.panicking) {
    // Nothing shows that it was refused, because that would give the decoy away.
    const after = await invoke("end_panic", { byTripleClick });
    if (!after) return;
    Object.assign(config, after.config);
    showSettings();
    showProblem(after.problem);
  }
  setLocked(false);
  present();
}

/**
 * Shows the window, but not before it has drawn what is in it now. A page that was hidden takes a
 * few frames to draw again, and until then macOS shows its last picture.
 */
async function present() {
  const presentation = ++presentations;
  watchKeepAwake(showAwake);
  if (isLocked) wakeDecoy();
  else focusFirst();
  await concealed;
  if (isOutdated) await nextFrame();
  if (presentation !== presentations) return;
  isOutdated = false;
  await invoke("reveal");
}

/** Resolves once a frame has been drawn. */
function nextFrame() {
  const { port1, port2 } = new MessageChannel();
  return new Promise((resolve) => {
    port1.onmessage = resolve;
    // This runs just before the frame is drawn, and the message arrives just after.
    requestAnimationFrame(() => port2.postMessage(null));
  });
}

/** Shows what Vorssaint is doing, on the decoy for it and in the footer. */
function showAwake() {
  showKeepAwake();
  const note = $(".awake-note");
  note.hidden = !keepAwake?.is_on;
  if (!note.hidden) note.title = describeKeepAwake();
}

/** Opens the About popup, scrolled down this far. The copyright is at the end. */
function openAbout(scrollTop) {
  about.showModal();
  const manifesto = about.querySelector(".manifesto");
  manifesto.scrollTop = Math.min(scrollTop, manifesto.scrollHeight);
  printTicket(about.querySelector(".colophon"), "About");
}

function focusFirst() {
  if (!isLocked && activeTab in apps) search.focus();
}

for (const tab of tabs) {
  tab.addEventListener("click", () => selectTab(tab));
  tab.addEventListener("keydown", (event) => {
    if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
    const step = event.key === "ArrowLeft" ? -1 : 1;
    const other = tabs.at((tabs.indexOf(tab) + step) % tabs.length);
    selectTab(other);
    other.focus();
  });
}

list.addEventListener("click", (event) => {
  const button = event.target.closest("button[data-action]");
  if (!button) return;
  const { path } = button.closest(".row").dataset;
  const app = apps[activeTab].find((candidate) => candidate.path === path);
  if (app) run(button.dataset.action, app);
});

search.addEventListener("input", () => {
  panel.scrollTop = 0;
  render();
});

$("#open-settings").addEventListener("click", () => {
  invoke("open_app_management_settings").catch(showProblem);
});
$("#dismiss").addEventListener("click", () => showProblem(null));
$("#quit").addEventListener("click", quit);
$("#open-about").addEventListener("click", () => openAbout(0));
$("#open-copyright").addEventListener("click", () => openAbout(Infinity));
$("#cancel-form").addEventListener("click", () => openForm().close());
about.addEventListener("click", ({ target }) => {
  // What is around the pane counts as the dialog itself.
  if (target === about || target.closest("button")) about.close();
});
$("#test-decoy").addEventListener("click", () => {
  setLocked(true);
  present();
});

dialog.addEventListener("close", render);
yesButton.addEventListener("click", (event) => {
  // The second half of a double-click on Hide can land here.
  if (event.detail > 1) event.preventDefault();
});

document.addEventListener("keydown", (event) => {
  // The menu's own Close Window does nothing here, because the popover has no close button.
  if (event.metaKey && event.key === "w") {
    event.preventDefault();
    invoke("close_popover");
    return;
  }
  // Dialogs close themselves.
  if (event.key !== "Escape" || dialog.open || about.open) return;
  event.preventDefault();
  if (search.value && !isLocked && activeTab in apps) {
    search.value = "";
    render();
  } else if (!isLocked && activeTab === "my-stage" && openForm()) {
    openForm().stepBack();
  } else {
    invoke("close_popover");
  }
});

// The web view's own menu offers Reload, which has no place here.
document.addEventListener("contextmenu", (event) => {
  if (!event.target.closest("[type=search], #notes")) event.preventDefault();
});

window.addEventListener("focus", focusFirst);
window.addEventListener("blur", () => {
  dialog.close();
  about.close();
});

listen("apps-changed", refresh);
listen("moves-changed", ({ payload }) => showMoves(payload));

await Promise.all([loadConfig(), lookAtKeepAwake().catch(console.error)]);
setUpMyStage(showProblem);
const listApps = () => [
  ...apps.applications.map(({ name, path }) => ({ name, path })),
  ...apps.offstage.map((app) => ({ name: app.name, path: app.original_path })),
];
setUpPanic({ listApps, redraw: render, onProblem: showProblem });
setUpSchedules({ listApps, confirm, redraw: render, onProblem: showProblem });
setUpDecoy({ unlock, quit: quitDecoy });
setLocked(isDecoy());
listen("lock-decoy", () => {
  restDecoy();
  stopWatching();
  settle();
});
listen("opened", async () => {
  // A schedule may have changed what belongs here since it closed. Nothing can be seen until then.
  await loadConfig();
  settle();
  present();
});
listen("panic", ({ payload }) => {
  Object.assign(config, payload);
  restDecoy();
  settle();
});
listen("schedule-state-changed", async () => {
  await loadConfig();
  showSettings();
  const preview = (await invoke("get_active_schedules")).find((one) => one.preview_until);
  const hasChanged = isPreviewing !== Boolean(preview);
  isPreviewing = Boolean(preview);
  await refresh();
  if (!hasChanged) return;
  // A preview shows its decoy straight away, and takes it down again.
  const schedule = config.schedules.find(({ id }) => id === preview?.id);
  const isAboutDecoy = preview ? schedule?.override_decoy : isLocked;
  if (isAboutDecoy && settle() && document.hasFocus()) present();
});
// In case it was opened before this was ready.
present();
refresh();
invoke("repeat_moves");

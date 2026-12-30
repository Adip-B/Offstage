// The harmless panels that Decoy Mode shows in place of Offstage. They are made of the same tickets
// and boards, but never say what they are for.
//
// The scratchpad and the readout are real, and so is the Awake panel on a Mac that has Vorssaint,
// though only to look at. The other controls just move.

import { began, clock, describeKeepAwake, keepAwake, lasted } from "./awake.js";
import { config } from "./config.js";
import { setFlaps } from "./flaps.js";
import { countCharacters, focusNotes, setUpNotes } from "./notes.js";
import { printTicket } from "./paper.js";
import { matches } from "./shortcut.js";

const { invoke } = window.__TAURI__.core;

const decoy = document.querySelector("#decoy");
const $ = (selector) => decoy.querySelector(selector);
const panels = [...decoy.querySelectorAll("section")];
const title = $("h1");
const status = $(".status");
const awake = $("#awake");
const undo = $("#undo");

const GIGABYTE = 2 ** 30;
/** The boards are this many flaps across and down. */
const [ACROSS, DOWN] = [28, 6];
/** How busy the CPU was, from 0 to 1, latest last. */
const history = [];
/** The moves of the sliders that can be undone, latest last. */
const moves = [];
let statsTimer;

/** What each panel's footer says. */
const STATUS = {
  display: () => "Built-in display",
  clip: () => {
    const count = countCharacters();
    return `${count || "No"} ${count === 1 ? "character" : "characters"}`;
  },
  awake: () => {
    if (keepAwake) return "Set in Vorssaint";
    return awake.checked ? "Staying awake" : "Sleeps as usual";
  },
  stats: () => "Updates every 2 seconds",
};

/** The panel that goes with a mask. Masks without one get the scratchpad. */
function panelFor(mask) {
  return panels.find(({ id }) => id === `${mask}-decoy`) ?? $("#clip-decoy");
}

/** Whether the decoy that is up, if any, is the one for this mask. */
export const isRaisedFor = (mask) => !decoy.hidden && !panelFor(mask).hidden;

export function raiseDecoy(mask) {
  const panel = panelFor(mask);
  for (const other of panels) other.hidden = other !== panel;
  title.lastChild.data = panel.dataset.title;
  undo.hidden = panel.id !== "display-decoy";
  decoy.hidden = false;
  showKeepAwake();
  print();
}

function print() {
  for (const ticket of decoy.querySelectorAll(".strip, .ticket, .choices, .sheet, .switch")) {
    if (ticket.offsetWidth) printTicket(ticket, title.textContent + ticket.id);
  }
}

/** Shows what Vorssaint is doing. Without Vorssaint, the controls are there to play with. */
export function showKeepAwake() {
  const isReal = Boolean(keepAwake);
  const note = $("#awake-decoy .detail");
  const durations = $("#awake-decoy fieldset");
  const isSwap = durations.hidden !== isReal;

  durations.hidden = isReal;
  note.hidden = !isReal;
  awake.disabled = isReal;
  if (isReal) {
    awake.checked = keepAwake.is_on;
    note.textContent = describeKeepAwake();
  } else if (isSwap) {
    awake.checked = false;
  }
  if (decoy.hidden) return;
  showStatus();
  showAwakeBoard();
  // The ticket for the switch has a different size now.
  if (isSwap) print();
}

export function dropDecoy() {
  decoy.hidden = true;
}

/** Gets the decoy ready to be used. */
export function wakeDecoy() {
  if (isRaisedFor("clip")) focusNotes();
  if (isRaisedFor("stats")) {
    clearInterval(statsTimer);
    statsTimer = setInterval(readStats, 2000);
    readStats();
  }
}

/** Stops what there is no need for while nobody is looking. */
export function restDecoy() {
  clearInterval(statsTimer);
}

/**
 * Calls `unlock` for either of the two secret ways out, with whether it was the triple-click, and
 * `quit` with the name it goes by.
 */
export function setUpDecoy({ unlock, quit }) {
  setUpNotes({ changed: showStatus });

  const chart = $("#chart");
  chart.replaceChildren(...Array.from({ length: ACROSS * DOWN }, createSwatch));
  for (const slider of decoy.querySelectorAll('[type="range"]')) {
    const amount = slider.closest(".ticket").querySelector("output");
    const show = () => {
      amount.textContent = slider.value;
      chart.style.setProperty(`--${slider.name}`, slider.value / 100);
    };
    const gauge = { slider, show, settled: slider.value };
    slider.addEventListener("input", show);
    slider.addEventListener("change", ({ timeStamp }) => noteMove(gauge, timeStamp));
    show();
  }
  undo.addEventListener("click", undoMove);

  $("#awake-decoy").addEventListener("change", () => {
    showStatus();
    showAwakeBoard();
  });
  $("#history").replaceChildren(
    ...Array.from({ length: ACROSS * DOWN }, () => document.createElement("i")),
  );
  $("#decoy-quit").addEventListener("click", () => quit(title.textContent));

  decoy.addEventListener("click", (event) => {
    if (event.detail === 3 && title.contains(event.target)) unlock(true);
  });
  document.addEventListener("keydown", (event) => {
    if (decoy.hidden) return;
    if (matches(event, config.unlock_shortcut)) {
      event.preventDefault();
      unlock(false);
    } else if (event.metaKey && event.key === "z" && isRaisedFor("display")) {
      event.preventDefault();
      undoMove();
    }
  });
}

function noteMove(gauge, at) {
  const last = moves.at(-1);
  // Holding an arrow key down is one move.
  if (last?.gauge === gauge && at - last.at < 500) last.at = at;
  else moves.push({ gauge, from: gauge.settled, at });
  gauge.settled = gauge.slider.value;
  undo.disabled = false;
}

function undoMove() {
  if (!moves.length) return;
  const { gauge, from } = moves.pop();
  gauge.slider.value = gauge.settled = from;
  gauge.show();
  undo.disabled = !moves.length;
}

function showStatus() {
  const [name] = panels.find((panel) => !panel.hidden).id.split("-");
  status.textContent = STATUS[name]();
}

/** One flap of the test chart: two rows of grey, then red, green, blue and lamplight. */
function createSwatch(_, place) {
  const flap = document.createElement("i");
  const [hue, saturation] = [[0, 0], [0, 0], [8, 85], [130, 55], [218, 80], [34, 90]][
    Math.floor(place / ACROSS)
  ];
  const step = (place % ACROSS) / (ACROSS - 1);
  flap.style.background = `hsl(${hue} ${saturation}% ${14 + step * (saturation ? 60 : 84)}%)`;
  return flap;
}

function showAwakeBoard() {
  const now = ["Now", clock(new Date())];
  const lines = [now, ...(keepAwake ? listKeepAwake() : listChoices())];
  $("#awake-board").replaceChildren(
    ...lines.map(([label, value]) => {
      const row = document.createElement("div");
      row.className = "flaps";
      setFlaps(row, label.padEnd(ACROSS - value.length) + value, ACROSS);
      return row;
    }),
  );
}

/** The rest of the board when Vorssaint decides. It has as many rows whether that is on or off. */
function listKeepAwake() {
  const { is_on, since, with_display } = keepAwake;
  const blank = ["", ""];
  if (!is_on) return [["Keep Awake", "Off"], blank, blank];
  const display = ["Display", with_display ? "Stays on" : "Can turn off"];
  if (!since) return [["Keep Awake", "On"], display, blank];
  return [["Awake since", began()], ["On for", lasted()], display];
}

/** The rest of the board when the controls are only for show. */
function listChoices() {
  const minutes = Number($("[name=duration]:checked").value);
  const until = new Date(Date.now() + minutes * 60_000);
  return [
    ["Awake until", !awake.checked ? "Off" : minutes ? clock(until) : "Always"],
    ["Sleep after", awake.checked ? "Never" : "10 min"],
  ];
}

async function readStats() {
  const stats = await invoke("get_stats");
  const [used, total] = [stats.memory_used / GIGABYTE, stats.memory_total / GIGABYTE];
  showStat($("#cpu"), stats.cpu / 100);
  showStat($("#gpu"), (stats.gpu ?? 0) / 100);
  $("#gpu").hidden = stats.gpu === null;
  showStat($("#memory"), used / total);
  $("#memory .detail").textContent = `${used.toFixed(1)} of ${Math.round(total)} GB`;

  history.push(stats.cpu / 100);
  if (history.length > ACROSS) history.shift();
  const flaps = $("#history").children;
  for (let column = 0; column < ACROSS; column++) {
    const busy = history[history.length - ACROSS + column];
    const lit = busy === undefined ? 0 : Math.max(1, Math.round(busy * DOWN));
    for (let row = 0; row < DOWN; row++) {
      flaps[row * ACROSS + column].classList.toggle("lit", DOWN - row <= lit);
    }
  }
}

function showStat(stat, share) {
  stat.querySelector("progress").value = share;
  stat.querySelector("output").textContent = `${Math.round(share * 100)}%`;
}

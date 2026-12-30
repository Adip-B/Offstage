// The ticket that says which apps are being moved. It is blank at first, and printed once they can be
// opened again.

import { printTicket } from "./paper.js";

const ticket = document.querySelector("#moves");
const print = ticket.querySelector('[role="progressbar"]');

/** How much of a move is behind an app once it reaches each step. */
const DONE = { waiting: 0, quitting: 0, leaving: 0.15, moving: 0.45, arriving: 0.75 };
/** How long the ticket stays to say that an app has arrived, in milliseconds. */
const FAREWELL = 1800;

/** The apps that are being moved right now. */
let underWay = [];
/** Every app that moved since the ticket appeared, by the path it came from. */
const batch = new Map();
/** Those that got where they were going, once nothing is moving any more. */
let arrived;
let farewell;

/** What an app is in the middle of, as the name of the action that does it. */
export function movingAction(path) {
  const move = underWay.find((one) => one.path === path);
  return move && (move.is_hiding ? "hide" : "restore");
}

/** Takes in the latest list of moves. Returns whether any app joined it, and whether any left it. */
export function followMoves(moves) {
  const hasJoined = moves.some(({ path }) => !movingAction(path));
  const hasLeft = underWay.some(({ path }) => !moves.some((one) => one.path === path));
  if (moves.length) {
    clearTimeout(farewell);
    if (arrived) batch.clear();
    arrived = undefined;
  }
  underWay = moves;
  for (const move of moves) batch.set(move.path, move);
  return { hasJoined, hasLeft };
}

/**
 * Says which apps have arrived, for a moment. `isStillThere` tells whether an app is where it came
 * from, because a move that failed leaves it there.
 */
export function finishMoves(isStillThere, redraw) {
  if (underWay.length || arrived) return;
  arrived = [...batch.values()].filter(({ path }) => !isStillThere(path));
  const clear = () => {
    batch.clear();
    arrived = undefined;
  };
  if (!arrived.length) return clear();
  farewell = setTimeout(() => {
    clear();
    redraw();
  }, FAREWELL);
}

/** Whether there is anything to say. */
export const hasMoves = () => batch.size > 0;

export function drawMoves() {
  const moves = arrived ?? [...batch.values()];
  const isQuitting = !arrived && underWay.length > 0 && underWay.every((one) => one.step === "quitting");
  const isOne = moves.length === 1;
  ticket.querySelector(".name").textContent = isOne ? moves[0].name : `${moves.length} apps`;
  ticket.querySelector(".note").textContent = describe(moves, isQuitting);
  ticket.querySelector("span").textContent = arrived ? "Ready" : "Wait";
  ticket.classList.toggle("arrived", Boolean(arrived));

  const isUnderWay = (path) => underWay.some((one) => one.path === path);
  const parts = moves.map(({ path, step }) => (isUnderWay(path) ? DONE[step] : 1));
  const done = parts.reduce((sum, part) => sum + part, 0) / parts.length;
  print.classList.toggle("unsure", isQuitting);
  print.style.setProperty("--done", done);
  if (isQuitting) print.removeAttribute("aria-valuenow");
  else print.setAttribute("aria-valuenow", Math.round(done * 100));
  printTicket(ticket, "Moves");
}

function describe(moves, isQuitting) {
  if (isQuitting) return "Quitting. It may ask you to save";
  const hiding = moves.filter((move) => move.is_hiding).length;
  const isMixed = hiding > 0 && hiding < moves.length;
  const where = hiding ? "offstage" : "back";
  if (arrived) {
    if (isMixed) return "In place and ready to open";
    return hiding ? "Offstage and ready to open" : "Back and ready to open";
  }
  return `Moving${isMixed ? "" : ` ${where}`}. Don’t open ${moves.length === 1 ? "it" : "them"} yet`;
}

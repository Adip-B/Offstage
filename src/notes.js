// The scratchpad's notes: text that can be bold, italic, underlined or struck through, and lists.
// Whatever comes in from elsewhere is cut down to that.

import { changeConfig, config } from "./config.js";
import { matches } from "./shortcut.js";

const sheet = document.querySelector("#notes");
const tools = [...document.querySelectorAll("#formats button")];

/** The elements that may stay, and what they stay as. Of any other, only what is inside stays. */
const KEPT = {
  B: "b", STRONG: "b", I: "i", EM: "i", U: "u", INS: "u", S: "s", STRIKE: "s", DEL: "s",
  UL: "ul", OL: "ol", LI: "li", BR: "br", DIV: "div", P: "div", PRE: "div", BLOCKQUOTE: "div",
  H1: "div", H2: "div", H3: "div", H4: "div", H5: "div", H6: "div", TR: "div",
};
/** Of these, not even that. */
const DROPPED = ["STYLE", "SCRIPT", "TITLE", "TEMPLATE", "NOSCRIPT", "SVG"];
/** How other apps write the same things as a style. */
const LOOKS = {
  b: /font-weight:\s*(bold|[6-9]00)/i,
  i: /font-style:\s*italic/i,
  u: /text-decoration[^;]*underline/i,
  s: /text-decoration[^;]*line-through/i,
};
const SHORTCUTS = { b: "bold", i: "italic", u: "underline" };

export function setUpNotes({ changed }) {
  sheet.replaceChildren(
    config.decoy_notes_formatted ? clean(parse(config.decoy_notes)) : fromPlain(config.decoy_notes),
  );
  showWhetherBlank();

  sheet.addEventListener("input", (event) => {
    // A paste is cleaned on its way in, but what is dropped here is in already.
    if (event.inputType === "insertFromDrop") sheet.replaceChildren(clean(sheet));
    showWhetherBlank();
    save();
    changed();
  });
  sheet.addEventListener("paste", (event) => {
    event.preventDefault();
    const html = event.clipboardData.getData("text/html");
    if (html) document.execCommand("insertHTML", false, toHtml(clean(parse(html), true)));
    else document.execCommand("insertText", false, event.clipboardData.getData("text/plain"));
  });
  sheet.addEventListener("keydown", (event) => {
    if (!event.metaKey || event.ctrlKey || event.altKey) return;
    // The way out of the decoy comes first.
    if (matches(event, config.unlock_shortcut)) return;
    const key = event.key.toLowerCase();
    const command = event.shiftKey ? key === "x" && "strikeThrough" : SHORTCUTS[key];
    if (!command) return;
    event.preventDefault();
    format(command);
  });

  for (const tool of tools) {
    // A press would take the focus from the text, and the selection with it.
    tool.addEventListener("mousedown", (event) => event.preventDefault());
    tool.addEventListener("click", () => format(tool.dataset.format));
  }
  document.addEventListener("selectionchange", showFormats);
}

/** Puts the caret back where it was, or after the last word. */
export function focusNotes() {
  const selection = getSelection();
  if (!sheet.contains(selection.anchorNode)) {
    selection.selectAllChildren(sheet);
    selection.collapseToEnd();
  }
  sheet.focus();
}

export const countCharacters = () => [...sheet.innerText.replace(/\n$/, "")].length;

function format(command) {
  focusNotes();
  document.execCommand(command);
  showFormats();
}

function showFormats() {
  if (!sheet.contains(getSelection().anchorNode)) return;
  for (const tool of tools) {
    tool.setAttribute("aria-pressed", document.queryCommandState(tool.dataset.format));
  }
}

const isBlank = () => !sheet.innerText.trim() && !sheet.querySelector("li");

function showWhetherBlank() {
  sheet.classList.toggle("blank", isBlank());
}

function save() {
  const notes = isBlank() ? "" : toHtml(clean(sheet));
  // Nothing here may mention a problem, since that would give the decoy away.
  changeConfig({ decoy_notes: notes, decoy_notes_formatted: true }).catch(console.error);
}

/** Reads HTML without running or loading anything in it. */
function parse(html) {
  const template = document.createElement("template");
  template.innerHTML = html;
  return template.content;
}

function toHtml(nodes) {
  const holder = document.createElement("div");
  holder.append(nodes);
  return holder.innerHTML;
}

/** Notes from before there was any formatting. */
function fromPlain(text) {
  const lines = document.createDocumentFragment();
  if (text) lines.append(...text.split("\n").map((line) => wrap("div", line || wrap("br"))));
  return lines;
}

function wrap(name, ...inside) {
  const element = document.createElement(name);
  element.append(...inside);
  return element;
}

/** A copy with only the formatting that the scratchpad has. */
function clean(source, isForeign = false) {
  const copy = document.createDocumentFragment();
  for (const node of source.childNodes) {
    if (node.nodeType === Node.TEXT_NODE) copy.append(isForeign ? collapse(node) : node.data);
    const tag = node.nodeName.toUpperCase();
    if (node.nodeType !== Node.ELEMENT_NODE || DROPPED.includes(tag)) continue;

    const style = node.getAttribute("style") ?? "";
    let name = KEPT[tag];
    // Google Docs puts everything in a <b> that isn't bold.
    if (name === "b" && /font-weight:\s*(normal|400)/i.test(style)) name = undefined;
    let inside = clean(node, isForeign && tag !== "PRE");
    for (const [look, sign] of Object.entries(LOOKS)) {
      if (look !== name && sign.test(style)) inside = wrap(look, inside);
    }
    copy.append(name ? wrap(name, inside) : inside);
    if (tag === "TD" || tag === "TH") copy.append("\t");
  }
  return copy;
}

/** The scratchpad shows every space, but in other HTML they mean less. */
function collapse({ data, previousSibling, nextSibling, parentNode }) {
  const isEdge = (sibling) => {
    const { nodeType, nodeName } = sibling ?? parentNode;
    return nodeType === Node.DOCUMENT_FRAGMENT_NODE || /^(div|ul|ol|li|br)$/.test(KEPT[nodeName]);
  };
  let text = data.replace(/[ \t\r\n]+/g, " ");
  if (isEdge(previousSibling)) text = text.replace(/^ /, "");
  if (isEdge(nextSibling)) text = text.replace(/ $/, "");
  return text;
}

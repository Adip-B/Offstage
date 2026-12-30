// The board in a form where the user ticks off which apps to hide.

import { setFlaps } from "./flaps.js";

const $ = (selector) => document.querySelector(selector);

export const nameOfApp = (path) => path.slice(path.lastIndexOf("/") + 1).replace(/\.app$/, "");

/** Puts a board and a search field for it into `fieldset`. */
export function createPicker(fieldset) {
  fieldset.append($("#picker").content.cloneNode(true));
  const board = fieldset.querySelector(".board");
  const filter = fieldset.querySelector("[type=search]");

  filter.addEventListener("input", applyFilter);
  filter.addEventListener("keydown", (event) => {
    // It would save the form.
    if (event.key === "Enter") event.preventDefault();
  });

  function applyFilter() {
    const query = filter.value.trim().toLocaleLowerCase();
    for (const row of board.children) {
      const name = row.querySelector("input").getAttribute("aria-label");
      row.hidden = !name.toLocaleLowerCase().includes(query);
    }
    board.scrollTop = 0;
  }

  return {
    /** Lists `apps`, each a `{ name, path }`, with those whose paths are in `chosen` ticked. */
    fill(apps, chosen) {
      // The chosen ones come first, so that they can be found again. Some may be gone from this Mac.
      const isChosen = (app) => chosen.includes(app.path);
      const gone = chosen
        .filter((path) => !apps.some((app) => app.path === path))
        .map((path) => ({ name: nameOfApp(path), path }));
      const sorted = [...apps, ...gone].sort(
        (one, other) => isChosen(other) - isChosen(one) || one.name.localeCompare(other.name),
      );
      board.replaceChildren(...sorted.map((app) => createChoice(app, isChosen(app))));
      filter.value = "";
      applyFilter();
    },
    /** The paths of the apps that are ticked. */
    read: () => Array.from(board.querySelectorAll(":checked"), (box) => box.value),
    /** Shows every app again. Returns false if it did already. */
    clearFilter() {
      if (!filter.value) return false;
      filter.value = "";
      applyFilter();
      return true;
    },
  };
}

function createChoice(app, isChosen) {
  const row = $("#choice-row").content.firstElementChild.cloneNode(true);
  const box = row.querySelector("input");
  box.value = app.path;
  box.checked = isChosen;
  box.setAttribute("aria-label", app.name);
  row.title = app.path;
  const [name, action] = row.querySelectorAll(".flaps");
  setFlaps(name, app.name, 23);
  setFlaps(action, "Hide", 4);
  return row;
}

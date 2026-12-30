// The schedules on the My Stage tab: a ticket for each, and the form to add or edit one.
//
// The backend decides when a schedule is on, and does what it asks for.

import { changeConfig, config } from "./config.js";
import { printTicket } from "./paper.js";
import { createPicker, nameOfApp } from "./picker.js";

const { invoke } = window.__TAURI__.core;

const $ = (selector) => document.querySelector(selector);

const cards = $("#schedules");
const form = $("#schedule-form");
const fields = form.elements;
const picker = createPicker(form.querySelector(".picker"));

const DAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
/** What the form starts out with when it isn't for a schedule that exists. */
const NEW = {
  enabled: true,
  days: [1, 2, 3, 4, 5],
  start_time: "08:30",
  end_time: "15:00",
  apps: [],
  override_mask: null,
  override_decoy: null,
};

/** The schedule in the form, or null while the form is closed. */
let draft = null;
/** Called after the form has opened or closed. */
let onChange;
/** Counts a preview down. */
let countdown;

/** The form, for the popover to show and to step out of. */
export const scheduleForm = {
  element: form,
  isOpen: () => draft !== null,
  close() {
    draft = null;
    onChange();
    $("#add-schedule").focus();
  },
  stepBack() {
    if (!picker.clearFilter()) scheduleForm.close();
  },
};

/**
 * `listApps` returns every app there is, as `{ name, path }`. `confirm` asks a question and resolves
 * to whether the answer was yes.
 */
export function setUpSchedules({ listApps, confirm, redraw, onProblem }) {
  onChange = redraw;
  const save = (schedules) => {
    changeConfig({ schedules }).catch(onProblem);
    redraw();
  };

  $("#add-schedule").addEventListener("click", () => openForm(NEW, listApps()));

  cards.addEventListener("click", async (event) => {
    const button = event.target.closest("button[data-action]");
    if (!button) return;
    const { id } = button.closest("li").dataset;
    const schedule = config.schedules.find((other) => other.id === id);
    if (button.dataset.action === "edit") return openForm(schedule, listApps());
    if (button.dataset.action === "preview") {
      const isPreview = button.closest("li").classList.contains("previewing");
      invoke("preview_schedule", { id: isPreview ? null : id }).catch(onProblem);
      return;
    }

    const answer = await confirm({
      question: "Delete this schedule?",
      advice: "Any apps it is hiding come back.",
      yes: "Delete",
      design: id,
    });
    if (answer) save(config.schedules.filter((other) => other.id !== id));
  });
  cards.addEventListener("change", ({ target }) => {
    const { id } = target.closest("li").dataset;
    save(
      config.schedules.map((other) =>
        other.id === id ? { ...other, enabled: target.checked } : other,
      ),
    );
  });

  fields.start.addEventListener("input", describeTimes);
  fields.end.addEventListener("input", describeTimes);
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const schedule = readForm();
    const missing = whatIsMissing(schedule);
    if (missing) return onProblem(missing);

    onProblem(null);
    const isNew = !config.schedules.some((other) => other.id === schedule.id);
    const schedules = isNew
      ? [...config.schedules, schedule]
      : config.schedules.map((other) => (other.id === schedule.id ? schedule : other));
    draft = null;
    save(schedules);
  });
}

/* Cards */

/** Draws a ticket for each schedule. `active` is what the backend says about those that are on. */
export function renderSchedules(active) {
  const focused = cards.contains(document.activeElement) && {
    id: document.activeElement.closest("li").dataset.id,
    action: document.activeElement.dataset.action,
  };
  cards.replaceChildren(
    ...config.schedules.map((schedule) =>
      createCard(
        schedule,
        active.find(({ id }) => id === schedule.id),
      ),
    ),
  );
  for (const card of cards.children) printTicket(card, card.dataset.id);
  const preview = active.find(({ preview_until }) => preview_until);
  clearInterval(countdown);
  if (preview) countdown = setInterval(() => countDown(preview.preview_until), 200);
  if (focused) {
    const card = [...cards.children].find((other) => other.dataset.id === focused.id);
    (card?.querySelector(`[data-action="${focused.action}"]`) ?? $("#add-schedule")).focus();
  }
}

function createCard(schedule, state) {
  const card = $("#schedule-row").content.firstElementChild.cloneNode(true);
  const times = `${schedule.start_time} – ${schedule.end_time}`;
  const days = nameDays(schedule.days);
  card.dataset.id = schedule.id;
  card.classList.toggle("off", !schedule.enabled);
  card.querySelector(".card").dataset.stock = state ? "cream" : "orange";
  card.querySelector(".name").textContent = times;

  const count = schedule.apps.length;
  const about = [days, `${count || "no"} ${count === 1 ? "app" : "apps"}`];
  const isPreview = Boolean(state?.preview_until);
  if (state) about.unshift(isPreview ? "Preview" : "Active");
  const waiting = state?.waiting_for ?? [];
  card.querySelector(".running").hidden = !state;
  card.querySelector(".note > :last-child").textContent = waiting.length
    ? `Hides ${nameSome(waiting)} once you quit ${waiting.length > 1 ? "them" : "it"}`
    : about.join(", ");
  card.title = schedule.apps.map(nameOfApp).join(", ");

  const toggle = card.querySelector("[role=switch]");
  toggle.checked = schedule.enabled;
  toggle.setAttribute("aria-label", `${times}, ${days}`);
  const stub = card.querySelector('[data-action="preview"]');
  card.classList.toggle("previewing", isPreview);
  if (isPreview) stub.lastElementChild.textContent = secondsUntil(state.preview_until);
  stub.title = isPreview ? "Stop the preview" : "Try it out for 30 seconds";
  stub.setAttribute("aria-label", `${isPreview ? "Stop previewing" : "Preview"} ${times}`);
  if (state && !isPreview) {
    // Not `disabled`, which would drop keyboard focus.
    stub.setAttribute("aria-disabled", "true");
    stub.title = "It is on right now";
  }
  card.querySelector('[data-action="edit"]').setAttribute("aria-label", `Edit ${times}`);
  card.querySelector('[data-action="delete"]').setAttribute("aria-label", `Delete ${times}`);
  return card;
}

const secondsUntil = (time) => Math.max(0, Math.ceil((time - Date.now()) / 1000));

function countDown(until) {
  const stub = cards.querySelector(".previewing [data-action=preview] span");
  if (stub) stub.textContent = secondsUntil(until);
}

/** Names days the short way, with the week starting on Monday: "Mon–Fri", or "Tue, Thu". */
function nameDays(days) {
  const week = [1, 2, 3, 4, 5, 6, 0];
  if (week.every((day) => days.includes(day))) return "Every day";
  const runs = [];
  week.forEach((day, place) => {
    if (!days.includes(day)) return;
    if (place && days.includes(week[place - 1])) runs.at(-1).push(DAYS[day]);
    else runs.push([DAYS[day]]);
  });
  return runs
    .map((run) => (run.length > 2 ? `${run[0]}–${run.at(-1)}` : run.join(", ")))
    .join(", ");
}

function nameSome([first, ...others]) {
  return others.length ? `${first} and ${others.length} more` : first;
}

/* Form */

function openForm(schedule, apps) {
  draft = { ...schedule, id: schedule.id ?? String(Date.now()) };
  onChange();

  form.querySelector("h2").textContent = schedule.id ? "Edit schedule" : "New schedule";
  fields.start.value = draft.start_time;
  fields.end.value = draft.end_time;
  for (const day of fields.day) day.checked = draft.days.includes(Number(day.value));
  fields.mask.value = draft.override_mask ?? "";
  fields.decoy.value = draft.override_decoy ?? "";
  picker.fill(apps, draft.apps);
  describeTimes();
  form.closest("main").scrollTop = 0;
  for (const ticket of document.querySelectorAll("#days, .form-actions")) {
    printTicket(ticket, "Schedule");
  }
  fields.start.focus();
}

/** Points out when the end isn't on the day it starts. */
function describeTimes() {
  const [start, end] = [fields.start.value, fields.end.value];
  const text = end < start ? "Ends the next day" : "Runs for 24 hours";
  $("#time-note").textContent = start && end && end <= start ? text : "";
}

function readForm() {
  const decoy = fields.decoy.value;
  // The menu bar icon's menu may have switched it since the form opened.
  const { enabled } = config.schedules.find((other) => other.id === draft.id) ?? draft;
  return {
    id: draft.id,
    enabled,
    days: Array.from(fields.day)
      .filter((day) => day.checked)
      .map((day) => Number(day.value)),
    start_time: fields.start.value,
    end_time: fields.end.value,
    apps: picker.read(),
    override_mask: fields.mask.value || null,
    override_decoy: decoy ? decoy === "true" : null,
  };
}

function whatIsMissing(schedule) {
  if (!schedule.start_time || !schedule.end_time) return "Fill in both times.";
  if (!schedule.days.length) return "Choose at least one day.";
  const doesNothing =
    !schedule.apps.length && schedule.override_mask === null && schedule.override_decoy === null;
  return doesNothing ? "Choose an app to hide, a mask, or Decoy Mode." : null;
}

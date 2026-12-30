// The letters of a split-flap departures board.

/** Splits text the way a reader would, so that an accented letter counts as one. */
const letters = new Intl.Segmenter();

/**
 * Spells text out on a row of flaps, a letter to each. The board has no lower case, and text that
 * is too long ends in a full stop, like any other abbreviation.
 */
export function setFlaps(row, text, count) {
  const spelled = Array.from(letters.segment(text.toUpperCase()), ({ segment }) => segment.trim());
  if (spelled.length > count) spelled[count - 1] = ".";
  row.replaceChildren(
    ...Array.from({ length: count }, (_, place) => {
      const flap = document.createElement("i");
      flap.textContent = spelled[place] ?? "";
      return flap;
    }),
  );
}

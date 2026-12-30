// Prints and cuts the card that tickets are made of.
//
// Every sheet is drawn pixel by pixel: flat colour, a spotlight crossing it, and enough grain that
// the light breaks into specks at its edges. The app's name decides where the light falls, so each
// app has a ticket of its own that looks the same every time.

/** Inks as [red, green, blue], each with the colour it turns where light falls on it. */
const STOCK = {
  orange: { base: [243, 97, 16], lit: [255, 206, 160] },
  cream: { base: [226, 218, 204], lit: [252, 249, 242] },
};

/** How finely sheets are printed. Two pixels to a point suits every Retina display. */
const SCALE = 2;

/** A repeatable stream of numbers from 0 to 1 for a piece of text. */
function randomFrom(text) {
  let state = 2166136261;
  for (const character of text) state = Math.imul(state ^ character.codePointAt(0), 16777619);
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
}

/** An uncut sheet. Sizes are in points. */
function print(name, stock, width, height) {
  const { base, lit } = STOCK[stock];
  const random = randomFrom(name);
  const between = (low, high) => low + random() * (high - low);

  // Beams are sharp along one edge and scatter from the other. One crosses the whole ticket from the
  // top, and a wider one rises from the bottom and fades.
  const flip = random() < 0.5;
  const beams = [
    { x: between(0.1, 0.5) * width, y: 0, angle: between(0.3, 0.5), spread: 2, widens: 0.055, reach: 9e9 },
    { x: between(0, 0.5) * width, y: height + 18, angle: -between(0.5, 1), spread: 8, widens: 0.25, reach: 66 },
  ];
  // Light also spills over the edge nearest the name.
  const spill = { x: -8, y: between(0.3, 0.8) * height, across: between(26, 40), down: between(20, 34) };

  const sheet = document.createElement("canvas");
  sheet.width = width * SCALE;
  sheet.height = height * SCALE;
  const context = sheet.getContext("2d");
  const image = context.createImageData(sheet.width, sheet.height);

  for (let row = 0, at = 0; row < sheet.height; row++) {
    for (let column = 0; column < sheet.width; column++, at += 4) {
      const y = row / SCALE;
      const x = flip ? width - column / SCALE : column / SCALE;

      let glow = Math.exp(-(((x - spill.x) / spill.across) ** 2) - ((y - spill.y) / spill.down) ** 2);
      for (const beam of beams) {
        const [cos, sin] = [Math.cos(beam.angle), Math.sin(beam.angle)];
        const along = (x - beam.x) * cos + (y - beam.y) * sin;
        if (along < 0) continue;
        const above = (x - beam.x) * sin - (y - beam.y) * cos;
        const edge = above > 0 ? Math.exp(-above / (beam.spread + along * beam.widens)) : 1 + above * 1.4;
        glow += Math.max(0, edge) * Math.exp(-((along / beam.reach) ** 2));
      }

      // Grain decides whether a speck is lit. The brighter the light, the more of them are.
      const speck = Math.min(1, Math.max(0, (glow * 1.05 - random()) * 2.6 + 0.12));
      const tooth = (random() - 0.5) * 11;
      for (let channel = 0; channel < 3; channel++) {
        image.data[at + channel] = base[channel] + (lit[channel] - base[channel]) * speck + tooth;
      }
      image.data[at + 3] = 255;
    }
  }
  context.putImageData(image, 0, 0);
  return sheet;
}

/**
 * Cuts one piece out of a sheet and draws it on `canvas`.
 *
 * `torn` names the sides that are perforated, if any. The holes go there.
 */
function cut(canvas, sheet, { x = 0, y = 0, width, height, torn = "" }) {
  canvas.width = width * SCALE;
  canvas.height = height * SCALE;
  const context = canvas.getContext("2d");
  context.scale(SCALE, SCALE);
  context.drawImage(sheet, -x, -y, sheet.width / SCALE, sheet.height / SCALE);

  // Light catches the top edge of the card and leaves the bottom one in shade.
  context.fillStyle = "rgb(255 255 255 / 0.34)";
  context.fillRect(0, 0, width, 0.5);
  context.fillStyle = "rgb(60 20 0 / 0.28)";
  context.fillRect(0, height - 0.5, width, 0.5);

  // Every corner has a bite taken out of it, smaller on small pieces and beside a perforation.
  const bite = Math.min(8, Math.round(height / 5));
  const notch = bite * 0.75;
  context.globalCompositeOperation = "destination-out";
  context.fillStyle = "#000";
  const corners = [
    { x: 0, y: 0, sides: ["left", "top"] },
    { x: width, y: 0, sides: ["right", "top"] },
    { x: width, y: height, sides: ["right", "bottom"] },
    { x: 0, y: height, sides: ["left", "bottom"] },
  ];
  for (const corner of corners) {
    context.beginPath();
    context.arc(corner.x, corner.y, corner.sides.some((side) => torn.includes(side)) ? notch : bite, 0, Math.PI * 2);
    context.fill();
  }

  // Half of each hole falls on this piece and half on the one beside it.
  for (const side of torn.split(" ").filter(Boolean)) {
    const upright = side === "left" || side === "right";
    const length = upright ? height : width;
    for (let hole = notch + 2.5; hole < length - notch - 3; hole += 4.5) {
      if (side === "left") context.fillRect(0, hole, 0.5, 2.5);
      if (side === "right") context.fillRect(width - 0.5, hole, 0.5, 2.5);
      if (side === "top") context.fillRect(hole, 0, 2.5, 0.5);
      if (side === "bottom") context.fillRect(hole, height - 0.5, 2.5, 0.5);
    }
  }
}

/** Sheets already printed. Each takes a few milliseconds, and rows are rebuilt often. */
const sheets = new Map();

/** Prints a ticket's pieces from sheets of the same design, so the light runs on between them. */
export function printTicket(ticket, design) {
  const { offsetWidth: width, offsetHeight: height } = ticket;
  for (const canvas of ticket.querySelectorAll("canvas")) {
    const piece = canvas.parentElement;
    const { stock, torn } = piece.dataset;
    const key = [stock, width, height, design].join("/");
    if (!sheets.has(key)) sheets.set(key, print(design, stock, width, height));
    cut(canvas, sheets.get(key), {
      x: piece.offsetLeft,
      y: piece.offsetTop,
      width: piece.offsetWidth,
      height: piece.offsetHeight,
      torn,
    });
  }
}

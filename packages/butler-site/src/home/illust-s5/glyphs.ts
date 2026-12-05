// The pictograms on the memory graph's nodes. No words: each one reads by its shape.
// Drawn in a unit frame (the node's disc has radius 1, y down); `fill` uses the even-odd rule, `stroke` is a line.

export interface Glyph {
  fill?: Path2D;
  stroke?: Path2D;
  /** Line width of `stroke`, in the same units. */
  width?: number;
}

const TAU = Math.PI * 2;

function shape(build: (path: Path2D) => void): Path2D {
  const path = new Path2D();
  build(path);
  return path;
}

function rect(path: Path2D, x0: number, y0: number, x1: number, y1: number, radius = 0) {
  if (radius) path.roundRect(x0, y0, x1 - x0, y1 - y0, radius);
  else path.rect(x0, y0, x1 - x0, y1 - y0);
}

/** Someone I mentioned. */
const person: Glyph = {
  fill: shape((path) => {
    path.arc(0, -0.25, 0.22, 0, TAU);
    path.moveTo(-0.46, 0.5);
    path.bezierCurveTo(-0.46, 0.02, 0.46, 0.02, 0.46, 0.5);
    path.closePath();
  }),
};

/** A thing: a cup of something warm. */
const cup: Glyph = {
  fill: shape((path) => {
    path.moveTo(-0.44, -0.12);
    path.lineTo(0.2, -0.12);
    path.lineTo(0.2, 0.22);
    path.quadraticCurveTo(0.2, 0.46, -0.04, 0.46);
    path.lineTo(-0.2, 0.46);
    path.quadraticCurveTo(-0.44, 0.46, -0.44, 0.22);
    path.closePath();
  }),
  stroke: shape((path) => {
    path.moveTo(0.2, 0);
    path.bezierCurveTo(0.5, -0.02, 0.5, 0.32, 0.18, 0.3);
    path.moveTo(-0.24, -0.5);
    path.quadraticCurveTo(-0.14, -0.4, -0.24, -0.3);
    path.moveTo(0.02, -0.5);
    path.quadraticCurveTo(0.12, -0.4, 0.02, -0.3);
  }),
  width: 0.11,
};

/** A place I belong to: home. */
const house: Glyph = {
  fill: shape((path) => {
    path.moveTo(0, -0.52);
    path.lineTo(0.54, -0.04);
    path.lineTo(0.36, -0.04);
    path.lineTo(0.36, 0.46);
    path.lineTo(-0.36, 0.46);
    path.lineTo(-0.36, -0.04);
    path.lineTo(-0.54, -0.04);
    path.closePath();
    rect(path, -0.1, 0.14, 0.1, 0.46);
  }),
};

/** A place on the map. */
const pin: Glyph = {
  fill: shape((path) => {
    path.moveTo(0, 0.56);
    path.bezierCurveTo(-0.14, 0.3, -0.36, 0.1, -0.36, -0.16);
    path.arc(0, -0.16, 0.36, Math.PI, 0);
    path.bezierCurveTo(0.36, 0.1, 0.14, 0.3, 0, 0.56);
    path.closePath();
    path.moveTo(0.14, -0.16);
    path.arc(0, -0.16, 0.14, 0, TAU);
  }),
};

/** A day. */
const day: Glyph = {
  fill: shape((path) => {
    rect(path, -0.44, -0.36, 0.44, 0.46, 0.1);
    rect(path, -0.31, -0.08, 0.31, 0.33, 0.03);
    rect(path, 0.02, 0.08, 0.2, 0.24, 0.02);
    rect(path, -0.28, -0.52, -0.16, -0.3, 0.05);
    rect(path, 0.16, -0.52, 0.28, -0.3, 0.05);
  }),
};

/** Something I like. */
const heart: Glyph = {
  fill: shape((path) => {
    path.moveTo(0, 0.5);
    path.bezierCurveTo(-0.74, 0, -0.44, -0.6, 0, -0.22);
    path.bezierCurveTo(0.44, -0.6, 0.74, 0, 0, 0.5);
    path.closePath();
  }),
};

/** Something decided. */
const check: Glyph = {
  stroke: shape((path) => {
    path.moveTo(-0.36, 0.04);
    path.lineTo(-0.1, 0.3);
    path.lineTo(0.38, -0.26);
  }),
  width: 0.22,
};

export const GLYPHS = { person, cup, house, pin, day, heart, check };
export type GlyphName = keyof typeof GLYPHS;

/** Draws a glyph through `frame` (unit frame to paper): `cut` knocks it out of what is printed, otherwise it is inked. */
export function stamp(context: CanvasRenderingContext2D, glyph: Glyph, frame: DOMMatrix, cut: boolean): void {
  context.save();
  if (cut) context.globalCompositeOperation = "destination-out";
  if (glyph.fill) {
    const path = new Path2D();
    path.addPath(glyph.fill, frame);
    context.fill(path, "evenodd");
  }
  if (glyph.stroke) {
    const path = new Path2D();
    path.addPath(glyph.stroke, frame);
    context.lineWidth = (glyph.width ?? 0.12) * Math.sqrt(Math.abs(frame.a * frame.d - frame.b * frame.c));
    context.lineCap = "round";
    context.lineJoin = "round";
    context.stroke(path);
  }
  context.restore();
}

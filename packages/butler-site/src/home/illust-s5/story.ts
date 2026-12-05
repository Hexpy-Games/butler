// What the memory picture tells, and when. Three conversations; from each one 버틀러
// takes what is worth keeping and sets it in the graph, the way 버틀러's memory is really built:
//   · a thing or a person that comes up becomes a node (blue), and what was said about them becomes a node of its
//     own (pink) that points at the ones it is about;
//   · when something already known comes up again no second node is made — the one that is there gets its second
//     ink — and the new things are tied to it;
//   · when what was said changes, the new statement takes the old one's place and the old one stays, as an outline,
//     with a dotted link from the new one.
import type { Point } from "../illust-shared/draw";
import type { GlyphName } from "./glyphs";
import { seats, type Said } from "./parts";

export interface Node {
  kind: "entity" | "claim";
  glyph: GlyphName;
  /** Where it settles on the paper, and how high over the board that is. */
  at: Point;
  height: number;
  radius: number;
}

const ENTITY = 19, CLAIM = 14;
const PERSON: Point = [382, 262], CUP: Point = [490, 210];
const BETWEEN: Point = [(PERSON[0] + CUP[0]) / 2, (PERSON[1] + CUP[1]) / 2];

export const NODES = {
  person: { kind: "entity", glyph: "person", at: PERSON, height: 50, radius: ENTITY },
  cup: { kind: "entity", glyph: "cup", at: CUP, height: 74, radius: ENTITY },
  /** "…likes…": it stands between the two it is about. Later it is replaced, and moves aside. */
  liked: { kind: "claim", glyph: "heart", at: BETWEEN, height: 62, radius: CLAIM },
  house: { kind: "entity", glyph: "house", at: [244, 312], height: 38, radius: ENTITY },
  pin: { kind: "entity", glyph: "pin", at: [340, 326], height: 30, radius: ENTITY },
  day: { kind: "entity", glyph: "day", at: [352, 140], height: 70, radius: ENTITY },
  decided: { kind: "claim", glyph: "check", at: [300, 226], height: 56, radius: CLAIM },
  likes: { kind: "claim", glyph: "heart", at: BETWEEN, height: 62, radius: CLAIM },
} satisfies Record<string, Node>;
export type NodeName = keyof typeof NODES;
/** Where the replaced statement ends up. */
export const ASIDE: Point = [BETWEEN[0] - 24, BETWEEN[1] - 41];

/** Each link points from the first node to the second. */
export const LINKS: readonly (readonly [NodeName, NodeName])[] = [
  ["liked", "person"], ["liked", "cup"],
  ["house", "person"], ["house", "pin"], ["person", "pin"],
  ["decided", "house"], ["decided", "day"],
  ["likes", "person"], ["likes", "cup"],
];

interface Talk {
  rows: readonly Said[];
  /** What is taken out of it, in the order the seeds stand in the bubble. */
  takes: readonly NodeName[];
}

export const TALKS: readonly Talk[] = [
  { rows: [["seed", 58], [40, "seed", 30], [66, "seed"]], takes: ["person", "cup", "liked"] },
  { rows: [[30, "seed", 46], ["seed", 70], [52, "seed", 22]], takes: ["person", "house", "pin"] },
  { rows: [["seed", 36, "seed"], [92], [36, "seed", 44]], takes: ["day", "decided", "likes"] },
];
export const SEATS = TALKS.map((talk) => seats(talk.rows));

// The loop. It opens on the finished graph (the resting frame), lets it go, and builds it again.
/** The finished graph is held this long before it is let go. */
export const HOLD = 1;
const FIRST = 1.72, GROW = 0.5, SHRINK = 0.26;
/** One trip: 버틀러 flies to the seed, picks it, carries it over. Later conversations go quicker. */
const GO = 0.32, PICK = 0.15, CARRY = 0.52, PAUSE = 0.06, PACE = [1, 0.87, 0.79];

export interface Trip {
  talk: number;
  seed: number;
  node: NodeName;
  start: number;
  picked: number;
  lifted: number;
  land: number;
  /** The node is already in the graph: this is it coming up again. */
  again: boolean;
}

export const TRIPS: Trip[] = [];
/** When each conversation's bubble comes up, and when it goes (the last one stays to the end). */
export const COMES: number[] = [], GOES: number[] = [];
{
  let clock = FIRST;
  const seen = new Set<NodeName>();
  TALKS.forEach((talk, index) => {
    COMES.push(clock);
    clock += 0.34;
    talk.takes.forEach((node, seed) => {
      const pace = PACE[index]!, start = clock, picked = start + GO * pace, lifted = picked + PICK * pace, land = lifted + CARRY * pace;
      TRIPS.push({ talk: index, seed, node, start, picked, lifted, land, again: seen.has(node) });
      seen.add(node);
      clock = land + PAUSE * pace;
    });
    GOES.push(clock + 0.24);
    clock += 0.24 + SHRINK + 0.06;
  });
}
export const LAST = TRIPS[TRIPS.length - 1]!;
export const DURATION = Math.round((LAST.land + 1.2) * 10) / 10;
export { GROW, SHRINK };

/** When a node first lands in the graph (never, for one that is not built this loop). */
export const landed = (node: NodeName) => TRIPS.find((trip) => trip.node === node && !trip.again)!.land;
/** The trip on which a node comes up again, if it does. */
export const returns = (node: NodeName) => TRIPS.find((trip) => trip.node === node && trip.again);
/** When the first "likes" is replaced. */
export const REPLACED = landed("likes");

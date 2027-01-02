// SPDX-License-Identifier: AGPL-3.0-or-later
// The ways of the lines in the designer: along a grid, around what is in the way, with few bends, and two lines do not share one.
import type { Box, Point } from "./layout";

/** Where a line may begin or end, and the way out of there: right, down, left or up. */
export type Port = Point & { out: 0 | 1 | 2 | 3 };
export type Line = {
  id: string;
  from: Port[];
  to: Port[];
  /** Lines of one trunk may run together. */
  trunk?: string;
  /** What is written on it, and how wide that is. */
  label?: number;
};
export type Sketch = {
  /** What no line runs through. */
  walls: Box[];
  /** What a line rather goes around. */
  grounds: Box[];
  lines: Line[];
};
export type Way = { points: Point[]; label?: Point | undefined };

const STEP = 8;
/** So many places on the grid at most: for a plan far wider than that the grid is coarser. */
const PLACES = 120_000;
const TURN = 5;
const ASIDE: [number, number][] = [[1, 0], [0, 1], [-1, 0], [0, -1]];
const LABEL = 18;

const hit = (a: Box, b: Box) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

/** What comes first by its number. */
class Queue {
  #heap: [number, number][] = [];

  push(rank: number, value: number) {
    const heap = this.#heap;
    let at = heap.push([rank, value]) - 1;
    while (at) {
      const up = (at - 1) >> 1;
      if (heap[up]![0] <= heap[at]![0]) break;
      [heap[up], heap[at]] = [heap[at]!, heap[up]!];
      at = up;
    }
  }

  pop(): number | undefined {
    const heap = this.#heap;
    const first = heap[0];
    const last = heap.pop();
    if (!first || !last) return undefined;
    if (heap.length) {
      heap[0] = last;
      for (let at = 0; ; ) {
        let least = at;
        for (const below of [2 * at + 1, 2 * at + 2]) if (below < heap.length && heap[below]![0] < heap[least]![0]) least = below;
        if (least === at) break;
        [heap[least], heap[at]] = [heap[at]!, heap[least]!];
        at = least;
      }
    }
    return first[1];
  }
}

/** The ways of all lines, by their id. */
export function routes({ walls, grounds, lines }: Sketch): Map<string, Way> {
  const ways = new Map<string, Way>();
  const all = [...walls, ...grounds];
  if (!all.length) return ways;
  const [left, top] = [Math.min(...all.map((box) => box.x)) - 64, Math.min(...all.map((box) => box.y)) - 64];
  const width = Math.max(...all.map((box) => box.x + box.w)) + 64 - left;
  const height = Math.max(...all.map((box) => box.y + box.h)) + 64 - top;
  const step = STEP * Math.max(1, Math.ceil(Math.sqrt((width * height) / (STEP * STEP) / PLACES)));
  const [w, h] = [Math.ceil(width / step), Math.ceil(height / step)];

  const wall = new Uint8Array(w * h);
  const ground = new Uint8Array(w * h);
  function fill(on: Uint8Array, box: Box, around: number) {
    for (let y = Math.ceil((box.y - around - top) / step); y * step + top <= box.y + box.h + around; y++)
      for (let x = Math.ceil((box.x - around - left) / step); x * step + left <= box.x + box.w + around; x++)
        if (x >= 0 && y >= 0 && x < w && y < h) on[y * w + x] = 1;
  }
  for (const box of grounds) fill(ground, box, 0);
  for (const box of walls) fill(wall, box, 6);

  // Which trunk runs through a place, counted from 1, and whether upright.
  const used = new Int32Array(w * h);
  const upright = new Uint8Array(w * h);
  const trunks = new Map<string, number>();
  const cost = new Float32Array(w * h * 4);
  const before = new Int32Array(w * h * 4);
  const done = new Uint16Array(w * h * 4);
  let round = 0;

  function lead({ id, from, to, trunk = id }: Line): Point[] | undefined {
    if (!trunks.has(trunk)) trunks.set(trunk, trunks.size + 1);
    const mine = trunks.get(trunk)!;
    const cell = ({ x, y, out }: Port): [number, number] => [
      Math.round((x - left) / step) + ASIDE[out]![0],
      Math.round((y - top) / step) + ASIDE[out]![1],
    ];
    const ends = to.map((port) => ({ port, at: cell(port) }));
    // The steps there at least, and the bends at least: never too many, so that the best way is found.
    function far(x: number, y: number, way: number) {
      let least = Infinity;
      for (const { at, port } of ends) {
        const [dx, dy] = [at[0] - x, at[1] - y];
        const into = (port.out + 2) & 3;
        const straight = way === into && (way & 1 ? !dx && dy * ASIDE[way]![1] >= 0 : !dy && dx * ASIDE[way]![0] >= 0);
        const rest = Math.abs(dx) + Math.abs(dy) + (straight ? 0 : way === into ? 2 * TURN : TURN);
        if (rest < least) least = rest;
      }
      return least;
    }
    cost.fill(Infinity);
    round += 1;
    const queue = new Queue();
    const starts = new Map<number, Port>();
    for (const port of from) {
      const [x, y] = cell(port);
      if (x < 0 || y < 0 || x >= w || y >= h || wall[y * w + x]) continue;
      const state = (y * w + x) * 4 + port.out;
      cost[state] = 0;
      before[state] = -1;
      starts.set(state, port);
      queue.push(far(x, y, port.out), state);
    }
    for (let state = queue.pop(); state !== undefined; state = queue.pop()) {
      const way = state & 3;
      const place = state >> 2;
      // Taken up again from a better side meanwhile.
      if (done[state] === round) continue;
      done[state] = round;
      const x = place % w;
      const y = (place - x) / w;
      const end = ends.find(({ port, at }) => at[0] === x && at[1] === y && ((port.out + 2) & 3) === way);
      if (end) return trace(state, end.port);
      for (let next = 0; next < 4; next++) {
        if (((next + 2) & 3) === way) continue;
        const nx = x + (next === 0 ? 1 : next === 2 ? -1 : 0);
        const ny = y + (next === 1 ? 1 : next === 3 ? -1 : 0);
        const there = ny * w + nx;
        if (nx < 0 || ny < 0 || nx >= w || ny >= h || wall[there]) continue;
        let more = 1 + (next !== way ? TURN : 0) + (ground[there] ? 1.5 : 0);
        // Along another line costs much, across it little.
        if (used[there] && used[there] !== mine) more += upright[there] === (next & 1) ? 14 : 2;
        const sum = cost[state]! + more;
        const to = there * 4 + next;
        if (sum < cost[to]! - 1e-4) {
          cost[to] = sum;
          before[to] = state;
          queue.push(sum + far(nx, ny, next), to);
        }
      }
    }
    return undefined;

    function trace(last: number, end: Port) {
      const points: Point[] = [{ x: end.x, y: end.y }];
      let first = last;
      for (let state = last; state >= 0; state = before[state]!) {
        const place = state >> 2;
        const x = place % w;
        points.push({ x: x * step + left, y: ((place - x) / w) * step + top });
        used[place] = mine;
        upright[place] = state & 1;
        first = state;
      }
      const start = starts.get(first)!;
      points.push({ x: start.x, y: start.y });
      points.reverse();
      // Only where it bends.
      return points.filter((point, at) => {
        const [a, b] = [points[at - 1], points[at + 1]];
        return !a || !b || !((a.x === point.x && point.x === b.x) || (a.y === point.y && point.y === b.y));
      });
    }
  }

  for (const line of lines) {
    // Walled in on all sides: then straight through.
    const points = lead(line) ?? [line.from[0]!, line.to[0]!].map(({ x, y }) => ({ x, y }));
    ways.set(line.id, { points });
  }

  // What is written on a line finds a place on it where nothing else is.
  const pieces = lines.flatMap(({ id }) =>
    ways.get(id)!.points.slice(1).map((b, at) => {
      const a = ways.get(id)!.points[at]!;
      return { id, x: Math.min(a.x, b.x), y: Math.min(a.y, b.y), w: Math.abs(a.x - b.x) + 1, h: Math.abs(a.y - b.y) + 1 };
    }),
  );
  const taken = [...walls];
  for (const { id, label } of lines) {
    if (!label) continue;
    const way = ways.get(id)!;
    const spots = way.points
      .slice(1)
      .map((b, at) => ({ a: way.points[at]!, b, long: Math.abs(way.points[at]!.x - b.x) + Math.abs(way.points[at]!.y - b.y) }))
      .sort((one, other) => other.long - one.long)
      .flatMap(({ a, b, long }) => {
        // From the middle of a piece to its ends.
        const count = Math.floor(long / 2 / STEP);
        const parts = Array.from({ length: 2 * count + 1 }, (_, at) => 0.5 + (Math.ceil(at / 2) * (at % 2 ? STEP : -STEP)) / (long || 1));
        return parts.map((part) => ({ x: a.x + (b.x - a.x) * part, y: a.y + (b.y - a.y) * part }));
      });
    const box = ({ x, y }: Point) => ({ x: x - label / 2, y: y - LABEL / 2, w: label, h: LABEL });
    const free = spots.filter((spot) => !taken.some((other) => hit(other, box(spot))));
    // At best beside all lines; else over one, which the words interrupt.
    way.label = free.find((spot) => !pieces.some((piece) => piece.id !== id && hit(piece, box(spot)))) ?? free[0];
    if (way.label) taken.push(box(way.label));
  }
  return ways;
}

/** A way as the path of an SVG, its corners round. */
export const path = (points: Point[]) =>
  points
    .map((point, at) => {
      const [a, b] = [points[at - 1], points[at + 1]];
      if (!a) return `M${point.x} ${point.y}`;
      if (!b) return `L${point.x} ${point.y}`;
      const long = (to: Point) => Math.hypot(to.x - point.x, to.y - point.y);
      const round = Math.min(6, long(a) / 2, long(b) / 2);
      const toward = (to: Point) =>
        `${point.x + ((to.x - point.x) / (long(to) || 1)) * round} ${point.y + ((to.y - point.y) / (long(to) || 1)) * round}`;
      return `L${toward(a)}Q${point.x} ${point.y} ${toward(b)}`;
    })
    .join("");

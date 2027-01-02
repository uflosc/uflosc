// SPDX-License-Identifier: AGPL-3.0-or-later
// Where things are drawn: where somebody put them, else in rows. Machines placed on a host are stacked inside it.
import type { Cloud } from "./api";

export type Point = { x: number; y: number };
export type Box = Point & { w: number; h: number };

export const GRID = 8;
export const VM = { w: 184, h: 72 };
export const NETWORK = { w: 200, h: 56 };
// Beside the machines there is room for the lines to them.
const HOST_W = 248;
/** The part of a host that says what it is. */
export const HOST_HEAD = 56;
const GAP = 16;

export const snap = (value: number) => Math.round(value / GRID) * GRID;

export const contains = (box: Box, point: Point) =>
  point.x >= box.x && point.x <= box.x + box.w && point.y >= box.y && point.y <= box.y + box.h;

const overlap = (a: Box, b: Box) =>
  a.x < b.x + b.w + GAP && b.x < a.x + a.w + GAP && a.y < b.y + b.h + GAP && b.y < a.y + a.h + GAP;

/** The first free spot in the row at `y`, given what is drawn already. */
function free(drawn: Iterable<Box>, y: number, size: { w: number; h: number }): Box {
  const box = { x: 48, y, ...size };
  const others = [...drawn];
  for (let hit = others.find((other) => overlap(box, other)); hit; hit = others.find((other) => overlap(box, other)))
    // With room for the lines between them, and what is written on those.
    box.x = hit.x + hit.w + 6 * GAP;
  return box;
}

/** The boxes of everything, by id. `held` is what is being dragged, which is where the pointer is. */
export function layout(cloud: Cloud, held: ({ id: string } & Point) | null): Map<string, Box> {
  const places = new Map<string, Point>(cloud.places.map(({ id, x, y }) => [id, { x, y }]));
  const boxes = new Map<string, Box>();
  const onHost = (id: string) => cloud.vms.filter((vm) => vm.host === id);
  const rows = [
    ...cloud.networks.map(({ id }) => ({ id, y: 48, size: NETWORK })),
    ...cloud.hosts.map(({ id }) => {
      const count = Math.max(1, onHost(id).length);
      return { id, y: 200, size: { w: HOST_W, h: HOST_HEAD + count * (VM.h + GAP) } };
    }),
    ...cloud.vms.filter((vm) => !vm.host).map(({ id }) => ({ id, y: 200, size: VM })),
  ];
  // What somebody placed stays; the rest goes around it.
  for (const { id, size } of rows) {
    const place = places.get(id);
    if (place) boxes.set(id, { ...place, ...size });
  }
  for (const { id, y, size } of rows) if (!boxes.has(id)) boxes.set(id, free(boxes.values(), y, size));
  // The rest stays where it is while something is dragged past it.
  const dragged = held && boxes.get(held.id);
  if (held && dragged) boxes.set(held.id, { ...dragged, x: held.x, y: held.y });
  for (const { id } of cloud.hosts) {
    const host = boxes.get(id)!;
    onHost(id).forEach((vm, at) => {
      const y = host.y + HOST_HEAD + at * (VM.h + GAP);
      const inside = { x: host.x + (HOST_W - VM.w) / 2, y };
      boxes.set(vm.id, { ...(held?.id === vm.id ? held : inside), ...VM });
    });
  }
  return boxes;
}

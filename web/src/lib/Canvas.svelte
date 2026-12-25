<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The plan of the cloud: networks, hosts and machines, moved with the mouse, a finger or the arrow keys. A machine
     dropped on a host is placed there; dropped beside it, it is not placed any more. -->
<script lang="ts" module>
  /** How a change is marked, not by its colour alone. */
  export const SIGNS: Record<Happens, string> = { new: "+", changed: "~", removed: "−" };
</script>

<script lang="ts">
  import { agentOn, runs, stateOf, type Cloud, type Happens, type Kind, type Rule, type Selection, type Side } from "./api";
  import { GRID, contains, layout, snap, type Box, type Point } from "./layout";
  import { brief, services, title } from "./rules";

  let {
    cloud,
    selection,
    editable,
    happens = {},
    select,
    move,
    assign,
  }: {
    cloud: Cloud;
    selection: Selection;
    editable: boolean;
    /** By id, what a text would do to a thing: the plan is a preview. */
    happens?: Record<string, Happens>;
    select: (selection: Selection) => void;
    move: (places: ({ id: string } & Point)[]) => Promise<void>;
    assign: (vm: string, host: string | null) => Promise<boolean>;
  } = $props();

  type Drag = { id: string; kind: Kind; from: Point; start: Point; moved: boolean };

  let view = $state({ x: 0, y: 0, zoom: 1 });
  let drag = $state<Drag | null>(null);
  let held = $state<({ id: string } & Point) | null>(null);
  let pan: { from: Point; start: Point } | null = null;

  const boxes = $derived(layout(cloud, held));
  const wires = $derived(
    cloud.vms.flatMap((vm) =>
      vm.interfaces.map(({ network }) => {
        const [a, b] = [boxes.get(network)!, boxes.get(vm.id)!];
        // Into the side of the machine that faces the network, so that stacked machines do not hide each other's.
        const below = b.y >= a.y + a.h / 2;
        const [x1, y1] = [a.x + a.w / 2, below ? a.y + a.h : a.y];
        const right = x1 > b.x + b.w / 2;
        const [x2, y2] = [right ? b.x + b.w : b.x, b.y + b.h / 2];
        const bend = Math.max(32, Math.abs(y2 - y1) / 2) * (below ? 1 : -1);
        const side = right ? 48 : -48;
        const lit = selection?.id === network || selection?.id === vm.id;
        return { key: `${network} ${vm.id}`, lit, d: `M${x1} ${y1}C${x1} ${y1 + bend} ${x2 + side} ${y2} ${x2} ${y2}` };
      }),
    ),
  );
  /** The way of an arrow: between the sides that face each other, or around the right of things above each other. */
  function arrow(a: Box, b: Box, nth: number) {
    // Out below the middle and in above it, so that two directions are two arrows; more between the same two spread.
    const [y1, y2] = [a.y + a.h * 0.72 - nth * 7, b.y + b.h * 0.28 + nth * 7];
    if (b.x > a.x + a.w || a.x > b.x + b.w) {
      const right = b.x > a.x;
      const [x1, x2] = [right ? a.x + a.w : a.x, right ? b.x : b.x + b.w];
      const bend = Math.max(24, Math.abs(x2 - x1) / 2) * (right ? 1 : -1);
      return { d: `M${x1} ${y1}C${x1 + bend} ${y1} ${x2 - bend} ${y2} ${x2} ${y2}`, x: (x1 + x2) / 2, y: (y1 + y2) / 2, middle: true };
    }
    const [x1, x2] = [a.x + a.w, b.x + b.w];
    const out = Math.max(x1, x2) + 40 + nth * 10;
    return { d: `M${x1} ${y1}C${out} ${y1} ${out} ${y2} ${x2} ${y2}`, x: (x1 + x2) / 8 + out * 0.75 + 4, y: (y1 + y2) / 2, middle: false };
  }

  const arrows = $derived.by(() => {
    const before = new Map<string, number>();
    return cloud.rules.flatMap((rule) => {
      const [a, b] = [boxes.get(rule.from.id), boxes.get(rule.to.id)];
      if (!a || !b) return [];
      const pair = `${rule.from.id} ${rule.to.id}`;
      const nth = before.get(pair) ?? 0;
      before.set(pair, nth + 1);
      const lit = [rule.id, rule.from.id, rule.to.id].includes(selection?.id ?? "");
      return [{ rule, lit, ...arrow(a, b, nth) }];
    });
  });

  // A rule that is being drawn: from the knob of a machine or network to wherever the pointer is.
  let plane = $state<HTMLElement>();
  let line = $state<{ from: Side; at: Point } | null>(null);
  const aim = $derived.by((): Side | undefined => {
    if (!line) return undefined;
    const hit = ({ id }: { id: string }) => id !== line!.from.id && contains(boxes.get(id)!, line!.at);
    const [vm, network] = [cloud.vms.find(hit), cloud.networks.find(hit)];
    return vm ? { kind: "vm", id: vm.id } : network && { kind: "network", id: network.id };
  });
  const drawn = $derived.by(() => {
    if (!line) return "";
    const { x, y, w, h } = boxes.get(line.from.id)!;
    return `M${x + w} ${y + h / 2}L${line.at.x} ${line.at.y}`;
  });

  function draw(event: PointerEvent, from: Side) {
    if (event.button !== 0) return;
    event.stopPropagation();
    (event.currentTarget as Element).setPointerCapture(event.pointerId);
    line = { from, at: pointed(event) };
  }

  const pointed = (event: PointerEvent): Point => {
    const { left, top } = plane!.getBoundingClientRect();
    return { x: (event.clientX - left) / view.zoom, y: (event.clientY - top) / view.zoom };
  };

  function stretch(event: PointerEvent) {
    if (!line) return;
    event.stopPropagation();
    line.at = pointed(event);
  }

  function finish(event: PointerEvent) {
    event.stopPropagation();
    if (line && aim) select({ kind: "rule", id: null, from: line.from, to: aim });
    line = null;
  }

  function pick(event: KeyboardEvent, rule: Rule) {
    if (event.key !== "Enter" && event.key !== " ") return;
    event.preventDefault();
    select({ kind: "rule", id: rule.id });
  }

  const dragged = $derived(drag?.moved && drag.kind === "vm" ? cloud.vms.find((vm) => vm.id === drag!.id) : undefined);
  const target = $derived.by(() => {
    const box = dragged && boxes.get(dragged.id);
    if (!box) return undefined;
    const middle = { x: box.x + box.w / 2, y: box.y + box.h / 2 };
    return cloud.hosts.find((host) => contains(boxes.get(host.id)!, middle));
  });

  function grab(event: PointerEvent, kind: Kind, id: string) {
    if (event.button !== 0) return;
    event.stopPropagation();
    select({ kind, id });
    if (!editable) return;
    (event.currentTarget as Element).setPointerCapture(event.pointerId);
    const { x, y } = boxes.get(id)!;
    drag = { id, kind, from: { x: event.clientX, y: event.clientY }, start: { x, y }, moved: false };
  }

  function pull(event: PointerEvent) {
    if (!drag) return;
    const [dx, dy] = [event.clientX - drag.from.x, event.clientY - drag.from.y];
    if (!drag.moved && Math.hypot(dx, dy) < 4) return;
    drag.moved = true;
    held = { id: drag.id, x: snap(drag.start.x + dx / view.zoom), y: snap(drag.start.y + dy / view.zoom) };
  }

  /** Puts something down. What nobody placed yet is pinned with it, so that it does not give way. */
  function put(id: string, { x, y }: Point) {
    const pinned = new Set(cloud.places.map((place) => place.id));
    const loose = [...cloud.networks, ...cloud.hosts, ...cloud.vms.filter((vm) => !vm.host)]
      .filter((thing) => thing.id !== id && !pinned.has(thing.id))
      .map((thing) => ({ id: thing.id, x: boxes.get(thing.id)!.x, y: boxes.get(thing.id)!.y }));
    return move([{ id, x, y }, ...loose]);
  }

  async function drop() {
    const [was, at, host, vm] = [drag, held, target, dragged];
    drag = null;
    if (was?.moved && at) {
      const place = { x: at.x, y: at.y };
      // On a host that cannot run it, the machine goes back to where it was.
      if (vm && host && host.id !== vm.host) {
        if (runs(host, vm)) await assign(vm.id, host.id);
      } else if (vm?.host && !host) {
        if (await assign(vm.id, null)) await put(vm.id, place);
      } else if (!vm?.host) await put(was.id, place);
    }
    held = null;
  }

  function cancel() {
    drag = held = null;
  }

  async function key(event: KeyboardEvent, kind: Kind, id: string) {
    const steps: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
    const step = steps[event.key];
    if (event.key === "Enter" || event.key === " ") select({ kind, id });
    else if (step && editable && !cloud.vms.some((vm) => vm.id === id && vm.host)) {
      const { x, y } = boxes.get(id)!;
      await put(id, { x: x + step[0] * GRID, y: y + step[1] * GRID });
    } else return;
    event.preventDefault();
  }

  function startPan(event: PointerEvent) {
    if (event.button !== 0) return;
    select(null);
    (event.currentTarget as Element).setPointerCapture(event.pointerId);
    pan = { from: { x: event.clientX, y: event.clientY }, start: { x: view.x, y: view.y } };
  }

  function movePan(event: PointerEvent) {
    if (!pan) return;
    view.x = pan.start.x + event.clientX - pan.from.x;
    view.y = pan.start.y + event.clientY - pan.from.y;
  }

  /** Zooms around a point of the canvas, which stays where it is. */
  function zoom(factor: number, at: Point) {
    const next = Math.min(2, Math.max(0.25, view.zoom * factor));
    const ratio = next / view.zoom;
    view = { x: at.x - (at.x - view.x) * ratio, y: at.y - (at.y - view.y) * ratio, zoom: next };
  }

  function wheel(event: WheelEvent) {
    event.preventDefault();
    const { left, top } = (event.currentTarget as Element).getBoundingClientRect();
    if (event.ctrlKey || event.metaKey)
      zoom(Math.exp(-event.deltaY / 200), { x: event.clientX - left, y: event.clientY - top });
    else view = { ...view, x: view.x - event.deltaX, y: view.y - event.deltaY };
  }

  const wheelable = (node: HTMLElement) => {
    node.addEventListener("wheel", wheel, { passive: false });
    return () => node.removeEventListener("wheel", wheel);
  };

  const hostState = (host: string) => {
    const agent = agentOn(cloud, host);
    if (!agent) return "planned";
    if (!agent.online) return "offline";
    return agent.facts?.problem ? "problem" : "online";
  };
</script>

{#snippet node(kind: Kind, id: string, label: string, content: import("svelte").Snippet)}
  {@const box = boxes.get(id)!}
  {@const mark = happens[id]}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="node {kind} {mark ?? ""}"
    class:selected={selection?.id === id}
    class:held={held?.id === id}
    class:target={aim?.id === id || (target?.id === id && dragged && runs(target, dragged))}
    class:refused={target?.id === id && dragged && !runs(target, dragged)}
    style:transform="translate({box.x}px, {box.y}px)"
    style:width="{box.w}px"
    style:height="{box.h}px"
    role="button"
    tabindex="0"
    aria-label="{label}{mark ? `, ${mark}` : ""}"
    aria-pressed={selection?.id === id}
    onpointerdown={(event) => grab(event, kind, id)}
    onpointermove={pull}
    onpointerup={drop}
    onpointercancel={cancel}
    onkeydown={(event) => key(event, kind, id)}
  >
    {@render content()}
    {#if mark}<span class="sign" aria-hidden="true">{SIGNS[mark]}</span>{/if}
    {#if editable && (kind === "vm" || kind === "network")}
      <!-- For the pointer only: with the keyboard, a rule is made in the panel. -->
      <span
        class="knob"
        class:used={line?.from.id === id}
        title="Draw a rule from here"
        aria-hidden="true"
        onpointerdown={(event) => draw(event, { kind, id })}
        onpointermove={stretch}
        onpointerup={finish}
        onpointercancel={() => (line = null)}
      ></span>
    {/if}
  </div>
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="canvas"
  style:background-position="{view.x}px {view.y}px"
  style:background-size="{24 * view.zoom}px {24 * view.zoom}px"
  onpointerdown={startPan}
  onpointermove={movePan}
  onpointerup={() => (pan = null)}
  onpointercancel={() => (pan = null)}
  {@attach wheelable}
>
  <div class="plane" bind:this={plane} style:transform="translate({view.x}px, {view.y}px) scale({view.zoom})">
    {#each cloud.hosts as host (host.id)}
      {#snippet content()}
        <strong><span class="dot {hostState(host.id)}"></span>{host.name}</strong>
        <small>{host.system === "macos" ? "macOS" : "Linux"} · {host.arch} · {host.driver}</small>
        {#if !cloud.vms.some((vm) => vm.host === host.id)}<span class="empty">{host.driver === "gateway" ? "Connects the other hosts" : "Drop a machine here"}</span>{/if}
      {/snippet}
      {@render node("host", host.id, `Host ${host.name}, ${hostState(host.id)}`, content)}
    {/each}
    <svg class="wires" aria-hidden="true">
      {#each wires as wire (wire.key)}<path d={wire.d} class:lit={wire.lit} />{/each}
    </svg>
    <svg class="rules">
      <defs>
        {#each ["", "lit"] as name (name)}
          <marker id="head{name}" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="9" markerHeight="9" markerUnits="userSpaceOnUse" orient="auto">
            <path class="head {name}" d="M0 0L10 5L0 10z" />
          </marker>
        {/each}
      </defs>
      {#each arrows as { rule, lit, d, x, y, middle } (rule.id)}
        {@const mark = happens[rule.id]}
        <g
          class={mark}
          class:lit
          role="button"
          tabindex="0"
          aria-label="Rule {title(cloud, rule)}, {services(rule)}{mark ? `, ${mark}` : ""}"
          aria-pressed={selection?.id === rule.id}
          onpointerdown={(event) => (event.stopPropagation(), select({ kind: "rule", id: rule.id }))}
          onkeydown={(event) => pick(event, rule)}
        >
          <title>{title(cloud, rule)}: {services(rule)}{rule.note ? ` – ${rule.note}` : ""}</title>
          <path class="wide" {d} />
          <path class="arrow" {d} marker-end="url(#head{lit ? "lit" : ""})" />
          <text {x} {y} text-anchor={middle ? "middle" : "start"} dy="-0.4em">{mark ? `${SIGNS[mark]} ` : ""}{brief(rule)}</text>
        </g>
      {/each}
      {#if line}<path class="arrow drawn" d={drawn} marker-end="url(#headlit)" />{/if}
    </svg>
    {#each cloud.networks as network (network.id)}
      {#snippet content()}
        <strong>{network.name}</strong>
        <small>{network.cidr}{network.closed ? " · closed" : ""}</small>
      {/snippet}
      {@render node("network", network.id, `Network ${network.name}${network.closed ? ", closed" : ""}`, content)}
    {/each}
    {#each cloud.vms as vm (vm.id)}
      {@const state = stateOf(cloud, vm)}
      {#snippet content()}
        <strong><span class="dot {state}"></span>{vm.name}</strong>
        <small>{vm.system === "macos" ? "macOS" : "NixOS"} · {vm.cpus} CPU · {vm.memory_mib / 1024} GiB</small>
        {@const more = vm.ways.length > 1 ? ` +${vm.ways.length - 1}` : ""}
        <small title={vm.ways.map((way) => way.name).join(", ")}>
          {vm.ways[0] ? `↗ ${vm.ways[0].name}${more}` : vm.interfaces.map((i) => i.address).join(", ") || "no network"}
        </small>
      {/snippet}
      {@render node("vm", vm.id, `Machine ${vm.name}, ${state}`, content)}
    {/each}
  </div>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="zoom" onpointerdown={(event) => event.stopPropagation()}>
    <button onclick={() => zoom(1 / 1.25, { x: 0, y: 0 })} aria-label="Zoom out">−</button>
    <button onclick={() => (view = { x: 0, y: 0, zoom: 1 })} aria-label="Back to the start">{Math.round(view.zoom * 100)} %</button>
    <button onclick={() => zoom(1.25, { x: 0, y: 0 })} aria-label="Zoom in">+</button>
  </div>
</div>

<style>
  .canvas {
    position: relative;
    overflow: hidden;
    touch-action: none;
    cursor: grab;
    background-image: radial-gradient(circle, var(--border) 1px, transparent 1px);
  }
  .plane {
    position: absolute;
    transform-origin: 0 0;
  }
  .wires,
  .rules {
    position: absolute;
    overflow: visible;
    width: 1px;
    height: 1px;
    pointer-events: none;
  }
  path {
    fill: none;
    stroke: var(--muted);
    stroke-width: 1.5;
  }
  path.lit {
    stroke: var(--accent);
    stroke-width: 2;
  }
  .rules g {
    pointer-events: auto;
    cursor: pointer;
    outline: none;
  }
  .rules path.arrow {
    stroke: var(--muted-text);
    stroke-dasharray: 5 4;
  }
  .rules path.wide {
    stroke: transparent;
    stroke-width: 14;
    pointer-events: stroke;
  }
  .rules path.head {
    fill: var(--muted-text);
    stroke: none;
  }
  .rules path.head.lit {
    fill: var(--accent);
  }
  .rules path.arrow.drawn,
  .rules g:is(.lit, :hover, :focus-visible) path.arrow {
    stroke: var(--accent);
    stroke-width: 2;
  }
  .rules g:focus-visible path.wide {
    stroke: color-mix(in srgb, var(--accent) 35%, transparent);
  }
  .rules text {
    fill: var(--muted-text);
    stroke: var(--bg);
    stroke-width: 4;
    paint-order: stroke;
    font-size: 11px;
  }
  .rules g.lit text {
    fill: var(--fg);
  }
  .rules g.new path.arrow {
    stroke: var(--good);
  }
  .rules g.changed path.arrow {
    stroke: var(--accent);
  }
  .rules g.removed path.arrow {
    stroke: var(--bad);
    stroke-dasharray: 2 5;
  }
  .rules g.new text {
    fill: var(--good);
  }
  .rules g.changed text {
    fill: var(--accent);
  }
  .rules g.removed text {
    fill: var(--bad);
  }
  .node.new {
    --mark: var(--good);
  }
  .node.changed {
    --mark: var(--accent);
  }
  .node.removed {
    --mark: var(--bad);
    border-style: dashed;
  }
  .node.removed strong {
    text-decoration: line-through;
  }
  .node:is(.new, .changed, .removed) {
    border-color: var(--mark);
    background: color-mix(in srgb, var(--mark) 10%, var(--surface));
  }
  .sign {
    position: absolute;
    top: -10px;
    right: -10px;
    width: 20px;
    border-radius: 50%;
    background: var(--mark);
    color: var(--bg);
    font-size: 0.875rem;
    font-weight: 700;
    line-height: 20px;
    text-align: center;
  }
  .knob {
    position: absolute;
    top: 50%;
    right: -9px;
    width: 18px;
    height: 18px;
    margin-top: -9px;
    box-sizing: border-box;
    border: 2px solid var(--accent);
    border-radius: 50%;
    background: var(--surface);
    cursor: crosshair;
    opacity: 0;
    touch-action: none;
  }
  .node:is(:hover, .selected) .knob,
  .knob.used {
    opacity: 1;
  }
  .node {
    position: absolute;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 2px;
    padding: 8px 12px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--surface);
    cursor: pointer;
    user-select: none;
    touch-action: none;
  }
  .node.host {
    justify-content: flex-start;
    border-style: dashed;
    border-color: var(--muted);
    background: color-mix(in srgb, var(--surface) 55%, transparent);
  }
  .node.network {
    border-radius: 28px;
    padding-inline: 24px;
  }
  .node.selected {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
  }
  .node:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .node.held {
    z-index: 2;
    opacity: 0.9;
    cursor: grabbing;
  }
  .node.target {
    border-style: solid;
    border-color: var(--accent);
  }
  .node.refused {
    border-color: var(--bad);
  }
  strong,
  small {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  strong {
    font-weight: 600;
    font-size: 0.875rem;
  }
  small,
  .empty {
    color: var(--muted-text);
    font-size: 0.75rem;
  }
  .empty {
    margin: auto;
  }
  .dot {
    display: inline-block;
    width: 8px;
    height: 8px;
    margin-right: 6px;
    border-radius: 50%;
    box-sizing: border-box;
    border: 1.5px solid var(--muted-text);
  }
  .dot.online,
  .dot.running {
    border-color: var(--good);
    background: var(--good);
  }
  .dot.problem {
    border-color: var(--bad);
    background: var(--bad);
  }
  .dot.offline,
  .dot.stopped {
    background: var(--muted-text);
  }
  .dot.working {
    border-color: var(--accent);
    background: var(--accent);
  }
  .zoom {
    position: absolute;
    left: 16px;
    bottom: 16px;
    display: flex;
    background: var(--surface);
    border-radius: 4px;
    cursor: default;
  }
</style>

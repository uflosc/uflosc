<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->
<!-- The plan of the cloud: networks, hosts and machines, moved with the mouse, a finger or the arrow keys. A machine
     dropped on a host is placed there; dropped beside it, it is not placed any more. -->
<script lang="ts">
  import { agentOn, runs, stateOf, type Cloud, type Kind, type Selection } from "./api";
  import { GRID, contains, layout, snap, type Point } from "./layout";

  let {
    cloud,
    selection,
    editable,
    select,
    move,
    assign,
  }: {
    cloud: Cloud;
    selection: Selection;
    editable: boolean;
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
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="node {kind}"
    class:selected={selection?.id === id}
    class:held={held?.id === id}
    class:target={target?.id === id && dragged && runs(target, dragged)}
    class:refused={target?.id === id && dragged && !runs(target, dragged)}
    style:transform="translate({box.x}px, {box.y}px)"
    style:width="{box.w}px"
    style:height="{box.h}px"
    role="button"
    tabindex="0"
    aria-label={label}
    aria-pressed={selection?.id === id}
    onpointerdown={(event) => grab(event, kind, id)}
    onpointermove={pull}
    onpointerup={drop}
    onpointercancel={cancel}
    onkeydown={(event) => key(event, kind, id)}
  >
    {@render content()}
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
  <div class="plane" style:transform="translate({view.x}px, {view.y}px) scale({view.zoom})">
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
    {#each cloud.networks as network (network.id)}
      {#snippet content()}
        <strong>{network.name}</strong>
        <small>{network.cidr}</small>
      {/snippet}
      {@render node("network", network.id, `Network ${network.name}`, content)}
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
  .wires {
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

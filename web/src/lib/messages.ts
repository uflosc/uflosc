// SPDX-License-Identifier: AGPL-3.0-or-later
// What needs somebody: read off the cloud, worst first.
import { agentOn, guestOf, madeOf, type Cloud, type Selection } from "./api";
import { waiting } from "./rules";
import { entering, lacking } from "./vpn";
import { certified } from "./zones";

export type Message = {
  state: "problem" | "working" | "offline";
  /** What it is about, as people call it. */
  name: string;
  text: string;
  /** Where something is done about it. */
  about: Selection;
};

/** What the server says as a part of a sentence, as one of its own. A domain name it begins with stays as it is. */
export const sentence = (text: string) =>
  `${/^\S+\.\S/.test(text) ? text[0] : text.slice(0, 1).toUpperCase()}${text.slice(1)}${/[.!?]$/.test(text) ? "" : "."}`;

export function messages(cloud: Cloud): Message[] {
  const all: Message[] = [];
  const say = (state: Message["state"], about: Selection, name: string, ...texts: (string | null | undefined | false)[]) => {
    for (const text of texts) if (text) all.push({ state, about, name, text });
  };
  for (const host of cloud.hosts) {
    const agent = agentOn(cloud, host.id);
    const about = { kind: "host", id: host.id } as const;
    if (!agent) continue;
    if (!agent.online) say("offline", about, host.name, "The agent of this host does not answer.");
    say("problem", about, host.name, agent.facts?.problem);
    const lost = cloud.changing.find((one) => one.host === host.id)?.problem;
    say("problem", about, host.name, lost && sentence(lost));
  }
  for (const { host, name, problem } of cloud.announcements) say("problem", { kind: "host", id: host }, name, problem && sentence(problem));
  for (const vm of cloud.vms) {
    const [made, guest] = [madeOf(cloud, vm), guestOf(cloud, vm.id)];
    const about = { kind: "vm", id: vm.id } as const;
    say("problem", about, vm.name, made?.problem, made?.phase === "missing" && !made.problem && "Its host does not have it any more.", guest?.problem);
    const stays = cloud.leaving.find((one) => one.vm === vm.id)?.problem;
    say("problem", about, vm.name, stays && sentence(stays));
    if (!vm.power && guest && !guest.online) say("offline", about, vm.name, "Its agent does not answer.");
  }
  const ways = cloud.ways.map((way) => ({ way, about: { kind: "way", id: way.name } as Selection }));
  const sent = cloud.redirects.flatMap(({ id, web }) => web.map((way) => ({ way, about: { kind: "redirect", id } as Selection })));
  const place = [cloud.updates].flatMap((way) => (way ? { way, about: { kind: "reports", id: way.name } as Selection } : []));
  for (const { way, about } of [...ways, ...sent, ...place]) {
    const found = way.dns.found.join(", ");
    const wrong = way.dns.state === "elsewhere" && `Its DNS leads to another computer${found ? `: ${found}` : ""}.`;
    say("problem", about, way.name, way.problem && sentence(way.problem.text), wrong, way.dns.state === "missing" && "There is no entry for it in DNS.");
    const left = way.certificate && way.certificate.not_after_ms < Date.now();
    say("problem", about, way.name, left && "Its certificate ran out.");
  }
  if (cloud.updates && !cloud.updates.listens)
    say("problem", { kind: "reports", id: cloud.updates.name }, cloud.updates.name, "The management layer was started without an address for reports of devices.");
  for (const { id, name, problem } of cloud.dynamics) say("problem", { kind: "dynamic", id }, name, problem && sentence(problem));
  if (cloud.vpn) {
    const { vpn } = cloud;
    const about = { kind: "vpn", id: vpn.name } as const;
    say(entering(vpn).state === "working" ? "working" : "problem", about, vpn.name, lacking(cloud, vpn));
    say("problem", about, vpn.name, vpn.problem && sentence(vpn.problem.text), certified(vpn).says === "ran out" && "Its certificate ran out.");
    for (const name of vpn.still_in) say("working", about, name, "Was removed, and may still get in until its host has confirmed that.");
  }
  for (const zone of cloud.zones) {
    const about = { kind: "zone", id: zone.name } as const;
    const { state, ds, problem } = zone.delegation;
    for (const server of zone.foreign) say("problem", about, zone.name, server.problem && `${server.name}: ${server.problem}`);
    if (state === "unknown") continue;
    say(state === "missing" ? "working" : "problem", about, zone.name, problem && sentence(problem));
    if (problem) continue;
    say("working", about, zone.name, state === "missing" && "Not entered yet in the domain above.");
    say("problem", about, zone.name, state === "other" && "The domain above leads to other name servers.");
    say("problem", about, zone.name, ds === "wrong" && "The entry for DNSSEC in the domain above is a wrong one.");
    say("working", about, zone.name, ds === "none" && !!zone.ds && "The entry for DNSSEC is missing in the domain above.");
  }
  for (const { zone, hosts } of cloud.copies)
    for (const { host, problem, expired } of hosts) {
      if (!agentOn(cloud, host)) continue;
      const text = problem ?? (expired ? "what it has is too old to answer with" : "");
      say("problem", { kind: "zone", id: zone }, zone, text && `${cloud.hosts.find(({ id }) => id === host)?.name ?? "A host"}: ${text}.`);
    }
  for (const name of waiting(cloud)) {
    const host = cloud.hosts.find((host) => host.name === name);
    say("working", host ? { kind: "host", id: host.id } : null, name, "Has not confirmed the rules as they are now.");
  }
  const order = { problem: 0, offline: 1, working: 2 };
  return all.sort((a, b) => order[a.state] - order[b.state]);
}

/** What something is called, within a sentence: names such as DynDNS keep their capitals. */
export const inside = (label: string) => (/[A-Z].*[A-Z]/.test(label) ? label : label.toLowerCase());

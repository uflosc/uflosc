// SPDX-License-Identifier: AGPL-3.0-or-later
// The client of the uflosc API, typed from api/openapi.json (`pnpm api` writes api-types.ts).
import { createClient } from "@kernoid/sdk/openapi";
import type { components, paths } from "./api-types";

// The header tells the server that the request comes from this page, not from another site.
export const csrf = { "kernoid-csrf": "1" };
export const api = createClient<paths>({ baseUrl: "/", headers: csrf });

type Schemas = components["schemas"];
export type Cloud = Schemas["CloudView"];
export type Network = Schemas["Network"];
export type Outside = Schemas["Outside"];
export type Vm = Schemas["Vm"];
export type Host = Schemas["Host"];
export type Guest = Schemas["GuestView"];
export type Build = Schemas["Build"];
export type NewNetwork = Schemas["NewNetwork"];
export type NewVm = Schemas["NewVm"];
export type NewHost = Schemas["NewHost"];
export type Event = Schemas["EventView"];
export type Change = Schemas["ChangeView"];
export type Rule = Schemas["Rule"];
export type Zone = Schemas["ZoneView"];
export type Way = Schemas["WayView"];
export type Redirect = Schemas["RedirectView"];
export type Transfer = Schemas["TransferView"];
/** A zone that is managed elsewhere, which hosts fetch. */
export type Fetched = Schemas["CopyView"];
/** A name whose address a device elsewhere reports. */
export type Dynamic = Schemas["DynamicView"];
/** One that was made now, with its password. */
export type Made = Schemas["DynamicMade"];
export type Secret = Schemas["SecretView"];
export type RecordData = Schemas["RecordData"];
export type Side = Schemas["Side"];
export type Service = Schemas["Service"];
export type Reach = Schemas["ReachView"];

export type Preview = Schemas["PreviewView"];
export type Picture = Schemas["Picture"];
export type Since = Schemas["SinceView"];
export type Announced = Schemas["AnnouncementView"];
export type Happens = Schemas["Happens"];

/** What the side panel shows: something of the cloud, something new, or the overview. */
/** What the designer draws. */
export type Drawn = "network" | "vm" | "host" | "rule";
/** Zones, web addresses and the place where devices report go by their names, and so does the VPN. */
export type Kind = Drawn | "zone" | "way" | "redirect" | "dynamic" | "reports" | "device" | "vpn";
/** A new rule may come with one of its sides, or both. */
export type Selection = { kind: Kind; id: string | null; from?: Side; to?: Side } | null;

/** The guest that is a machine of the plan, if its agent has joined. */
export const guestOf = (cloud: Cloud, vm: string) => cloud.guests.find((guest) => guest.vm === vm);

/** The agent on a host, if one has joined. */
export const agentOn = (cloud: Cloud, host?: string | null) => cloud.host_agents.find((agent) => agent.host === host);

/** Whether somebody here may open the console of a machine, and it can be opened now. */
export const opens = (cloud: Cloud, vm: string) => cloud.me.console && cloud.consoles.some((one) => one.vm === vm && !one.problem);

/** A machine as the agent on its host sees it, once it was asked to run. */
export const madeOf = (cloud: Cloud, vm: Vm) =>
  agentOn(cloud, vm.host)?.machines.find((machine) => machine.id === vm.id);

/** Whether the last wish is still on its way: not taken up by the host yet, or being worked on. */
export function pending(cloud: Cloud, vm: Vm) {
  const made = madeOf(cloud, vm);
  return !!vm.power && (!made || made.answered < vm.power.asked || made.phase === "working");
}

/** How a machine is, in one word: by its host if uflosc made it, else by the agent in it. */
export function stateOf(cloud: Cloud, vm: Vm) {
  const guest = guestOf(cloud, vm.id);
  if (vm.power) {
    if (!agentOn(cloud, vm.host)?.online) return "host offline";
    if (pending(cloud, vm)) return "working";
    const made = madeOf(cloud, vm)!;
    if (made.problem || made.phase === "missing" || guest?.problem) return "problem";
    return made.phase;
  }
  if (!guest) return "planned";
  if (!guest.online) return "offline";
  return guest.problem ? "problem" : "online";
}

/** How a host is, in one word. */
export function hostState(cloud: Cloud, host: string) {
  const agent = agentOn(cloud, host);
  if (!agent) return "planned";
  if (!agent.online) return "offline";
  return agent.facts?.problem ? "problem" : "online";
}

/** A moment, with its day unless it is today. */
export function when(time_ms: number) {
  const time = new Date(time_ms);
  const today = time.toDateString() === new Date().toDateString();
  return today ? time.toLocaleTimeString([], { timeStyle: "short" }) : time.toLocaleString([], { dateStyle: "medium", timeStyle: "short" });
}

/** How long something is ago, roughly. */
export function ago(seconds: number) {
  if (seconds < 10) return "just now";
  if (seconds < 60) return `${seconds} s ago`;
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? `${minutes} min ago` : `${Math.floor(minutes / 60)} h ${minutes % 60} min ago`;
}

/** How a system and an architecture are written for people. */
export const SYSTEMS: Record<Vm["system"], string> = { nixos: "NixOS", macos: "macOS" };
export const ARCHS = ["x86_64", "aarch64", "riscv64"] as const;

/** Whether a host can run a machine – the rule of uflosc-core, to show it before anything is asked. */
export const runs = (host: Host, vm: Pick<Vm, "system" | "arch">) =>
  host.driver !== "gateway" && host.arch === vm.arch && (vm.system !== "macos" || host.system === "macos");

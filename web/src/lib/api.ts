// SPDX-License-Identifier: AGPL-3.0-or-later
// The client of the uflosc API, typed from api/openapi.json (`pnpm api` writes api-types.ts).
import createClient from "openapi-fetch";
import type { components, paths } from "./api-types";

// The header tells the server that the request comes from this page, not from another site.
export const csrf = { "kernoid-csrf": "1" };
export const api = createClient<paths>({ baseUrl: "/", headers: csrf });

type Schemas = components["schemas"];
export type Cloud = Schemas["CloudView"];
export type Network = Schemas["Network"];
export type Vm = Schemas["Vm"];
export type Host = Schemas["Host"];
export type Guest = Schemas["GuestView"];
export type NewNetwork = Schemas["NewNetwork"];
export type NewVm = Schemas["NewVm"];
export type NewHost = Schemas["NewHost"];
export type Change = Schemas["ChangeView"];

/** What the side panel shows: something of the cloud, something new, or the overview. */
export type Kind = "network" | "vm" | "host";
export type Selection = { kind: Kind; id: string | null } | null;

/** The guest that is a machine of the plan, if its agent has joined. */
export const guestOf = (cloud: Cloud, vm: string) => cloud.guests.find((guest) => guest.vm === vm);

/** Whether a host can run a machine – the rule of uflosc-core, to show it before anything is asked. */
export const runs = (host: Host, vm: Pick<Vm, "system" | "arch">) =>
  host.arch === vm.arch && (vm.system !== "macos" || host.system === "macos");

// SPDX-License-Identifier: AGPL-3.0-or-later
// Records of a zone as they are typed: what they say in one line, and back.
import type { Cloud, RecordData } from "./api";
import { short } from "./zones";

export type Type = RecordData["type"];
export const TYPES: { [type in Type]: string } = {
  MX: "takes the mail",
  TXT: "a text: SPF, DKIM, a proof",
  A: "an address of IPv4",
  AAAA: "an address of IPv6",
  CNAME: "another name for it",
  SRV: "where a service is",
  CAA: "who may make certificates",
  TLSA: "which certificate a server has (DANE)",
  NS: "another name server answers",
};

export function says(data: RecordData): string {
  switch (data.type) {
    case "A":
    case "AAAA":
      return data.address;
    case "CNAME":
      return data.target;
    case "MX":
      return `${data.preference} ${data.server}`;
    case "TXT":
      return data.text;
    case "SRV":
      return `${data.priority} ${data.weight} ${data.port} ${data.target}`;
    case "CAA":
      return `${data.tag} ${data.value}`;
    case "TLSA":
      return `${data.usage} ${data.selector} ${data.matching} ${data.digest}`;
    case "NS":
      return data.server;
  }
}

export const fresh = () => ({
  name: "",
  type: "MX" as Type,
  /** What it says, but for the numbers and the tag. */
  to: "",
  preference: 10 as number | null,
  priority: 0 as number | null,
  weight: 0 as number | null,
  port: 443 as number | null,
  tag: "issue" as "issue" | "issuewild" | "iodef",
});
export type Draft = ReturnType<typeof fresh>;

export function draftOf({ name, data }: Cloud["records"][number], zone: string): Draft {
  const start = { ...fresh(), name: short(name, zone), type: data.type };
  switch (data.type) {
    case "A":
    case "AAAA":
      return { ...start, to: data.address };
    case "CNAME":
      return { ...start, to: data.target };
    case "MX":
      return { ...start, to: data.server, preference: data.preference };
    case "TXT":
      return { ...start, to: data.text };
    case "SRV":
      return { ...start, to: data.target, priority: data.priority, weight: data.weight, port: data.port };
    case "CAA":
      return { ...start, to: data.value, tag: data.tag };
    case "TLSA":
      return { ...start, to: says(data) };
    case "NS":
      return { ...start, to: data.server };
  }
}

const v4 = (text: string) => /^(\d{1,3}\.){3}\d{1,3}$/.test(text) && text.split(".").every((part) => Number(part) < 256);
const v6 = (text: string) => text.includes(":") && URL.canParse(`http://[${text}]`);

/** What is typed, or what is wrong with it. */
export function wanted(draft: Draft): RecordData | string {
  const to = draft.to.trim();
  const { type } = draft;
  if (!to) return "It has to say something.";
  switch (type) {
    case "A":
      return v4(to) ? { type, address: to } : "An address of IPv4, such as 203.0.113.7.";
    case "AAAA":
      return v6(to) ? { type, address: to } : "An address of IPv6, such as 2001:db8::7.";
    case "CNAME":
      return { type, target: to };
    case "MX":
      return { type, preference: draft.preference ?? 0, server: to };
    case "TXT":
      return { type, text: to };
    case "SRV":
      return { type, priority: draft.priority ?? 0, weight: draft.weight ?? 0, port: draft.port ?? 0, target: to };
    case "CAA":
      return { type, tag: draft.tag, value: to };
    case "TLSA": {
      const [, usage, selector, matching, digest] = /^(\d)\s+(\d)\s+(\d)\s+([\da-f\s]+)$/i.exec(to) ?? [];
      if (!digest) return "Three numbers and a digest in hexadecimal, such as 3 1 1 and 64 digits.";
      return { type, usage: Number(usage), selector: Number(selector), matching: Number(matching), digest };
    }
    case "NS":
      return { type, server: to };
  }
}

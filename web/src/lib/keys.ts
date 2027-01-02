// SPDX-License-Identifier: AGPL-3.0-or-later
// Keys (TSIG) two name servers show each other, as they are typed in a form.
import type { Cloud } from "./api";

export type Algorithm = Cloud["transfers"][number]["keys"][number]["algorithm"];
export const ALGORITHMS: Algorithm[] = ["hmac-sha256", "hmac-sha384", "hmac-sha512"];
/** One that is there already has no secret here: nobody is told it again. */
export type Key = { name: string; algorithm: Algorithm; by: "kept" | "us" | "them"; secret: string };

export const freshKey = (): Key => ({ name: "", algorithm: "hmac-sha256", by: "us", secret: "" });
export const keptKeys = (keys: { name: string; algorithm: Algorithm }[]) => keys.map(({ name, algorithm }): Key => ({ name, algorithm, by: "kept", secret: "" }));
export const keyBody = ({ name, algorithm, by, secret }: Key) =>
  by === "kept" ? { name } : { name: name.trim() || null, algorithm, secret: by === "them" ? secret.trim() : null };
/** Addresses, one per line or otherwise apart. */
export const lines = (text: string) => text.split(/[\s,]+/).filter(Boolean);

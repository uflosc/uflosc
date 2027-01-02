// SPDX-License-Identifier: AGPL-3.0-or-later
// The device that was let in just now, with its private key. That is here and nowhere else, until somebody says the device has it.
export type Enrolled = { id: string; name: string; secret: string };

let enrolled = $state.raw<Enrolled | null>(null);

export const toSetUp = () => enrolled;
export const enroll = (device: Enrolled) => void (enrolled = device);
export const isSetUp = () => void (enrolled = null);

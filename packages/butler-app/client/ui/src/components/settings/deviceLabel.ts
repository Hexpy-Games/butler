import { appCopy } from "@/app/copy.ts";
import type { PairedDevice } from "./securityApi";

/** A device's own name, else where and how it connected, in the UI language. */
export function deviceLabel({ name, kind, origin }: Pick<PairedDevice, "name" | "kind" | "origin">): string {
  const copy = appCopy.settings.security;
  return name || `${copy.deviceOrigins[origin]} · ${copy.deviceKinds[kind]}`;
}

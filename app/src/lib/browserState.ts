import type { IntegrationStatus } from "./api";

/** `closed`: set up before but quiet now, because the browser is closed (the extension says hello
 *  on browser start and every few minutes while it runs). Not a warning: it connects by itself. */
export type BrowserState = "unknown" | "connected" | "closed" | "missing";

export function browserState(status: Pick<IntegrationStatus, "extensionConnected" | "lastSeen"> | null): BrowserState {
  if (!status) return "unknown";
  if (status.extensionConnected) return "connected";
  return status.lastSeen ? "closed" : "missing";
}

import { expect, it } from "vitest";
import { wantsBrowser } from "./present";
import type { DownloadItem } from "./types";

const item = (error: string, more: Partial<DownloadItem> = {}) => ({ kind: "http", status: "failed", error, ...more }) as DownloadItem;

// The words are prism-engine's (`EngineError::user_message`).
it("offers the browser where the server refused only the app", () => {
  expect(wantsBrowser(item("Access to the file was denied by the server (HTTP 403)."))).toBe(true);
  expect(wantsBrowser(item("This site lets only a web browser download the file (it checks for robots). Download it in your browser."))).toBe(true);
  expect(wantsBrowser(item("The server sent a web page instead of the file. The link may have expired or may only work in the browser."))).toBe(true);
  expect(wantsBrowser(item("The file was not found on the server (HTTP 404)."))).toBe(false);
  expect(wantsBrowser(item("Access to the file was denied by the server (HTTP 403)."), "downloading")).toBe(false);
  expect(wantsBrowser(item("Access to the file was denied by the server (HTTP 403).", { kind: "video" } as Partial<DownloadItem>))).toBe(false);
});

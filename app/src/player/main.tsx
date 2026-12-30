import { createRoot } from "react-dom/client";
import type { Does } from "./model";
import { Player, type News } from "./Player";
import "./player.css";

declare global {
  interface Window {
    /** Called by the film window's program. */
    adm?: (news: News) => void;
    ipc?: { postMessage(m: string): void };
  }
}

const early: News[] = [];
window.adm = (n) => void early.push(n);
const tell = (d: Does) => window.ipc?.postMessage(JSON.stringify(d));
const listen = (on: (n: News) => void) => {
  window.adm = on;
  early.splice(0).forEach(on);
};

const root = createRoot(document.getElementById("root")!);
if (import.meta.env.DEV && !window.ipc) {
  void import("./demo").then((d) => root.render(<Player tell={d.tell} listen={d.listen} />));
} else root.render(<Player tell={tell} listen={listen} />);

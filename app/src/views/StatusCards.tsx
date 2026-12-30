import { useEffect, useMemo, useRef, useState } from "react";
import { Switch } from "../components/Controls";
import { Sparkline } from "../components/Visuals";
import { Icon } from "../design/icons";
import { actions, patchSettings } from "../lib/actions";
import { browserState } from "../lib/browserState";
import { formatBytes, formatSpeed } from "../lib/format";
import { t, tr } from "../lib/i18n";
import { Ring } from "../lib/ring";
import { useApp } from "../lib/store";
import { useUi } from "../lib/ui";
import { useExtensionStatus } from "./BrowserConnect";

/** Total speed with a 60-sample sparkline (1 sample/s, component-level ring buffer). */
export function SpeedCard({ rail = false }: { rail?: boolean }) {
  const ring = useRef(new Ring(60));
  const [samples, setSamples] = useState<number[]>([]);
  const limiter = useApp((s) => s.settings?.downloads.speedLimiterEnabled ?? false);
  const limit = useApp((s) => s.settings?.downloads.speedLimit ?? 0);
  const [peak, setPeak] = useState(0);

  useEffect(() => {
    const sample = () => {
      const total = Object.values(useApp.getState().progress).reduce((sum, p) => sum + (p.speed || 0), 0);
      ring.current.push(total);
      setSamples(ring.current.values());
      setPeak((p) => Math.max(p, total));
    };
    sample();
    const timer = window.setInterval(sample, 1000);
    return () => window.clearInterval(timer);
  }, []);

  const now = samples[samples.length - 1] ?? 0;
  const [num, unit] = useMemo(() => {
    const s = formatSpeed(now);
    if (s === "—") return ["0", "B/s"];
    const i = s.indexOf(" ");
    return [s.slice(0, i), s.slice(i + 1)];
  }, [now]);

  return (
    <section className="speedcard" aria-label={t("Total speed")} data-tip={rail ? t("Total speed") : undefined}>
      <div className="speedcard__top">
        <span className="t-overline">{t("Total speed")}</span>
      </div>
      <div className="speedcard__val tnum">
        {num}
        <small>{unit}</small>
      </div>
      <Sparkline samples={samples.length > 1 ? samples : [0, 0]} />
      <div className="speedcard__row">
        <button type="button" className="linklike" onClick={() => void actions.toggleLimiter()} data-tip={t("Toggle speed limiter")} data-kbd="Ctrl L">
          <Icon name="speed-limiter" size={13} /> {tr("Limit {limit}", { limit: <b>{limiter ? `${formatBytes(limit)}/s` : t("Off")}</b> })}
        </button>
        <span>{tr("Peak {speed}", { speed: <b>{formatSpeed(peak)}</b> })}</span>
      </div>
    </section>
  );
}

const openBrowserSettings = () => useUi.getState().openSheet({ kind: "settings", section: "browser" });

/**
 * The browser extension at a glance: is it connected, and does it hand its downloads over? The
 * switch is Settings › File types & capture › "Take over downloads from the browser"; the rest of
 * the card opens Settings › Browser integration. `rail`: just the icon, for the narrow sidebar.
 */
export function BrowserCard({ rail = false }: { rail?: boolean }) {
  const { status } = useExtensionStatus(30_000);
  const capture = useApp((s) => s.settings?.capture.enabled ?? true);
  const state = browserState(status);
  const word = { connected: t("connected"), closed: t("closed"), missing: t("not connected"), unknown: "…" }[state];
  const tone = { connected: "text-success", closed: "text-tertiary", missing: "text-warning", unknown: "text-tertiary" }[state];
  const tip =
    state === "connected" ? t("The browser extension is connected") : state === "closed" ? t("Prism connects when your browser is open") : t("Set up browser integration");

  if (rail) {
    return (
      <button type="button" className="tb-btn browser-rail" data-state={state} aria-label={t("Browser integration")} data-tip={tip} onClick={openBrowserSettings}>
        <Icon name="browser" size={16} />
      </button>
    );
  }
  return (
    <section className="browsercard" data-state={state} aria-label={t("Browser integration")}>
      <button type="button" className="browsercard__status" onClick={openBrowserSettings} data-tip={tip}>
        <span className="browsercard__icon">
          <Icon name="browser" size={17} />
        </span>
        <span className="ellipsis">{tr("Browser {status}", { status: <span className={tone}>{word}</span> })}</span>
        <Icon name="chevron-right" size={14} className="browsercard__go" />
      </button>
      <div className="browsercard__capture">
        <span>{capture ? t("Downloads come here") : t("Downloads stay in the browser")}</span>
        <Switch checked={capture} label={t("Take over downloads from the browser")} onChange={(enabled) => void patchSettings({ capture: { enabled } })} />
      </div>
    </section>
  );
}

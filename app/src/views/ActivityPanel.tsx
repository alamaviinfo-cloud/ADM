import { type RefObject, useMemo } from "react";
import { FileTile } from "../components/Visuals";
import { Icon } from "../design/icons";
import { recentlyFinished } from "../lib/activity";
import { actions } from "../lib/actions";
import { formatAgo, formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { IS_MAC } from "../lib/platform";
import { useApp } from "../lib/store";
import { BrowserCard, SpeedCard } from "./StatusCards";

/** The column on the right of a wide window: speed, the browser, and what finished lately. */
export function ActivityPanel({ edge }: { edge: RefObject<HTMLElement | null> }) {
  const items = useApp((s) => s.items);
  const missing = useApp((s) => s.missing);
  const recent = useMemo(() => recentlyFinished(items), [items]);
  const folder = IS_MAC ? t("Show in Finder") : t("Open folder");
  return (
    <aside ref={edge} className="activity" data-tauri-drag-region="deep" aria-label={t("Activity")}>
      <SpeedCard />
      <BrowserCard />
      <h2 className="activity__title">{t("Recently finished")}</h2>
      {recent.length ? (
        <ul className="activity__list">
          {recent.map((i) => (
            <li key={i.id} className="activity__item">
              <button type="button" className="activity__open" disabled={!!missing[i.id]} title={i.fileName} onClick={() => actions.open(i.id)}>
                <FileTile item={i} size={34} thumbWidth={44} />
                <span className="activity__text">
                  <span className="activity__name">{i.fileName}</span>
                  <span className="activity__meta tnum">
                    {formatBytes(i.size ?? i.downloaded)} · {formatAgo(i.finishedAt ?? 0)}
                  </span>
                </span>
              </button>
              <button type="button" className="tb-btn activity__reveal" disabled={!!missing[i.id]} aria-label={folder} data-tip={folder} onClick={() => actions.reveal(i.id)}>
                <Icon name="folder-open" size={15} />
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <p className="activity__empty">{t("Files you finish show up here.")}</p>
      )}
    </aside>
  );
}

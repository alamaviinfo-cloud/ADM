import { useState } from "react";
import { Checkbox, TextField } from "../components/Controls";
import { RecentDirs } from "../components/RecentDirs";
import { SecondaryDownloadButton } from "../components/SecondaryDownloadButton";
import { WindowFrame } from "../components/WindowFrame";
import { Icon } from "../design/icons";
import { api, type GalleryInfo } from "../lib/api";
import { hostOf } from "../lib/format";
import { t } from "../lib/i18n";
import type { StartMode, VideoCapture } from "../lib/types";
import { attempt } from "../lib/ui";
import { pickFolder, win } from "../lib/win";

/** The video window for a post, album or profile of pictures: pick them, then download. */
export function Pictures({ cap, info, onCancel }: { cap: VideoCapture; info: GalleryInfo; onCancel: () => void }) {
  const [picked, setPicked] = useState(() => new Set(info.entries.map((_, i) => i)));
  const [dir, setDir] = useState("");
  // Many pictures would bury everything else in the folder.
  const [ownFolder, setOwnFolder] = useState(info.entries.length > 3);
  const [busy, setBusy] = useState(false);
  const count = info.entries.length;
  const all = picked.size === count;
  const title = info.title || info.uploader || cap.title || hostOf(cap.pageUrl);

  const toggle = (i: number) => {
    const next = new Set(picked);
    if (!next.delete(i)) next.add(i);
    setPicked(next);
  };
  const confirm = async (mode: StartMode) => {
    setBusy(true);
    const n = await attempt(
      api.confirmPictures({
        captureId: cap.id,
        pageUrl: info.webpageUrl || cap.pageUrl,
        title,
        entries: info.entries.filter((_, i) => picked.has(i)).map(({ url, fileName, video }) => ({ url, fileName, video })),
        saveDir: dir.trim() || undefined,
        ownFolder,
        mode,
      }),
    );
    setBusy(false);
    if (n !== undefined) void win.close();
  };

  return (
    <WindowFrame kind="video" title={t("Download pictures")} icon={<Icon name="images" size={17} className="text-accent" />} onClose={onCancel} className="video pics">
      <div className="wbody">
        <div className="pics__head">
          <b className="ellipsis">{title}</b>
          <small className="text-tertiary">{[info.uploader !== title ? info.uploader : null, hostOf(cap.pageUrl)].filter(Boolean).join(" · ")}</small>
        </div>
        <div className="pics__bar">
          <Checkbox checked={all} indeterminate={!all && picked.size > 0} onChange={(v) => setPicked(new Set(v ? info.entries.map((_, i) => i) : []))}>
            {t("{count} of {total} selected", { count: picked.size, total: count })}
          </Checkbox>
        </div>
        <div className="pics__grid">
          {info.entries.map((e, i) => (
            <button key={`${i}-${e.url}`} type="button" role="checkbox" aria-checked={picked.has(i)} aria-label={e.fileName} title={e.fileName} className={`pic${picked.has(i) ? " on" : ""}`} onClick={() => toggle(i)}>
              {(e.thumbnail || !e.video) && <img src={e.thumbnail || e.url} alt="" loading="lazy" referrerPolicy="no-referrer" onError={(ev) => (ev.currentTarget.style.visibility = "hidden")} />}
              {e.video && (
                <span className="pic__clip">
                  <Icon name="video" size={13} />
                </span>
              )}
              <span className="pic__check">{picked.has(i) && <Icon name="check" size={12} />}</span>
            </button>
          ))}
        </div>
        {info.more && (
          <p className="t-small text-tertiary pics__more">
            <Icon name="info" size={14} /> {t("These are the first {number}: the page has more.", { number: count })}
          </p>
        )}
        <div className="vopts">
          <div className="vopt">
            <span>
              <Icon name="folder" size={15} /> {t("Save to")}
            </span>
            <div className="withbtn">
              <TextField value={dir} onChange={setDir} label={t("Save folder")} placeholder={t("Pictures folder (default)")} />
              <button type="button" className="btn" onClick={async () => setDir((await pickFolder(dir)) ?? dir)}>
                {t("Browse…")}
              </button>
              <RecentDirs current={dir} onPick={setDir} />
            </div>
          </div>
          <div className="vopt">
            <Checkbox checked={ownFolder} onChange={setOwnFolder}>
              {t("Put them in a folder of their own")}
            </Checkbox>
          </div>
        </div>
      </div>
      <footer className="dialog__footer">
        <button type="button" className="btn btn--ghost" onClick={onCancel}>
          {t("Cancel")}
        </button>
        <span className="spacer" />
        <SecondaryDownloadButton disabled={!picked.size || busy} onStart={confirm} shortLater />
        <button type="button" className="btn btn--primary" disabled={!picked.size || busy} onClick={() => confirm({ type: "now" })}>
          <Icon name="download" size={15} />
          {`${t("Download")} (${picked.size})`}
        </button>
      </footer>
    </WindowFrame>
  );
}

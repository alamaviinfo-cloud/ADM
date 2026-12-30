import { useEffect, useRef, useState } from "react";
import { CAN_DRAG_EXTENSION, ExtensionCard } from "../components/ExtensionCard";
import { WindowFrame } from "../components/WindowFrame";
import { Icon } from "../design/icons";
import { api } from "../lib/api";
import { browserLabels } from "../lib/browserLabels";
import { getLanguage, t } from "../lib/i18n";
import { attempt, toast } from "../lib/ui";
import { copyText, win } from "../lib/win";
import { BROWSER_NAMES, useExtensionStatus } from "../views/BrowserConnect";

/** How long "Connected!" stays before the window closes by itself. */
const DONE_MS = 5000;

/**
 * The small window that stays over the browser's extensions page while the extension is being
 * added: turn on developer mode, drag the card over. It turns green once the extension reports.
 */
export default function ConnectWindow({ browser }: { browser: string }) {
  const name = BROWSER_NAMES[browser] ?? browser;
  const labels = browserLabels(getLanguage());
  const { status } = useExtensionStatus(1000);
  // Only a greeting from after this window opened counts: an earlier copy may still be "seen".
  const openedAt = useRef(Date.now());
  const [folder, setFolder] = useState<string | null>(null);
  const done = !!status?.lastSeen && status.lastSeen > openedAt.current;

  useEffect(() => {
    void api.extensionFolder(false).then(setFolder, () => setFolder(null));
  }, []);
  useEffect(() => {
    if (!done) return;
    const timer = window.setTimeout(() => void win.close(), DONE_MS);
    return () => window.clearTimeout(timer);
  }, [done]);

  const copyFolder = async () => {
    if (folder && (await copyText(folder))) toast(t("Folder path copied"), { kind: "success", ms: 1800 });
  };

  return (
    <WindowFrame kind="connect" title={t("Add the extension")} className="connectw">
      {done ? (
        <div className="connectw__done" role="status">
          <span className="bstatus__icon connectw__ok">
            <Icon name="check" size={26} strokeWidth={2.4} />
          </span>
          <b>{t("Connected!")}</b>
          <span>{t("Downloads and videos from your browser now open in Prism.")}</span>
        </div>
      ) : (
        <div className="connectw__body">
          <div className="connectw__step">
            <span className="bstep__n">1</span>
            <div className="bstep__txt">
              <div className="bstep__t">{t("Turn on {toggle}", { toggle: labels.developerMode })}</div>
              <div className="bstep__d">{browser === "edge" ? t("The switch is in the left sidebar of the page.") : t("The switch is in the top-right corner of the page.")} {t("Leave it on afterwards, or {browser} turns the extension off.", { browser: name })}</div>
            </div>
          </div>
          <div className="connectw__step">
            <span className="bstep__n">2</span>
            {CAN_DRAG_EXTENSION && <ExtensionCard browser={name} />}
          </div>
          <div className="connectw__other">
            {t("Dragging doesn't work? Click “{button}” and pick the folder.", { button: labels.loadUnpacked })}{" "}
            <button type="button" className="linkbtn" disabled={!folder} onClick={() => void attempt(copyFolder())}>
              {t("Copy path")}
            </button>
          </div>
        </div>
      )}
    </WindowFrame>
  );
}

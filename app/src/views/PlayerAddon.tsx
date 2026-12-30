import { useEffect } from "react";
import { Modal } from "../components/Modal";
import { openMenuAt } from "../components/MenuHost";
import { Icon } from "../design/icons";
import { formatBytes } from "../lib/format";
import { t } from "../lib/i18n";
import { openUrl } from "../lib/links";
import { type InstallStep, install, loadPlayer, offerPlayer, removePlayer, usePlayer } from "../lib/player";
import { toast } from "../lib/ui";

const VIDEOLAN = "https://www.videolan.org/vlc/";
/** VLC's licence, with the way to its source code. */
const LICENSE = "https://www.videolan.org/legal.html";
/** VLC's engine for one processor, until VideoLAN has said it exactly. */
const ABOUT_SIZE = 60_000_000;

function stepText(s: InstallStep): string {
  if (s.step === "copying") return t("Trying it out… This takes about a minute.");
  if (s.step === "checking") return t("Checking…");
  return s.total ? t("{done} of {total}", { done: formatBytes(s.done), total: formatBytes(s.total) }) : t("Looking…");
}

/** How far the installation is. */
function Going({ step }: { step: InstallStep }) {
  const known = step.step === "downloading" && step.total > 0;
  return (
    <span className="player__going" role="status">
      <span className="player__line" data-open={!known || undefined}>
        <i style={known ? { width: `${(step.done / step.total) * 100}%` } : undefined} />
      </span>
      <small>{stepText(step)}</small>
    </span>
  );
}

const put = (update: boolean) => void install().then((ok) => ok && toast(update ? t("{name} is updated", { name: t("Film player") }) : t("{name} is installed", { name: t("Film player") }), { kind: "success" }));

/** ADM's own add-ons, above everybody else's. */
export function PlayerAddon() {
  const { info, step, wrong, film } = usePlayer();
  useEffect(() => void loadPlayer(true).catch(() => {}), []);
  if (!info?.supported) return null;
  const newer = info.installed && info.newest && info.newest !== info.installed;
  const more = (e: React.MouseEvent<HTMLElement>) =>
    openMenuAt(e.currentTarget, [
      { label: t("VideoLAN’s page"), icon: "external", onSelect: () => void openUrl(VIDEOLAN) },
      { label: t("License"), icon: "file", onSelect: () => void openUrl(LICENSE) },
      { separator: true },
      {
        label: t("Remove"),
        icon: "delete",
        danger: true,
        onSelect: () =>
          void removePlayer().then(
            () => toast(t("{name} is removed", { name: t("Film player") }), { body: t("Your films stay.") }),
            (e) => toast(String(e), { kind: "error" }),
          ),
      },
    ]);
  return (
    <section className="ownaddons">
      <h2>{t("ADM’s own")}</h2>
      <div className="addon">
        <span className="addon__icon" style={{ width: 40, height: 40 }}>
          <Icon name="play" size={20} />
        </span>
        <span className="addon__txt">
          <span className="addon__name">
            <span className="ellipsis">{t("Film player")}</span> {info.installed && <small>VLC {info.installed}</small>}
          </span>
          <span className="addon__about">{t("Watch a film while it is still downloading.")}</span>
          {step ? (
            <Going step={step} />
          ) : (
            <small>
              {info.installed ? t("VLC’s engine, {size} on the disk", { size: formatBytes(info.onDisk) }) : t("VLC’s engine comes from VideoLAN, {size}", { size: formatBytes(info.bytes || ABOUT_SIZE) })} · LGPL
            </small>
          )}
          {wrong && !film && (
            <span className="hub__wrong" role="alert">
              {wrong}
            </span>
          )}
        </span>
        {(!info.installed || newer) && (
          <button type="button" className="btn btn--sm" disabled={!!step} data-tip={newer ? t("Version {version}", { version: info.newest! }) : undefined} onClick={() => put(!!newer)}>
            {newer ? t("Update") : t("Install")}
          </button>
        )}
        {info.installed && !step && (
          <button type="button" className="tb-btn" aria-label={t("More actions")} data-tip={t("More actions")} onClick={more}>
            <Icon name="more" size={16} />
          </button>
        )}
      </div>
    </section>
  );
}

/** Somebody wants to watch a film and there is no player yet. */
export function PlayerOffer() {
  const { film, info, step, wrong } = usePlayer();
  return (
    <Modal
      open={film !== null}
      onClose={() => offerPlayer(null)}
      width={420}
      title={t("Film player")}
      footer={
        <>
          <span className="spacer" />
          <button type="button" className="btn" onClick={() => offerPlayer(null)}>
            {step ? t("Hide") : t("Cancel")}
          </button>
          <button type="button" className="btn btn--primary" data-autofocus disabled={!!step} onClick={() => put(false)}>
            {t("Install and watch")}
          </button>
        </>
      }
    >
      <p className="dialog-text">{t("To watch films in ADM, VLC’s engine is needed. It comes from VideoLAN, its makers: {size}.", { size: formatBytes(info?.bytes || ABOUT_SIZE) })}</p>
      {step && <Going step={step} />}
      {wrong && (
        <p className="hub__wrong" role="alert">
          {wrong}
        </p>
      )}
    </Modal>
  );
}

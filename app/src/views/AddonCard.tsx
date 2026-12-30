import { useState } from "react";
import { Modal } from "../components/Modal";
import { Icon } from "../design/icons";
import type { AddonInfo } from "../lib/api";
import { aboutOf, closeCard, iconOf, put, useAddons } from "../lib/addons";
import { t } from "../lib/i18n";
import { toast } from "../lib/ui";

/** `bare`: beside other icons, not on a ground of its own. */
export function AddonIcon({ addon, draft, size = 40, bare }: { addon: AddonInfo; draft?: string; size?: number; bare?: boolean }) {
  const [broken, setBroken] = useState(false);
  const src = iconOf(addon, draft);
  return (
    <span className="addon__icon" data-bare={bare || undefined} style={{ width: size, height: size }}>
      {src && !broken ? <img src={src} alt="" draggable={false} onError={() => setBroken(true)} /> : <Icon name="puzzle" size={bare ? size : size * 0.55} strokeWidth={bare ? undefined : 1.5} />}
    </span>
  );
}

/** What an add-on is and may do, before it is installed. */
export function AddonCard() {
  const { offer, busy, clicked, wrong } = useAddons();
  const a = offer?.addon;
  const old = offer?.replaces;
  const install = async () => {
    const name = a!.name;
    const newer = !!old?.samePlace;
    const found = a!.kinds.length > 0;
    if (await put()) toast(newer ? t("{name} is updated", { name }) : t("{name} is installed", { name }), { kind: "success", body: found && !newer ? t("Discover searches it too.") : undefined });
  };
  return (
    <Modal
      open={!!offer || (busy && clicked)}
      onClose={closeCard}
      width={440}
      title={t("Add-on")}
      className="addoncard"
      footer={
        <>
          <span className="spacer" />
          <button type="button" className="btn" data-autofocus onClick={closeCard}>
            {t("Cancel")}
          </button>
          <button type="button" className="btn btn--primary" disabled={busy || !offer} onClick={() => void install()}>
            {old?.samePlace ? t("Update") : t("Install")}
          </button>
        </>
      }
    >
      {!offer || !a ? (
        <p className="dialog-text">{t("Looking…")}</p>
      ) : (
        <>
          <div className="addoncard__top">
            <AddonIcon addon={a} draft={offer.draft} size={52} />
            <span>
              <b>
                <bdi>{a.name}</bdi>
              </b>
              <small>
                <bdi>{a.author}</bdi> · {t("Version {version}", { version: a.version })} · <bdi>{a.license}</bdi>
              </small>
            </span>
          </div>
          <p className="addoncard__about">
            <bdi>{aboutOf(a.about)}</bdi>
          </p>
          {old && (
            <p className="addoncard__line">
              <Icon name="retry" size={15} />
              <span>
                {t("This replaces {name} {version} by {author}.", { name: old.name, version: old.version, author: old.author })}{" "}
                {!old.samePlace && t("They may be from different people, so what the old one stored is deleted.")}
              </span>
            </p>
          )}
          <div className="addoncard__sites">
            <b>{t("Sites it connects to")}</b>
            <ul>
              {a.hosts.map((h) => (
                <li key={h}>
                  <bdi dir="ltr">{h}</bdi> {old?.newHosts.includes(h) && <small>{t("new")}</small>}
                </li>
              ))}
            </ul>
          </div>
          <p className="addoncard__line">
            <Icon name="search" size={15} />
            <span>{t("What you type goes to these sites.")}</span>
          </p>
          {a.screens.length > 0 && (
            <p className="addoncard__line">
              <Icon name="sidebar" size={15} />
              <span>
                {t("It adds to the left panel: {pages}", { pages: a.screens.map((s) => aboutOf(s.title)).join(", ") })}
              </span>
            </p>
          )}
          {a.coded && (
            <p className="addoncard__line">
              <Icon name="lock-closed" size={15} />
              <span>{t("It can’t reach your files, your browser or ADM’s list.")}</span>
            </p>
          )}
          <p className="addoncard__line" data-warn={!offer.lookedAt || undefined}>
            <Icon name="user" size={15} />
            <span>{offer.lookedAt ? t("Somebody from the ADM community has looked at this add-on.") : t("Nobody from the ADM community has looked at this add-on.")}</span>
          </p>
          {wrong && (
            <p className="hub__wrong" role="alert">
              {wrong.text}
              {wrong.body && <small>{wrong.body}</small>}
            </p>
          )}
        </>
      )}
    </Modal>
  );
}

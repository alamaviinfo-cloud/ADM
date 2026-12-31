import { type FormEvent, useEffect, useState } from "react";
import { Segmented, Switch, TextField } from "../components/Controls";
import { openMenuAt } from "../components/MenuHost";
import { Icon } from "../design/icons";
import { type AddonInfo, type AddonLogLine, api, type Community as CommunityList, type HubKind, type ListedAddon } from "../lib/api";
import { aboutOf, clock, loadAddons, loadCommunity, matching, offerFrom, removeAddon, switchAddon, tidyLog, useAddons, why } from "../lib/addons";
import { getLanguage, t } from "../lib/i18n";
import { openUrl, REPO_URL } from "../lib/links";
import { attempt, toast } from "../lib/ui";
import { copyText, pickFile, pickFolder, pickSavePath } from "../lib/win";
import { AddonIcon } from "./AddonCard";
import { AddonSettings } from "./AddonSettings";
import { PlayerAddon } from "./PlayerAddon";
import { kindName, KINDS } from "./HubSources";

export const PACKAGE = [{ name: "ADM", extensions: ["admaddon"] }];

/** Installed add-ons, installing one, and writing one. */
export function AddonsView() {
  const { list, busy, wrong, offer } = useAddons();
  const [link, setLink] = useState("");
  useEffect(() => {
    const look = () => void loadAddons();
    look();
    // Without the internet the installed ones are there all the same.
    void loadCommunity().catch(() => {});
    window.addEventListener("focus", look);
    return () => window.removeEventListener("focus", look);
  }, []);

  const fromLink = async (e: FormEvent) => {
    e.preventDefault();
    if (await offerFrom({ link: link.trim() })) setLink("");
  };
  const fromFile = async () => {
    const file = await pickFile(PACKAGE);
    if (file) await offerFrom({ file });
  };

  return (
    <>
      <div className="titlerow" data-tauri-drag-region="deep">
        <div className="titlerow__text">
          <h1>{t("Add-ons")}</h1>
          <div className="sub">{t("Small additions, written by anybody, that find more in Discover")}</div>
        </div>
      </div>
      <form className="filterrow addons__add" data-wrap data-tauri-drag-region="deep" onSubmit={(e) => void fromLink(e)}>
        <TextField value={link} onChange={setLink} label={t("Address of an add-on")} placeholder={t("Address of an add-on (.admaddon)")} icon="link" />
        <button type="submit" className="btn" disabled={busy || !link.trim()}>
          {busy ? t("Looking…") : t("Look at it")}
        </button>
        <button type="button" className="btn btn--ghost" disabled={busy} onClick={() => void fromFile()}>
          <Icon name="open-file" size={15} /> {t("From a file…")}
        </button>
      </form>
      <div className="banner-stack" />
      <section className="listpanel addons">
        <div className="addons__scroll">
          <PlayerAddon />
          {wrong && !offer && (
            <p className="hub__wrong" role="alert">
              {wrong.text}
              {wrong.body && <small>{wrong.body}</small>}
            </p>
          )}
          {list.length > 0 ? (
            <div className="addons__list">
              {list.map((a) => (
                <Row key={a.id} addon={a} />
              ))}
            </div>
          ) : (
            <div className="addons__none">
              <span className="empty__icon">
                <Icon name="puzzle" size={24} />
              </span>
              <b>{t("No add-ons yet")}</b>
              <p>{t("An add-on searches a site or somebody’s own archive, and what it finds shows up in Discover. Before it is installed you see which sites it connects to.")}</p>
            </div>
          )}
          <Community installed={list} />
          <Developer list={list.filter((a) => a.origin.from === "folder")} />
        </div>
      </section>
    </>
  );
}

function Row({ addon: a }: { addon: AddonInfo }) {
  const trouble = a.trouble && a.on ? why(a.trouble) : null;
  const [setting, setSetting] = useState(false);
  const more = (e: React.MouseEvent<HTMLElement>) =>
    openMenuAt(e.currentTarget, [
      ...(a.settings.length ? [{ label: t("Settings…"), icon: "settings" as const, onSelect: () => setSetting(true) }] : []),
      { label: t("Its page"), icon: "external", onSelect: () => void openUrl(a.home) },
      { separator: true },
      { label: t("Remove"), icon: "delete", danger: true, onSelect: () => void attempt(removeAddon(a.id).then(() => toast(t("{name} is removed", { name: a.name }), { body: t("What you downloaded with it stays.") }))) },
    ]);
  return (
    <div className="addon" data-off={(!a.on && !a.blocked) || undefined}>
      <AddonIcon addon={a} />
      <span className="addon__txt">
        <span className="addon__name">
          <bdi className="ellipsis">{a.name}</bdi> <small>{a.version}</small>
        </span>
        <span className="addon__about">
          <bdi>{aboutOf(a.about)}</bdi>
        </span>
        <small className="ellipsis" title={a.hosts.join(", ")}>
          {t("Connects to: {sites}", { sites: a.hosts.join(", ") })}
        </small>
        {trouble && (
          <span className="hub__wrong">
            {trouble.text}
            {trouble.body && <small>{trouble.body}</small>}
          </span>
        )}
        {a.blocked && (
          <span className="hub__wrong">
            {t("It was found to be harmful and is switched off.")}
            <small>
              <bdi>{aboutOf(a.blocked)}</bdi>
            </small>
          </span>
        )}
      </span>
      {a.update && (
        <button type="button" className="btn btn--sm" data-tip={t("Version {version}", { version: a.update })} onClick={() => void offerFrom({ update: a.id }, true)}>
          {t("Update")}
        </button>
      )}
      {!a.blocked && <Switch checked={a.on} label={a.name} onChange={(v) => void attempt(switchAddon(a.id, v))} />}
      <button type="button" className="tb-btn" aria-label={t("More actions")} data-tip={t("More actions")} onClick={more}>
        <Icon name="more" size={16} />
      </button>
      <AddonSettings addon={a} open={setting} onClose={() => setSetting(false)} />
    </div>
  );
}

/** How to write one, in the languages the guide has. */
const guide = () => `${REPO_URL}/blob/main/docs/guide/addons${getLanguage() === "tr" ? ".tr" : ""}.md`;
const KIND_CHOICES = ["all", ...KINDS.filter((k) => k !== "program")] as const;

/** What the community has looked at. Not there while there is no list. */
function Community({ installed }: { installed: AddonInfo[] }) {
  const { community, busy, asking } = useAddons();
  const [words, setWords] = useState("");
  const [kind, setKind] = useState<HubKind | "all">("all");
  if (!community?.there) return null;
  const shown = matching(community.addons, words, kind);
  return (
    <section className="community">
      <div className="community__head">
        <h2>{t("Community")}</h2>
        <button type="button" className="tb-btn" disabled={asking} aria-label={t("Refresh")} data-tip={t("Refresh")} onClick={() => void attempt(loadCommunity(true))}>
          <Icon name="retry" size={15} />
        </button>
      </div>
      {community.wrong && <p className="hub__wrong">{community.addons.length && !community.wrong.includes("addon-newer") ? t("The newest list can’t be had. This is the last one.") : why(community.wrong).text}</p>}
      {community.addons.length > 0 && (
        <div className="community__find">
          <TextField value={words} onChange={setWords} label={t("Search the community’s add-ons")} placeholder={t("Search the community’s add-ons")} icon="search" />
          <Segmented<HubKind | "all"> size="sm" label={t("Community")} value={kind} onChange={setKind} options={KIND_CHOICES.map((k) => ({ value: k, label: k === "all" ? t("All") : kindName(k) }))} />
        </div>
      )}
      {shown.length ? (
        <div className="addons__list">
          {shown.map((a) => (
            <Offered key={a.id} addon={a} have={installed.find((i) => i.id === a.id)} busy={busy} />
          ))}
        </div>
      ) : (
        <p className="community__none">{without(community, asking)}</p>
      )}
      <button type="button" className="btn btn--sm community__guide" onClick={() => void openUrl(guide())}>
        <Icon name="external" size={14} /> {t("How to write an add-on")}
      </button>
    </section>
  );
}

/** What stands where the add-ons would be. An error has been told above. */
function without({ addons, wrong }: CommunityList, asking: boolean): string {
  if (addons.length) return t("Nothing found");
  if (asking) return t("Looking…");
  return wrong ? "" : t("Nothing is on the list yet. The first add-on could be yours: a little JavaScript for a site, or no code at all for an archive of your own.");
}

function Offered({ addon: a, have, busy }: { addon: ListedAddon; have?: AddonInfo; busy: boolean }) {
  return (
    <div className="addon">
      <span className="addon__icon" style={{ width: 40, height: 40 }}>
        <Icon name="puzzle" size={22} strokeWidth={1.5} />
      </span>
      <span className="addon__txt">
        <span className="addon__name">
          <bdi className="ellipsis">{a.name}</bdi> <small>{a.version}</small>
        </span>
        <span className="addon__about">
          <bdi>{aboutOf(a.about)}</bdi>
        </span>
        <small className="ellipsis" title={a.hosts.join(", ")}>
          <bdi>{a.author}</bdi> · {a.kinds.length > 0 && `${a.kinds.map(kindName).join(", ")} · `}
          <bdi dir="ltr">{a.hosts.join(", ")}</bdi>
        </small>
      </span>
      {have?.origin.from === "list" ? (
        <small className="community__have">{t("Installed")}</small>
      ) : (
        <button type="button" className="btn btn--sm" disabled={busy} aria-label={`${t("Install")}: ${a.name}`} onClick={() => void offerFrom({ listed: a.id }, true)}>
          {t("Install")}
        </button>
      )}
      <button type="button" className="tb-btn" aria-label={t("Its page")} data-tip={t("Its page")} onClick={() => void openUrl(a.home)}>
        <Icon name="external" size={15} />
      </button>
    </div>
  );
}

/** For those who write one: it runs out of its folder, and says what it does. */
function Developer({ list }: { list: AddonInfo[] }) {
  const load = async () => {
    const folder = await pickFolder();
    if (folder) await offerFrom({ folder });
  };
  return (
    <details className="addons__dev">
      <summary>{t("Developer")}</summary>
      <p>{t("Load the folder you write your add-on in. ADM reads it again whenever you change it.")}</p>
      <button type="button" className="btn btn--sm" onClick={() => void load()}>
        <Icon name="folder-open" size={14} /> {t("Load a folder…")}
      </button>
      {list.map((a) => (
        <Written key={a.id} addon={a} />
      ))}
    </details>
  );
}

function Written({ addon: a }: { addon: AddonInfo }) {
  const folder = a.origin.from === "folder" ? a.origin.path : "";
  const [lines, setLines] = useState<AddonLogLine[]>([]);
  useEffect(() => {
    let live = true;
    const look = () => void api.addonLog(a.id).then((l) => live && setLines(l), () => {});
    look();
    const timer = window.setInterval(look, 1500);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [a.id]);
  const pack = async () => {
    const to = await pickSavePath(`${a.id}-${a.version}.admaddon`, PACKAGE);
    if (!to) return;
    try {
      await api.addonPackFolder(folder, to);
      toast(t("Saved"), { kind: "success", body: to });
    } catch (e) {
      const { text, body } = why(e);
      toast(text, { kind: "error", body });
    }
  };
  return (
    <div className="addonlog">
      <div className="addonlog__head">
        <span>
          <b>
            <bdi>{a.name}</bdi>
          </b>
          <small className="ellipsis" title={folder}>
            <bdi dir="ltr">{folder}</bdi>
          </small>
        </span>
        <button type="button" className="btn btn--ghost btn--sm" disabled={!lines.length} onClick={() => void copyText(tidyLog(lines)).then((ok) => ok && toast(t("Copied"), { kind: "success" }))}>
          <Icon name="copy" size={13} /> {t("Copy")}
        </button>
        <button type="button" className="btn btn--sm" onClick={() => void pack()}>
          <Icon name="export" size={13} /> {t("Pack…")}
        </button>
      </div>
      <div className="addonlog__lines" dir="ltr" role="log" aria-label={a.name}>
        {lines.length ? (
          lines.map((l, i) => (
            <div key={i} data-kind={l.kind}>
              <span className="tnum">{clock(l.at)}</span> {l.text}
            </div>
          ))
        ) : (
          <span className="text-tertiary">{t("What it asks for and says shows up here. Look for something in Discover.")}</span>
        )}
      </div>
    </div>
  );
}

import { useEffect, useState } from "react";
import { Switch, TextField } from "../components/Controls";
import { WindowFrame } from "../components/WindowFrame";
import { Icon } from "../design/icons";
import { api, onCoreEvent, type PhoneLink, type PhoneSetup, type PhoneState } from "../lib/api";
import { formatAgo } from "../lib/format";
import { t } from "../lib/i18n";
import { attempt, toast } from "../lib/ui";
import { copyText } from "../lib/win";

const host = (url: string) => {
  try {
    return new URL(url).host.replace(/^www\./, "");
  } catch {
    return url;
  }
};

/** Links sent from a phone, wherever it is: the code to scan, and what came. */
export default function PhoneWindow() {
  const [phone, setPhone] = useState<PhoneState | null>(null);
  const [more, setMore] = useState(false);
  const [relay, setRelay] = useState("");
  const [page, setPage] = useState("");

  useEffect(() => {
    void attempt(api.phone()).then((p) => {
      if (!p) return;
      setPhone(p);
      setRelay(p.relay);
      setPage(p.page);
    });
    let off: (() => void) | undefined;
    let gone = false;
    void onCoreEvent((e) => e.type === "phoneChanged" && setPhone(e.payload)).then((u) => (gone ? u() : (off = u)));
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  const set = async (setup: PhoneSetup) => {
    const p = await attempt(api.setPhone(setup));
    if (p) setPhone(p);
    return !!p;
  };
  const copy = async () => {
    if (phone?.link && (await copyText(phone.link))) toast(t("Copied"), { ms: 1500 });
  };
  const changed = phone && (relay.trim() !== phone.relay || page.trim() !== phone.page);

  return (
    <WindowFrame kind="phone" title={t("From your phone")} icon={<Icon name="phone" size={17} className="text-accent" />} className="phonewin" minimizable>
      <div className="wbody">
        {phone && !phone.enabled && (
          <div className="find__blank">
            <span className="empty__icon">
              <Icon name="phone" size={24} />
            </span>
            <b>{t("Send links from your phone, wherever you are")}</b>
            <p>{t("Scan a code once. After that, what you send from the phone downloads on this computer. If it is off, a link waits up to 12 hours.")}</p>
            {!phone.ready && (
              <div className="phone__first">
                <TextField value={page} onChange={setPage} label={t("Address of the phone’s page")} placeholder="https://phone.example.com/" />
                <small>{t("The page runs on a small server of your own (phone/relay.mjs). Enter its address.")}</small>
              </div>
            )}
            <button type="button" className="btn btn--primary" disabled={!phone.ready && !page.trim()} onClick={() => void set(phone.ready ? { enabled: true } : { enabled: true, page: page.trim() })}>
              {t("Turn on")}
            </button>
          </div>
        )}
        {phone?.enabled && (
          <>
            <div className="phone__code">
              {phone.qr && (
                <svg className="phone__qr" viewBox={`-3 -3 ${phone.qr.size + 6} ${phone.qr.size + 6}`} role="img" aria-label={t("Scan this with your phone’s camera")} shapeRendering="crispEdges">
                  <path d={phone.qr.path} />
                </svg>
              )}
              <div className="phone__txt">
                <b>{t("Scan this with your phone’s camera")}</b>
                <p>{t("The page that opens sends links here. iPhone and Android both work; nothing to install.")}</p>
                <span className={`phone__line${phone.online ? " is-on" : ""}`}>{phone.online ? t("Waiting for links") : t("Connecting…")}</span>
                <div className="phone__btns">
                  <button type="button" className="btn btn--sm" onClick={() => void copy()}>
                    <Icon name="copy" size={14} /> {t("Copy link")}
                  </button>
                  <button type="button" className="btn btn--sm" data-tip={t("Phones with the old code can’t send any more")} onClick={() => void set({ newCode: true })}>
                    <Icon name="key" size={14} /> {t("New code")}
                  </button>
                </div>
                <small>{t("Whoever has this code can send links here. The links travel sealed: the server in between can’t read them.")}</small>
              </div>
            </div>

            <div className="phone__links">
              {phone.links.length ? (
                phone.links.map((l) => <LinkRow key={l.id} link={l} />)
              ) : (
                <p className="phone__none">{t("What you send from the phone shows up here.")}</p>
              )}
            </div>

            {more && (
              <form
                className="phone__more"
                onSubmit={(e) => {
                  e.preventDefault();
                  void set({ relay: relay.trim(), page: page.trim() });
                }}
              >
                <TextField value={relay} onChange={setRelay} label={t("Own relay server (ntfy)")} placeholder="https://ntfy.example.com" />
                <TextField value={page} onChange={setPage} label={t("Own page address")} placeholder={t("Address of the phone’s page")} />
                <button type="submit" className="btn" disabled={!changed}>
                  {t("Save")}
                </button>
              </form>
            )}
            <div className="phone__foot">
              <Switch checked onChange={() => void set({ enabled: false })} label={t("From your phone")} />
              <span className="spacer" />
              {phone.links.some((l) => l.state !== "received") && (
                <button type="button" className="btn btn--ghost btn--sm" onClick={() => void attempt(api.clearPhoneLinks())}>
                  {t("Clear the list")}
                </button>
              )}
              <button type="button" className="btn btn--ghost btn--sm" aria-expanded={more} onClick={() => setMore(!more)}>
                {t("Advanced")}
              </button>
            </div>
          </>
        )}
      </div>
    </WindowFrame>
  );
}

function LinkRow({ link }: { link: PhoneLink }) {
  const icon = link.state === "done" ? "check" : link.state === "failed" ? "warning" : "download";
  const text = link.state === "done" ? t("Downloaded") : link.state === "failed" ? t("Failed") : t("Downloading");
  return (
    <div className={`plink is-${link.state}`}>
      <Icon name={icon} size={16} />
      <div>
        <b className="ellipsis" title={link.url}>
          {link.title || link.url}
        </b>
        <small className="ellipsis" title={link.error ?? undefined}>
          {[text, link.error || host(link.url), formatAgo(link.at)].join(" · ")}
        </small>
      </div>
    </div>
  );
}

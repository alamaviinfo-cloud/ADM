import { useEffect, useState } from "react";
import { Select, Switch, TextField } from "../components/Controls";
import { Modal } from "../components/Modal";
import { aboutOf, configure, why } from "../lib/addons";
import type { AddonInfo, AddonSetting } from "../lib/api";
import { t } from "../lib/i18n";
import { toast } from "../lib/ui";

type Values = Record<string, string | boolean>;

/** What the user can choose for an add-on, as its card names it. */
export function AddonSettings({ addon: a, open, onClose }: { addon: AddonInfo; open: boolean; onClose: () => void }) {
  // Only what was touched: a secret that is there isn't shown here, and an emptied field keeps it.
  const [changed, setChanged] = useState<Values>({});
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (open) setChanged({});
  }, [open]);
  const change = (id: string, v: string | boolean | undefined) =>
    setChanged(({ [id]: _, ...others }) => (v === undefined ? others : { ...others, [id]: v }));
  const save = async () => {
    setBusy(true);
    try {
      await configure(a.id, changed);
      onClose();
    } catch (e) {
      // The name on the card is for the code.
      const said = a.settings.reduce((m, s) => (m.endsWith(`addon-value: ${s.id}`) ? `addon-value: ${aboutOf(s.label)}` : m), String(e));
      const { text, body } = why(said);
      toast(text, { kind: "error", body });
    }
    setBusy(false);
  };
  return (
    <Modal
      open={open}
      onClose={onClose}
      width={440}
      title={a.name}
      className="addonset"
      footer={
        <>
          <span className="spacer" />
          <button type="button" className="btn" onClick={onClose}>
            {t("Cancel")}
          </button>
          <button type="button" className="btn btn--primary" disabled={busy || !Object.keys(changed).length} onClick={() => void save()}>
            {t("Save")}
          </button>
        </>
      }
    >
      {a.settings.map((s) => (
        <Field key={s.id} setting={s} value={changed[s.id]} onChange={(v) => change(s.id, v)} />
      ))}
    </Modal>
  );
}

function Field({ setting: s, value, onChange }: { setting: AddonSetting; value?: string | boolean; onChange: (v: string | boolean | undefined) => void }) {
  const label = aboutOf(s.label);
  const now = value ?? s.value;
  if (s.type === "switch")
    return (
      <div className="addonset__row">
        <bdi>{label}</bdi>
        <Switch checked={now === true} label={label} onChange={onChange} />
      </div>
    );
  if (s.type === "choice")
    return (
      <div className="addonset__row">
        <bdi>{label}</bdi>
        <Select value={String(now)} label={label} options={(s.options ?? []).map((o) => ({ value: o, label: o }))} onChange={onChange} />
      </div>
    );
  const secret = s.type === "secret";
  const kept = secret && s.value === true && value === undefined;
  return (
    <div className="addonset__field">
      <bdi>{label}</bdi>
      <TextField type={secret ? "password" : "text"} label={label} value={secret ? String(value ?? "") : String(now)} placeholder={kept ? "••••••••" : undefined} onChange={(v) => onChange(secret && !v ? undefined : v)} />
      {secret && (
        <small>
          {t("It is kept on this computer without encryption.")}{" "}
          {kept && (
            <button type="button" className="link-btn" onClick={() => onChange("")}>
              {t("Clear")}
            </button>
          )}
        </small>
      )}
    </div>
  );
}

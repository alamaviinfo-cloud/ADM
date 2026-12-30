import { type FormEvent, useState } from "react";
import { Checkbox, Field, Select, Switch, TextArea, TextField } from "../components/Controls";
import { Icon } from "../design/icons";
import { useApp } from "../lib/store";
import { api, type HubChoice, type HubFound, type HubKind, type HubLearned, type HubListed, type HubOffered, type HubSource, type HubTried } from "../lib/api";
import { why as packWhy } from "../lib/addons";
import { useHub, loadSources, switchSource, SYSTEMS } from "../lib/hub";
import { canMap, type Choices, choicesOf, draftOf, exampleOf, guess, isBrowserOnly, isWhole, kindsAreFree, kindsOf, type Recipe, ROLES, type Role, withChoices, withKinds } from "../lib/hubDraft";
import { t } from "../lib/i18n";
import { openUrl } from "../lib/links";
import { attempt, toast } from "../lib/ui";
import { pickFile, pickSavePath } from "../lib/win";
import { PACKAGE } from "./AddonsView";

export const KINDS: HubKind[] = ["video", "picture", "audio", "document", "program"];
export const kindName = (k: HubKind) => ({ video: t("Video"), picture: t("Images"), audio: t("Audio"), document: t("Documents"), program: t("Programs") })[k];

const roleName = (r: Role) => ({ title: t("Title"), file: t("File"), by: t("Author"), year: t("Year"), thumb: t("Picture"), page: t("Its page"), license: t("License") })[r];

/** What went wrong with a source, in plain words; the core's own detail when it has one. */
function why(e: unknown): { text: string; body?: string } {
  const s = String(e);
  if (s.includes("source-taken")) return { text: t("This source is already there.") };
  if (s.includes("source-closed")) return { text: t("This site lets no programs in, or wants a login. Discover doesn’t go around that.") };
  if (s.includes("source-missing")) return { text: t("There is nothing at this address.") };
  if (s.includes("source-home")) return { text: t("Only sites on the open internet can be sources, not this computer or the home network.") };
  if (s.includes("source-nofiles")) return { text: t("The first results have no file to download.") };
  if (s.includes("source-page")) return { text: t("This page has nothing a program can read: no catalog, no feed, no search.") };
  if (s.includes("source-word")) return { text: t("The word you looked for can’t be told in this address. Write {query} in its place.") };
  if (s.includes("source-busy")) return { text: t("Busy") };
  if (s.includes("not-a-source")) return { text: t("This isn’t a source."), body: s.split("not-a-source: ")[1] };
  return { text: t("No answer") };
}

type Draft = { recipe: Recipe; isNew: boolean; lists: HubListed[] };
type Step = { is: "list" } | { is: "choose"; choices: HubChoice[] } | { is: "lists"; offers: HubLearned[] } | { is: "import"; offers: HubOffered[] } | { is: "pack"; source: HubSource } | ({ is: "edit" } & Draft);

const learned = (o: HubLearned): Step => ({ is: "edit", recipe: JSON.parse(o.recipe) as Recipe, isNew: !o.again, lists: [] });

/** Which archives are asked, and adding and changing one's own. */
export function Sources() {
  const [step, setStep] = useState<Step>({ is: "list" });
  const back = () => setStep({ is: "list" });
  return (
    <>
      <div className="hub__head">
        {step.is === "list" ? (
          <h2>{t("Sources")}</h2>
        ) : (
          <button type="button" className="btn btn--ghost btn--sm" onClick={back}>
            <Icon name="chevron-left" size={14} /> {t("Back")}
          </button>
        )}
        <button type="button" className="tb-btn" aria-label={t("Close")} onClick={() => useHub.setState({ panel: null })}>
          <Icon name="close" size={14} />
        </button>
      </div>
      {step.is === "edit" ? <Editor key={step.recipe.id} {...step} onDone={back} /> : step.is === "import" ? <Import offers={step.offers} onDone={back} /> : step.is === "pack" ? <Pack source={step.source} onDone={back} /> : step.is === "lists" ? <Lists offers={step.offers} onPick={(o) => setStep(learned(o))} /> : <List step={step} setStep={setStep} />}
    </>
  );
}

function List({ step, setStep }: { step: Step; setStep: (s: Step) => void }) {
  const sources = useHub((s) => s.sources);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [wrong, setWrong] = useState<ReturnType<typeof why> | null>(null);

  const check = async (input: string) => {
    setBusy(true);
    setWrong(null);
    try {
      const c = await api.hubCheckSource(input);
      if (c.step === "choose") setStep({ is: "choose", choices: c.choices });
      // A site that is searched in the browser has no list to choose.
      else if (c.step === "lists") setStep(c.offers.some((o) => o.examples.length) ? { is: "lists", offers: c.offers } : learned(c.offers[0]!));
      else if (c.step === "map") setStep({ is: "edit", recipe: draftOf(c, c.lists[0]!), isNew: true, lists: c.lists });
      else setStep({ is: "edit", recipe: JSON.parse(c.recipe) as Recipe, isNew: c.step === "ready", lists: [] });
    } catch (e) {
      setWrong(why(e));
    }
    setBusy(false);
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void check(text);
  };
  const edit = (id: string) => attempt(api.hubRecipe(id).then((r) => setStep({ is: "edit", recipe: JSON.parse(r) as Recipe, isNew: false, lists: [] })));
  const save = async () => {
    const path = await pickSavePath("adm-sources.json", [{ name: "JSON", extensions: ["json"] }]);
    if (!path) return;
    const ok = await attempt(api.hubExportSources(path).then(() => true));
    if (ok) toast(t("Saved"), { kind: "success", body: t("If an address holds a key of yours, the file holds it too.") });
  };
  const open = async () => {
    const path = await pickFile([{ name: "JSON", extensions: ["json"] }]);
    if (!path) return;
    try {
      setStep({ is: "import", offers: await api.hubReadSources(path) });
    } catch (e) {
      setWrong(why(e));
    }
  };

  return (
    <div className="hub__body">
      {step.is === "choose" ? (
        <>
          <p className="hubwork__by">{t("Several were found. Choose one.")}</p>
          <div className="hub__choices">
            {step.choices.map((c) => (
              <button key={c.url} type="button" className="hubchoice" disabled={busy} onClick={() => void check(c.url)}>
                <b className="ellipsis">{c.name || (c.url.includes("{query}") ? t("The site’s own search") : c.url)}</b>
                <small className="ellipsis">{c.url}</small>
              </button>
            ))}
          </div>
          {wrong && <Wrong {...wrong} />}
        </>
      ) : (
        <>
          <form className="hub__add" onSubmit={submit}>
            <TextArea value={text} onChange={setText} label={t("Add a source")} placeholder={t("Address of a site, a catalog or a podcast")} rows={2} />
            {wrong && <Wrong {...wrong} />}
            <button type="submit" className="btn btn--sm" disabled={busy || !text.trim()}>
              <Icon name="plus" size={14} /> {busy ? t("Looking…") : t("Add a source")}
            </button>
            <small>{t("A site’s own search is looked for; OPDS, RSS, Atom and JSON are read too. Quicker still: the browser extension adds the site you are on.")}</small>
          </form>
          <p className="hubwork__by">{t("A source that is off never sees what you type.")}</p>
          <div className="hub__sources">
            {sources.map((s) => (
              <div key={s.id} className="hubsource">
                <span className="hubsource__txt">
                  <button type="button" className="link-btn" title={s.home} onClick={() => void openUrl(s.home)}>
                    {s.name}
                  </button>
                  <small className="ellipsis">{[...s.kinds.map(kindName), ...(s.systems.length === 1 ? [SYSTEMS[s.systems[0]!]] : [])].join(" · ")}</small>
                  {s.changed && <Changed source={s} />}
                </span>
                {s.addon && (
                  <button type="button" className="tb-btn" aria-label={t("Add-ons")} data-tip={t("Add-ons")} onClick={() => useApp.getState().setView({ kind: "addons" })}>
                    <Icon name="puzzle" size={14} />
                  </button>
                )}
                {s.added && (
                  <>
                    {!s.browser && !s.kinds.includes("program") && (
                      <button type="button" className="tb-btn" aria-label={t("Pack as an add-on")} data-tip={t("Pack as an add-on")} onClick={() => setStep({ is: "pack", source: s })}>
                        <Icon name="export" size={14} />
                      </button>
                    )}
                    <button type="button" className="tb-btn" aria-label={t("Edit…")} data-tip={t("Edit…")} onClick={() => void edit(s.id)}>
                      <Icon name="rename" size={14} />
                    </button>
                    <button type="button" className="tb-btn" aria-label={t("Remove")} data-tip={t("Remove")} onClick={() => void attempt(switchSource(s.id, false).then(() => api.hubRemoveSource(s.id)).then(loadSources))}>
                      <Icon name="delete" size={14} />
                    </button>
                  </>
                )}
                <Switch checked={s.on} label={s.name} onChange={(v) => void attempt(switchSource(s.id, v))} />
              </div>
            ))}
          </div>
          <div className="inline">
            <button type="button" className="btn btn--ghost btn--sm" onClick={() => void open()}>
              <Icon name="import" size={14} /> {t("Import…")}
            </button>
            {sources.some((s) => s.added) && (
              <button type="button" className="btn btn--ghost btn--sm" onClick={() => void save()}>
                <Icon name="export" size={14} /> {t("Export…")}
              </button>
            )}
          </div>
        </>
      )}
    </div>
  );
}

/** Several searches found nothing, and neither did the word that once did. */
function Changed({ source }: { source: HubSource }) {
  const teach = async () => {
    await attempt(openUrl(source.home));
    toast(t("Open the extension on the site and press “Teach again”."));
  };
  return (
    <span className="hubsource__changed">
      {t("This site may have changed")}{" "}
      <button type="button" className="link-btn" onClick={() => void teach()}>
        {t("Teach again")}
      </button>
    </span>
  );
}

/** Lists found on a site's pages, by what is in them. */
function Lists({ offers, onPick }: { offers: HubLearned[]; onPick: (o: HubLearned) => void }) {
  return (
    <div className="hub__body">
      <p className="hubwork__by">{t("Click the list that shows what you would look for there.")}</p>
      <div className="hub__choices">
        {offers.map((o) => (
          <button key={o.recipe} type="button" className="hubchoice" onClick={() => onPick(o)}>
            {o.examples.map((x, i) => (
              <b key={i} className="ellipsis" dir="auto">
                {x}
              </b>
            ))}
            <small>{goesTo(JSON.parse(o.recipe) as Recipe)}</small>
          </button>
        ))}
      </div>
    </div>
  );
}

function Wrong({ text, body }: { text: string; body?: string }) {
  return (
    <p className="hub__wrong" role="alert">
      {text}
      {body && <small>{body}</small>}
    </p>
  );
}

/** Where the words will go; those for a source that can't be searched stay here. */
const goesTo = (r: Recipe) => {
  const sites = r.hosts.join(", ");
  if (isBrowserOnly(r)) return t("This site is searched in your browser. What you type goes to {sites} only when you click it.", { sites });
  return r.search.every((s) => s.local) ? t("What you type stays on this computer. The list comes from: {sites}", { sites }) : t("What you type in Discover will also go to: {sites}", { sites });
};

/** The sources of a file, with the sites they ask, before any is added. */
function Import({ offers, onDone }: { offers: HubOffered[]; onDone: () => void }) {
  const add = async () => {
    const ok = await attempt(
      (async () => {
        for (const o of offers) await api.hubAddSource(o.recipe);
        return true;
      })(),
    );
    await loadSources();
    if (ok) onDone();
  };
  return (
    <>
      <div className="hub__body">
        {offers.map((o) => (
          <div key={o.source.id} className="hubchoice">
            <b className="ellipsis">{o.source.name}</b>
            <small>{goesTo(JSON.parse(o.recipe) as Recipe)}</small>
          </div>
        ))}
      </div>
      <div className="hub__foot">
        <button type="button" className="btn btn--primary btn--lg" onClick={() => void add()}>
          {t("Add")}
        </button>
      </div>
    </>
  );
}

/** Makes an add-on out of an own source, to give to others. */
function Pack({ source, onDone }: { source: HubSource; onDone: () => void }) {
  const [card, setCard] = useState({ name: source.name, author: "", about: "" });
  const [busy, setBusy] = useState(false);
  /** An address seems to hold a key; packed all the same on another click. */
  const [asks, setAsks] = useState(false);
  const [wrong, setWrong] = useState<ReturnType<typeof packWhy> | null>(null);
  const ready = Object.values(card).every((v) => v.trim());
  const pack = async () => {
    const to = await pickSavePath(`${source.id}.admaddon`, PACKAGE);
    if (!to) return;
    setBusy(true);
    setWrong(null);
    try {
      const sites = await api.addonPackSource(source.id, card, asks, to);
      toast(t("Saved"), { kind: "success", body: sites.length ? t("Its pictures are on other sites, which are on its card now: {sites}", { sites: sites.join(", ") }) : to });
      onDone();
    } catch (e) {
      setAsks(String(e).includes("addon-secret"));
      setWrong(packWhy(e));
    }
    setBusy(false);
  };
  return (
    <>
      <div className="hub__body">
        <h2>{t("Pack as an add-on")}</h2>
        <p className="hubwork__by">{t("One file others can install. They see what you write here, and the sites it asks.")}</p>
        <Field label={t("Name")}>
          <TextField value={card.name} label={t("Name")} onChange={(name) => setCard({ ...card, name })} />
        </Field>
        <Field label={t("Who makes it")}>
          <TextField value={card.author} label={t("Who makes it")} onChange={(author) => setCard({ ...card, author })} />
        </Field>
        <Field label={t("What it finds, in a sentence")}>
          <TextArea value={card.about} label={t("What it finds, in a sentence")} onChange={(about) => setCard({ ...card, about })} />
        </Field>
        {wrong && <Wrong {...wrong} />}
      </div>
      <div className="hub__foot">
        <button type="button" className="btn btn--primary btn--lg" disabled={busy || !ready} onClick={() => void pack()}>
          {busy ? t("Looking…") : asks ? t("Pack it anyway…") : t("Pack…")}
        </button>
      </div>
    </>
  );
}

function Editor({ recipe: first, isNew, lists: given, onDone }: Draft & { onDone: () => void }) {
  const [recipe, keepRecipe] = useState(first);
  const [lists, setLists] = useState(given);
  /** The recipe as text while that is open, and whether it can be read as it is now. */
  const [text, setText] = useState<string | null>(null);
  const [broken, setBroken] = useState(false);
  const [busy, setBusy] = useState(false);
  const [wrong, setWrong] = useState<ReturnType<typeof why> | null>(null);

  const asText = (r: Recipe) => JSON.stringify(r, null, 2);
  const setRecipe = (r: Recipe) => {
    keepRecipe(r);
    setBroken(false);
    if (text !== null) setText(asText(r));
  };
  const kinds = kindsOf(recipe);
  const list = lists.find((l) => l.path === recipe.search[0]?.list) ;
  const choices = choicesOf(recipe);
  const listedElsewhere = !!recipe.search[0]?.item.files;
  const ready = !broken && !!recipe.name.trim() && kinds.length > 0 && (!canMap(recipe) || listedElsewhere || isWhole(choices));
  const choose = (role: Role, value: string) => {
    const next: Choices = { ...choices, [role]: value };
    if (!value) delete next[role];
    setRecipe(withChoices(recipe, list!.path, next));
  };
  /** Until the text is whole again nothing can be saved: it would be the version before it. */
  const write = (s: string) => {
    setText(s);
    try {
      const r = JSON.parse(s) as Recipe;
      if (Array.isArray(r.search) && r.search.every((x) => x.item && x.kinds && typeof x.url === "string") && Array.isArray(r.hosts) && typeof r.name === "string") {
        // Another id would be another source, and leave this one behind.
        keepRecipe(isNew ? r : { ...r, id: first.id });
        setBroken(false);
        return;
      }
    } catch {
      // Said below.
    }
    setBroken(true);
  };
  const save = async () => {
    setBusy(true);
    try {
      await api.hubAddSource(JSON.stringify(recipe));
      if (isNew) await switchSource(recipe.id, true);
      else await loadSources();
      onDone();
    } catch (e) {
      setWrong(why(e));
    }
    setBusy(false);
  };

  return (
    <>
      <div className="hub__body">
        <Field label={t("Name")}>
          <TextField value={recipe.name} label={t("Name")} onChange={(name) => setRecipe({ ...recipe, name })} />
        </Field>
        {kindsAreFree(recipe) && (
          <div className="hub__kinds">
            {KINDS.map((k) => (
              <Checkbox key={k} checked={kinds.includes(k)} onChange={(on) => setRecipe(withKinds(recipe, KINDS.filter((x) => (x === k ? on : kinds.includes(x)))))}>
                {kindName(k)}
              </Checkbox>
            ))}
          </div>
        )}
        {canMap(recipe) && list && (
          <>
            <p className="hubwork__by">{t("Click a line and choose what it is in the site’s answer.")}</p>
            {lists.length > 1 && (
              <Field label={t("List of results")}>
                <Select
                  value={list.path}
                  label={t("List of results")}
                  options={lists.map((l) => ({ value: l.path, label: `${l.path || "—"} (${l.count})` }))}
                  onChange={(path) => setRecipe(withChoices(recipe, path, guess(lists.find((l) => l.path === path)!)))}
                />
              </Field>
            )}
            <div className="hubmap">
              {ROLES.map((r) => (
                <Part key={r} role={r} list={list} value={choices[r] ?? ""} needed={r === "title" || (r === "file" && !listedElsewhere)} onChange={(v) => choose(r, v)} />
              ))}
            </div>
          </>
        )}
        {canMap(recipe) && !list && <p className="hubwork__by">{t("Test the source to see and change what is what.")}</p>}
        {!isBrowserOnly(recipe) && <Trial recipe={recipe} ready={ready} onLists={(l) => l.some((x) => x.path === recipe.search[0]?.list) && setLists(l)} />}
        <details
          className="hub__text"
          onToggle={(e) => {
            setText(e.currentTarget.open ? asText(recipe) : null);
            setBroken(false);
          }}
        >
          <summary>{t("Advanced")}</summary>
          {text !== null && <TextArea value={text} onChange={write} label={t("Advanced")} rows={12} />}
        </details>
        {broken && <Wrong text={t("This isn’t a source.")} />}
        {wrong && <Wrong {...wrong} />}
        <p className="hubwork__by">{goesTo(recipe)}</p>
      </div>
      <div className="hub__foot">
        <button type="button" className="btn btn--primary btn--lg" disabled={busy || !ready} onClick={() => void save()}>
          {isNew ? t("Add") : t("Save")}
        </button>
      </div>
    </>
  );
}

/** One part of a work: what it is in the example, and the fields it could be instead. */
function Part({ role, list, value, needed, onChange }: { role: Role; list: HubListed; value: string; needed: boolean; onChange: (v: string) => void }) {
  const [open, setOpen] = useState(false);
  const shown = exampleOf(list, value) || value;
  const take = (v: string) => {
    onChange(v);
    setOpen(false);
  };
  return (
    <div className="hubpart" data-open={open || undefined}>
      <button type="button" className="hubpart__line" aria-expanded={open} data-missing={(needed && !value) || undefined} onClick={() => setOpen(!open)}>
        <b>{roleName(role)}</b>
        <span className="ellipsis" title={shown}>
          {shown || "—"}
        </span>
        <Icon name={open ? "chevron-up" : "chevron-down"} size={13} />
      </button>
      {open && (
        <div className="hubpart__fields">
          {!needed && value && (
            <button type="button" onClick={() => take("")}>
              <span>{t("None")}</span>
            </button>
          )}
          {list.fields.map((f) => (
            <button key={f.path} type="button" aria-pressed={value === `{${f.path}}`} title={f.path} onClick={() => take(`{${f.path}}`)}>
              <span className="ellipsis">{f.example}</span>
              <small className="ellipsis">{f.path}</small>
            </button>
          ))}
          {(role === "file" || role === "thumb" || role === "page") && (
            <TextField value={value.startsWith("http") ? value : ""} label={roleName(role)} placeholder={t("Or write it: https://example.org/{id}.pdf")} onCommit={(v) => (!v || v.includes("{")) && onChange(v.trim())} />
          )}
        </div>
      )}
    </div>
  );
}

/** Looks for something with the source as it is now, before it is added. */
function Trial({ recipe, ready, onLists }: { recipe: Recipe; ready: boolean; onLists: (l: HubListed[]) => void }) {
  const local = recipe.search.every((s) => s.local);
  const [words, setWords] = useState("");
  const [busy, setBusy] = useState(false);
  const [out, setOut] = useState<{ of: Recipe; tried?: HubTried; wrong?: ReturnType<typeof why> } | null>(null);
  const go = async () => {
    if (busy || !ready || (!local && !words.trim())) return;
    setBusy(true);
    try {
      const tried = await api.hubTrySource(JSON.stringify(recipe), words);
      setOut({ of: recipe, tried });
      onLists(tried.lists);
    } catch (e) {
      setOut({ of: recipe, wrong: why(e) });
    }
    setBusy(false);
  };
  // What another version of the source found says nothing about this one.
  const now = out?.of === recipe ? out : null;
  const problem = !now?.tried
    ? ""
    : now.tried.found.length
      ? now.tried.files
        ? ""
        : t("The first results have no file to download.")
      : now.tried.seen && !local && !recipe.search.some((s) => s.html)
        ? t("There are results, but no title or no file could be read. Choose other fields.")
        : t("The site answered, but nothing was found. Try another word.");
  return (
    <div className="hub__trial">
      <form
        className="inline"
        onSubmit={(e) => {
          e.preventDefault();
          void go();
        }}
      >
        <TextField value={words} onChange={setWords} label={t("What are you looking for?")} placeholder={t("What are you looking for?")} icon="search" />
        <button type="submit" className="btn btn--sm" disabled={busy || !ready || (!local && !words.trim())}>
          {busy ? t("Looking…") : t("Test the source")}
        </button>
      </form>
      {now?.wrong && <Wrong {...now.wrong} />}
      {problem && <Wrong text={problem} />}
      {now?.tried?.found.slice(0, 4).map((f, i) => <Found key={i} work={f} />)}
    </div>
  );
}

function Found({ work }: { work: HubFound }) {
  return (
    <div className="hubfound">
      <b className="ellipsis">{work.title}</b>
      <small className="ellipsis">{[work.by, work.year].filter(Boolean).join(" · ")}</small>
      <small className="ellipsis" title={work.file || work.files}>
        {work.file || work.files}
      </small>
    </div>
  );
}

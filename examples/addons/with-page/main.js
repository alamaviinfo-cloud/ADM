// An add-on with a page of its own and a setting. ADM draws the page; this only says what is on it.
const PAGE = 24;
/** Asking for less makes the answer much smaller. */
const FIELDS = "id,title,url,creation_date,share_license_status,creators,images";
const ROOMS = [
  "African Art",
  "American Painting and Sculpture",
  "Chinese Art",
  "Decorative Art and Design",
  "Egyptian and Ancient Near Eastern Art",
  "European Painting and Sculpture",
  "Indian and Southeast Asian Art",
  "Islamic Art",
  "Japanese Art",
  "Medieval Art",
  "Photography",
  "Textiles",
];
const TEXTS = {
  en: { find: "Look for something in the museum", more: "More", all: "All rooms", none: "Nothing here." },
  tr: { find: "Müzede bir şey ara", more: "Devamı", all: "Bütün bölümler", none: "Burada bir şey yok." },
};
const say = TEXTS[adm.lang] ?? TEXTS.en;

/** What ADM asks when the page is opened, and again after every click with the new `state`. */
export async function screen(id, { state }) {
  const { room, words, page = 1 } = state;
  const search = { type: "search", id: "words", label: say.find, state: { room: null, page: 1 } };
  if (!room && !words) {
    // A thing with a `state` leads there: the state is laid over the one the page has now.
    const doors = ROOMS.map((title) => ({ title, state: { room: title, page: 1 } }));
    return { parts: [search, { type: "list", items: doors }] };
  }
  const works = await find({ room, words, page });
  return {
    parts: [
      search,
      { type: "heading", text: room ?? words },
      works.length ? { type: "grid", items: works } : { type: "text", text: say.none },
      works.length === PAGE && { type: "button", label: say.more, state: { page: page + 1 } },
      { type: "button", label: say.all, state: { room: null, words: null, page: 1 } },
    ].filter(Boolean),
  };
}

async function find({ room, words, page }) {
  const asked = { cc0: 1, has_image: 1, limit: PAGE, skip: (page - 1) * PAGE, fields: FIELDS };
  if (room) asked.department = room;
  if (words) asked.q = words;
  if (adm.settings.shown) asked.currently_on_view = 1;
  const query = Object.entries(asked).map(([n, v]) => `${n}=${encodeURIComponent(v)}`);
  const { data } = (await adm.get(`https://openaccess-api.clevelandart.org/api/artworks/?${query.join("&")}`)).json();
  return data.filter((a) => a.images?.web).map((a) => ({
    // On a page every work says its kind.
    kind: "picture",
    id: String(a.id),
    title: a.title,
    by: a.creators.map((c) => c.description).join(", "),
    year: a.creation_date,
    license: a.share_license_status,
    thumb: a.images.web.url,
    page: a.url,
    files: [a.images.print, a.images.web].filter(Boolean).map((i) => ({
      name: `${a.title} (${i.width}×${i.height}).jpg`,
      url: i.url,
      size: i.filesize,
      height: i.height,
    })),
  }));
}

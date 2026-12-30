// A site that answers with JSON: https://openaccess-api.clevelandart.org
const PAGE = 24;
/** Asking for less makes the answer much smaller. */
const FIELDS = "id,title,url,creation_date,share_license_status,creators,images";

/** What Discover asks when somebody looks for something. */
export async function search({ words, page }) {
  const address =
    "https://openaccess-api.clevelandart.org/api/artworks/?cc0=1&has_image=1" +
    `&limit=${PAGE}&skip=${(page - 1) * PAGE}&fields=${FIELDS}&q=${encodeURIComponent(words)}`;
  const { data } = (await adm.get(address)).json();
  return data.filter((a) => a.images?.web).map(work);
}

function work(a) {
  return {
    id: String(a.id),
    title: a.title,
    by: a.creators.map((c) => c.description).join(", "),
    year: a.creation_date,
    license: a.share_license_status,
    thumb: a.images.web.url,
    page: a.url,
    // They come with the search, so there is no `files` function here. The museum also has each
    // picture as a TIFF, but those can be larger than 1 GB.
    files: [a.images.print, a.images.web].filter(Boolean).map((i) => ({
      name: `${a.title} (${i.width}×${i.height})${ending(i.url)}`,
      url: i.url,
      size: i.filesize,
      height: i.height,
    })),
  };
}

const ending = (url) => url.slice(url.lastIndexOf("."));

// A site that answers with web pages: its results are read out of the table it shows.
const SITE = "https://datatracker.ietf.org";

/** What Discover asks when somebody looks for something. */
export async function search({ words, page }) {
  // The site shows everything at once.
  if (page > 1) return [];
  const answer = await adm.get(`${SITE}/doc/search?rfcs=on&name=${encodeURIComponent(words)}`);
  const rows = adm.html(answer.text()).all("tr:has(td.doc)");
  adm.log(rows.length, "rows");
  return rows.map(work).filter(Boolean);
}

function work(row) {
  const link = row.one("td.doc a[href^='/doc/rfc']");
  const title = row.one("td.doc b")?.text().trim();
  if (!link || !title) return null;
  const number = link.attr("href").replace(/\D/g, "");
  return {
    id: number,
    title: `RFC ${number}: ${title}`,
    by: "IETF",
    year: row.text().match(/\b(19|20)\d\d-\d\d\b/)?.[0],
    page: adm.link(link.attr("href"), SITE),
  };
}

/** What Discover asks when one of them is opened. */
export async function files({ id }) {
  const file = (kind) => ({ name: `RFC ${id}.${kind}`, url: `https://www.rfc-editor.org/rfc/rfc${id}.${kind}` });
  // Older ones were only ever text.
  return Number(id) >= 8650 ? [file("pdf"), file("txt")] : [file("txt")];
}

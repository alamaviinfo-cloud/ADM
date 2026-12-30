/** The search forms of a page, as addresses ADM can ask: the browser sees those a script drew, too. */
export interface FormInfo {
  method: string;
  /** Whole; without a query of its own it would be the page. */
  action: string;
  /** What the form says about itself: its role, class and id. */
  says: string;
  fields: Array<{ type: string; name: string; value: string }>;
}

const WORD = /^(q|s|k|wd|query|search|keywords?|term|text|find|search_query|searchterm|srsearch|ara|arama)$/i;
/** Values made for one visit are of no use tomorrow, and may tell who the visitor is. */
const ONCE = /token|csrf|nonce|session|sid$|auth|key$|user|mail/i;

/** Where a form leads; empty when the site wrote no address there. */
function leads(f: HTMLFormElement, doc: Document): string {
  try {
    return new URL(f.getAttribute('action') || doc.location.href, doc.baseURI).href;
  } catch {
    return '';
  }
}

/** Runs in the page. */
export function readForms(doc: Document = document): FormInfo[] {
  return Array.from(doc.forms)
    .slice(0, 40)
    .map((f) => ({
      method: f.getAttribute('method') ?? '',
      action: leads(f, doc),
      says: [f.getAttribute('role'), f.getAttribute('class'), f.id].join(' '),
      fields: Array.from(f.querySelectorAll('input'))
        .filter((i) => i.name)
        .map((i) => ({ type: i.type, name: i.name, value: i.type === 'hidden' ? i.value : '' })),
    }));
}

/** The likeliest search first; `{query}` stands for the words. */
export function searchAddresses(forms: FormInfo[]): string[] {
  const found: Array<{ points: number; address: string }> = [];
  for (const f of forms) {
    if (!/^(get)?$/i.test(f.method) || f.fields.some((i) => i.type === 'password' || i.type === 'file')) continue;
    const words = f.fields
      .filter((i) => i.type === 'text' || i.type === 'search')
      .map((i) => ({ name: i.name, points: (i.type === 'search' ? 3 : 0) + (WORD.test(i.name) ? 2 : 0) }))
      .sort((a, b) => b.points - a.points);
    const word = words[0];
    if (!word) continue;
    let url: URL;
    try {
      url = new URL(f.action);
    } catch {
      continue;
    }
    if (!/^https?:$/.test(url.protocol)) continue;
    const points = word.points + (/(^|\s)search(\s|$)/.test(f.says) ? 4 : /search/i.test(f.says + url.pathname) ? 1 : 0);
    if (!points) continue;
    // As the browser does: the form's fields take the place of the address's own.
    const fixed = new URLSearchParams();
    for (const i of f.fields) if (i.type === 'hidden' && i.value && i.value.length < 24 && !ONCE.test(i.name)) fixed.append(i.name, i.value);
    const before = fixed.toString();
    const name = new URLSearchParams([[word.name, '']]).toString();
    const address = `${url.origin}${url.pathname}?${before ? `${before}&` : ''}${name}{query}`;
    if (!found.some((x) => x.address === address)) found.push({ points, address });
  }
  return found.sort((a, b) => b.points - a.points).map((x) => x.address);
}

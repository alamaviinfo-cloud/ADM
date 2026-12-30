// What the code of an add-on finds as `adm`. `host` is ADM's side of it, seen only in here.
(host, lang, settings) => {
  "use strict";
  const MAX_JSON = 1024 * 1024;
  // Text cut in the middle of a letter would not reach ADM otherwise.
  const text = (v) => String(v).toWellFormed();
  const json = (v) => JSON.stringify(v, (_, x) => (typeof x === "string" ? x.toWellFormed() : x));

  const waiting = new Map();
  const ask = (need) =>
    new Promise((ok, no) => {
      const line = json(need);
      if (line.length > MAX_JSON + 10000) throw new Error("larger than 1 MB");
      waiting.set(host.need(line), [ok, no]);
    });
  const settle = (id, ok, value) => {
    const w = waiting.get(id);
    waiting.delete(id);
    if (!w) return;
    if (ok) w[0](value);
    else w[1](new Error(value));
  };

  const fetched = ({ status, url, headers, body }) =>
    Object.freeze({
      status,
      ok: status >= 200 && status < 300,
      url,
      headers: Object.freeze(headers ?? {}),
      text: () => body,
      json: () => JSON.parse(body),
    });
  const fetch = async (method, url, headers, body) => {
    const h = {};
    for (const [n, v] of Object.entries(headers ?? {})) h[text(n)] = text(v);
    return fetched(await ask({ do: "fetch", method, url: text(url), headers: h, body }));
  };
  const form = (fields) =>
    Object.entries(fields)
      .map(([n, v]) => encodeURIComponent(text(n)) + "=" + encodeURIComponent(text(v)))
      .join("&");

  const element = (id) =>
    Object.freeze({
      all: (selector) => host.all(id, text(selector)).map(element),
      one: (selector) => {
        const [found] = host.one(id, text(selector));
        return found === undefined ? null : element(found);
      },
      text: () => host.text(id),
      attr: (name) => host.attr(id, text(name)) ?? null,
    });

  const adm = Object.freeze({
    lang,
    settings: Object.freeze(settings),
    get: (url, { headers } = {}) => fetch("GET", url, headers),
    post: (url, { json: data, form: fields, headers } = {}) =>
      data !== undefined
        ? fetch("POST", url, { "content-type": "application/json", ...headers }, json(data))
        : fetch("POST", url, { "content-type": "application/x-www-form-urlencoded", ...headers }, form(fields ?? {})),
    html: (page) => element(host.html(text(page))),
    link: (address, base) => host.link(text(address), text(base)) ?? null,
    store: Object.freeze({
      get: (key) => ask({ do: "storeGet", key: text(key) }),
      set: (key, value) => ask({ do: "storeSet", key: text(key), value: value ?? null }),
      remove: (key) => ask({ do: "storeRemove", key: text(key) }),
    }),
    log: (...words) => host.log(words.map((w) => (typeof w === "string" ? text(w) : (json(w) ?? text(w)))).join(" ")),
  });
  Object.defineProperty(globalThis, "adm", { value: adm, enumerable: true });
  return { settle, json, forget: () => waiting.clear() };
}

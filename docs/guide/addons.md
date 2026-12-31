# Writing an add-on for ADM

[Türkçe](addons.tr.md)

An add-on lets ADM find things on one more site or in your own archive. What it finds shows up in *Discover*, and
it can have pages of its own in the left panel. It is one `.admaddon` file (a zip) that anybody can make.

- [Your own archive, without code](#your-own-archive-without-code)
- [Your first add-on with code, in five minutes](#your-first-add-on-with-code-in-five-minutes)
- [The card](#the-card) · [What the code can use](#what-the-code-can-use) · [Pages](#pages) · [Limits](#limits)
- [Publishing](#publishing)

## Your own archive, without code

1. Write a list of your files and put it where they are, at an `https` address:

   ```json
   [
     { "title": "Letters from Kashgar", "by": "Ayşe", "year": "1962", "file": "https://archive.example.org/letters-1962.pdf" }
   ]
   ```

2. In ADM open *Discover › Sources › Add a source*, paste the address of the list and choose which field is the
   title and which the file. From now on Discover searches it.
3. *Pack as an add-on* beside the source asks for a name and an author and writes the file others can install.

When the list changes, nobody needs a new package. [The example](../../examples/addons/own-archive) shows what is
inside such a file.

## Your first add-on with code, in five minutes

1. Copy the folder [json-site](../../examples/addons/json-site). It searches a museum that gives its works away.
2. In ADM open *Add-ons › Developer › Load a folder…* and pick your copy. Look for "cat" in *Discover*: its
   results are there.
3. Change something in `main.js` and search again. ADM reads the folder anew by itself. Under *Developer* you see
   every request, what `adm.log(…)` said, and the line a mistake is in.
4. Now make it yours: another `id`, `name`, `home` and `hosts` in `adm-addon.json`, and your site's address in
   `main.js`.
5. *Pack…* writes the `.admaddon` file.

A site without JSON answers is read with CSS selectors: see [html-site](../../examples/addons/html-site/main.js).
For completion in your editor put [adm.d.ts](../../examples/addons/adm.d.ts) beside `main.js`.

## The card

`adm-addon.json` says what the add-on is. An unknown field is an error, so a slip doesn't pass unseen.

| Field | |
|---|---|
| `id` | 2 to 40 of `a-z`, `0-9` and `-`. Never change it: it is how ADM knows a newer version. |
| `name`, `author`, `license` | People see them before they install. |
| `version` | 1 to 3 numbers with dots; `1.10` is newer than `1.9`. |
| `api` | `1` |
| `home` | The site's page, or yours. |
| `about` | One sentence by language; `en` is needed. |
| `hosts` | The only sites the add-on can ask, with everything under them. Pictures have to be on them too; files may be elsewhere. |
| `source` | `{ "kinds": [...] }` of `video`, `picture`, `audio`, `document`, if it searches for Discover. |
| `screens` | Its pages: `id` and `title` by language. |
| `settings` | What people can choose: `id`, `label` by language and `type`: `text`, `choice` with `options`, `switch` or `secret`. |

It needs `source` or `screens`, or both.

## What the code can use

`main.js` is a module; it may import other `.js` files of the folder (`./read.js`). ADM calls:

```js
export async function search({ kind, words, page }) { return [ /* works */ ]; }
export async function files(work) { return [ /* files */ ]; }   // not called when the work came with its files
export async function screen(id, { state }) { return { parts: [ /* below */ ] }; }
```

A work has `id` and `title`, and may have `by`, `year`, `note`, `license`, `thumb`, `page` and `files`. A file has
`url`, and may have `name`, `size`, `seconds`, `height` and `checksum` (`sha256:…`, which ADM compares).

The code has JavaScript and `adm`, nothing else: no `fetch`, no files, no timers.

| | |
|---|---|
| `adm.get(url, { headers })`, `adm.post(url, { json or form, headers })` | `status`, `ok`, `url`, `headers`, `text()`, `json()` |
| `adm.html(text)` | A page to read: `all(selector)`, `one(selector)`, `text()`, `attr(name)` |
| `adm.link(address, page)` | The whole address of a link on a page |
| `adm.store.get`, `set`, `remove` | A small box that stays |
| `adm.settings` | What the user chose |
| `adm.lang`, `adm.log(…)` | The language of the window; the log under *Developer* |

It runs only when somebody does something in ADM. It can't start a download, and it has no cookies: a site that
wants a login or a CAPTCHA stays closed.

## Pages

`screen(id, { state })` answers with a list of parts, and ADM draws them. After every click it is called again with
the new `state`. The table of the parts is in [Discover and its sources](discover.md#making-one);
[with-page](../../examples/addons/with-page/main.js) uses most of them.

## Limits

| | |
|---|---|
| Package | 2 MB, 100 files, 8 MB unpacked |
| Memory | 64 MB |
| One call | 2 seconds of work, 30 seconds in all, 20 requests, 4 at once |
| One answer of a site | 16 MB; a page for `adm.html` 4 MB |
| Works, files, parts | 200, 500, 500 |
| `adm.store` | 1 MB |

Programs are never offered by an add-on. Add-ons with code run on a Mac, on Linux and on Windows. They need a system
that can lock their box; where it can't (Windows on ARM, a Linux kernel without filters for system calls), ADM doesn't
take them. Those without code work everywhere.

## Publishing

Put the file at an `https` address that ends in `.admaddon`. A click on such a link opens its card in ADM. People who
installed it from a link are offered newer versions from the same link, so give the newest file the same address.
The list is different: it needs an address of its own for every version (`my-addon-1.0.0.admaddon`), and the older
file has to stay there until the list has the new one.

ADM shows [its own list](../../community/list.json) under *Add-ons › Community* and asks for it once a day at most. To
get on it, see [the rules](../../community/RULES.md) and [how to add yours](../../community/README.md).

# Discover and its sources

Discover finds works in open archives, and programs, by words. A click on a result shows who made it, what its
license allows and its files; *Download* saves them like any other link, with the credit in the
download's description.

- Your words go to every source that is on, and to no other. No account, key or cookie is sent.
- The license is what the source says. ADM shows it but can't check it.
- Most archives are written in English, so English words find more.

## Programs

With *Programs* chosen, a system can be chosen beside it; this computer's is chosen from the start. ADM
picks the file that fits the system and its processor. The other files stay in the list.

| Source | System | How it is asked |
|---|---|---|
| Homebrew | macOS | Its list is fetched once a day; your words are compared on your computer. |
| winget | Windows | The same. The files of a program are asked for when it is opened. |
| F-Droid | Android | The same, once a week, and only when Android is chosen (about 25 MB). |
| Flathub | Linux | Your words go to its search. The file is a `.flatpakref`, which the software center installs from. |
| GitHub | all | Your words go to its search: projects with 50 stars or more, and the files of their newest release. |

- The file comes from where the source says its maker has it; the site is named above *Download*.
- When the source gives a checksum, the download is checked against it and fails if it differs.
- ADM asks the maker's server under its own name, not a browser's: some makers answer browsers with a
  page instead of the file.
- When nothing fits, nothing is ticked. ADM doesn't guess.
- Finished files are marked as downloaded from the internet, so macOS and Windows check a program before
  its first start (*Settings* → *Security*).
- Free to download isn't always free to use: the catalogs also have programs that ask for money later.
- ADM downloads; installing and updating is up to you.

## Adding the site you are on

In the browser, open the extension on a site and press *Add this site to my sources*. ADM asks the site under
its own name, without cookies and at most eight times, finds its search and the list of results, and shows
what it found. Nothing is added until you press *Add*.

- *Wrong, let me show you* opens a page of results. Click the title of one; the click doesn't open it.
- When no search is found, search for something on the site yourself and press the button again, or add only
  the list on the page. Its words are then compared on your computer.
- ADM keeps only how the site is searched, not its pages. The site is asked when you search, and a result's
  own page when you open it: the files it links to are listed there.
- A site that lets no programs in, or shows its results only in a browser, can be added too: Discover then
  shows *Search on …*, and your words go there only when you click it, in your browser.
- When several searches find nothing and neither does the word that worked at first, *This site may have
  changed* appears beside the source. *Teach again* keeps its name, kinds and place.
- The button isn't there in private windows: a source would leave a trace in ADM.

## Adding a source by its address

*Discover* → *Sources* takes the address of:

- **a site.** ADM looks for its search as above, and you choose the list that shows its works.
- **a book catalog** (OPDS) or **a feed or podcast** (Atom, RSS). If it can be searched, your words go
  to its search. If it can't, the whole list is fetched and your words are compared on your computer.
  When a search isn't recognized, write `{query}` in the address where the word goes.
- **a search with JSON answers.** Look for something on the site first and paste that address, or write
  `{query}` where the word goes. The app shows an example answer; click what is the title, the file, the
  picture and so on.
- **a page that names its feeds.** They are listed to choose from.

- **an address that gives one whole list** as JSON. Your words are compared on your computer.

*Test the source* looks for something before anything is added. A source you added can be changed with
the pen beside it; *Export…* writes all of yours to one file and *Import…* reads such a file. An address
that holds a key of yours takes it along into that file.

Discover doesn't log in, and doesn't get around a site that says no. Web pages are read only of sites you
added yourself. Servers in the home network can't be sources.

## Add-ons

An add-on brings a source that somebody else made, as one `.admaddon` file. *Add-ons* in the left panel takes
a link to it, or the file itself (*From a file…*). A click on such a link in the browser opens the same card.

- The card shows who made it, its license and the only sites it can ask. Nothing is added until you press
  *Install*. A newer version that wants to ask another site shows that site first.
- Its results are in Discover beside the others. The switch stops it at once; removing it deletes what it
  stored.
- An add-on with the same id takes the place of the installed one; the card names that one. Only an update
  from the same link, or from the community's list, keeps what the add-on had stored.
- *Update* shows up when there is a newer version where it came from. Nothing is updated by itself.
- *Community* has the add-ons somebody has looked at, once there is a list of them. ADM reads the list about
  once a day and doesn't tell it what you have installed. One that turns out to be harmful is switched off, and
  the reason is shown.
- Some add-ons contain code. It runs in a closed box: it can't see your files, your downloads or your other
  sources, and ADM asks only the sites on the card for it. Your words do go to those sites.
- Some add-ons have pages of their own; they are in the left panel under *Add-ons*, and a work on them opens
  and downloads as in Discover. *…* › *Settings…* has what can be chosen for an add-on.
- Programs are never offered by an add-on.
- ADM doesn't check what an add-on finds. Who made it is what its card says, no more.

### Making one

The [guide](addons.md) begins with your own archive, which needs no code, and lists everything an add-on can use.

A folder with `adm-addon.json` (the card) and `main.js` is an add-on. Three small ones to start from:
[a site with JSON answers](../../examples/addons/json-site/main.js),
[a site with web pages](../../examples/addons/html-site/main.js) and
[one with a page and a setting](../../examples/addons/with-page/main.js). *Add-ons* → *Developer* → *Load a folder…*
reads it anew whenever you change it and shows what the add-on asked for and logged; *Pack…* makes one file
of it. A source you made by its address becomes an add-on too, with *Pack as an add-on* in *Sources*; it
then contains no code at all.

A page is what `screen(id, { state })` answers: `{ parts: [...] }`, 500 parts and items at most. ADM draws
them, calls `screen` again with the new `state` after every click, and has the way back and a button to refresh.

| `type` | Fields |
|---|---|
| `heading`, `text` | `text` |
| `search` | `id`, `label`; the words come as `state[id]` |
| `choice` | `id`, `label`, `options`: texts or `{ id, label }`; until the user chooses, the first is shown as chosen and `state[id]` isn't there |
| `button` | `label`, `state` |
| `list`, `grid` | `items`: works as in `search`, each with its `kind`, or `{ title, note, thumb, state }` |
| `link` | `text`, `url`; opens in the browser |

A `state` in a part is laid over the page's when it is clicked; `search` and `choice` may have one too, to
start at page 1 again. `settings` on the card are of the type `text`, `choice` (with `options`), `switch` or
`secret`; the code reads them as `adm.settings.<id>`.

## Writing a source

A source is a small JSON text. It runs nothing: it only says where to ask and where things are in the
answer. Paste its text or an `https` link to it in the same box; *Advanced* shows the text of a source
you are adding or changing. The app's own sources are written the same way:
[sources.json](../../crates/prism-core/src/hub/sources.json).

```json
{
  "id": "film-club",
  "name": "Film club",
  "home": "https://films.example.org",
  "hosts": ["example.org"],
  "search": [
    {
      "kinds": { "video": "film" },
      "url": "https://api.example.org/search?q={query}&type={kind}&n={count}&page={page}",
      "list": "results",
      "item": {
        "title": "{title}",
        "by": "{makers.0.name}",
        "license": "{license_url}",
        "thumb": "{images.[size=small].url}",
        "page": "https://films.example.org/{id}",
        "file": "{download_url}"
      }
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `id` | 2 to 40 of `a-z`, `0-9` and `-`. If another source has it, the new one gets a number. |
| `hosts` | The only sites it may ask, with their subdomains. `https` only; no numbers as addresses and no names from a home network. |
| `license`, `licensePage` | For a site whose works all have one license. |
| `search[].kinds` | `video`, `picture`, `audio`, `document`, `program`, each with the site's own word for it (`{kind}`). |
| `search[].url` | May use `{query}` (needed), `{kind}`, `{count}`, `{page}` and `{start}` (from 1) and `{offset}` (from 0). |
| `search[].local` | `true` for an address without `{query}` that gives everything: the words are compared here. |
| `search[].html` | The answer is a web page: `list` is the CSS selector of a result, and inside it `title`, `link`, `thumb`, `by` and `note` (`.` is the result itself). `next` is the address of later pages, with `{query}` and `{page}`; `word` is a word that finds something. The results are then `entries` with the same names, and a work's page gives `files` with `name` and `url`. |
| `search[].browser` | `true`: the app asks nothing; the search opens in the browser. |
| `search[].skip` | Results whose list of files has one of these in its address are left out. |
| `search[].list` | Where the list of results is in the answer (`a.b.c`). |
| `search[].sort` | A number in each result that says its place, if the list isn't in order. |
| `search[].cut` | Beginnings to leave out, such as `{"title": "File:"}`. |
| `item` | `title`, and `file`, `files` or `inside`, are needed. `inside` is where in a result its own files are. Also: `by`, `note`, `year`, `license`, `licenseName`, `thumb`, `page`, `fileName`, `ending`, `size`, `seconds`, `millis`, `width`, `height`. |
| `files` | For works with several files: `item.files` in the search is the address of their list; here `list`, `item` (`name`, `url`, `size`, `seconds`, `height`, `original`, `sum` as `sha256:…`), `original` and `skip` say how to read it. `{/a.b}` reads from the whole answer. |

In `{a.b}` a number picks from a list, and `[key=value]` picks the first entry with that value.

Answers in JSON are read as they are. OPDS, Atom and RSS are read as `{title, entries, files}`; an entry
has `title`, `by`, `note`, `date`, `rights`, `license`, `thumb`, `page`, `more` (its own page of the
catalog), `seconds` and `files` (`name`, `url`, `size`, `seconds`).

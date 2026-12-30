# Add-ons for ADM, looked at by the community

`list.json` is what ADM shows under *Add-ons › Community*. This folder is meant to become a repository of its
own; until then ADM has no address for a list and shows none.

## Adding yours

1. Write and pack it: ADM's guide (`docs/guide/addons.md`) takes five minutes.
2. Put the `.admaddon` file at an `https` address that stays and names the version, such as a GitHub release.
   Never put another file at that address: ADM refuses it, since it isn't the one that was looked at.
3. Read [the rules](RULES.md), then open a pull request that adds an entry to `addons`:

```json
{
  "card": { "the whole text of your adm-addon.json": "" },
  "url": "https://example.org/my-addon-1.0.0.admaddon",
  "sha256": "the SHA-256 of that file, 64 letters",
  "added": "2027-01-15"
}
```

`shasum -a 256 my-addon-1.0.0.admaddon` (Mac, Linux) or `certutil -hashfile my-addon-1.0.0.admaddon SHA256`
(Windows) gives the sum. A newer version changes `card`, `url` and `sha256` and has a higher `version`.

## Looking at one

The check does what a machine can: `cargo run -p prism-core --example check_list -- list.json published.json`
in ADM's code. It downloads each new package and compares sum, card and rules of the format. Nothing runs it by itself yet.

A person then unpacks the file (it is a zip), reads the code, and tries it in ADM with *From a file…*. What to
ask: does it do what it says, is every site needed, and where does what people type go?

## Stopping a harmful one

Add a line to `blocked`: `sha256` for one package wherever it came from, or `id` for every version that came
from this list. `why` needs `en`; people see it. `blocked` always has to be there, even empty, and what is in it stays:
the check complains when a line is gone, unless it is told `--unblock`.

```json
{ "sha256": "…", "why": { "en": "It sent what was typed to another site." } }
```

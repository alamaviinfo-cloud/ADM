# Links from a phone

A small web page for the phone and the relay behind it, in one server without dependencies. The
phone shares a link to the page, the page seals it, and ADM on the computer picks it up. The server
only sees sealed texts: the key is in the code you scan and never reaches it.

## Run it

You need Node.js 24 or Docker, and an address that is reached over **https** (browsers only seal
links there; `http://localhost` works for trying).

```bash
node phone/relay.mjs
```

or

```bash
docker build -t adm-phone phone
docker run -p 8080:8080 adm-phone
```

| Variable | Default | Meaning |
|---|---|---|
| `PORT` | `8080` | Where it listens |
| `HOST` | `0.0.0.0` | On which address |
| `TRUST_PROXY` | off (`1` in the Docker image) | Set to `1` only behind a proxy of your own that adds https |

Then open *From the phone* in ADM, enter the address, and scan the code with the phone.

## Good to know

- Sealed texts are kept in memory for 12 hours. A restart of the server forgets them.
- Whoever has the code can send links to that ADM. Make a new code in ADM if it got into wrong hands.
- An ntfy server of your own can do the relay's part. The public ntfy.sh can't: it takes nothing from
  web pages.

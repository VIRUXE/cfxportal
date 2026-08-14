# Cfx Portal Asset Manager (Rust)

A small local command-line tool for managing your assets on
[portal.cfx.re](https://portal.cfx.re) (the FiveM/RedM asset store) —
whatever you can do to your assets from the site itself, this covers,
without clicking through the website by hand. Useful for when your
resources need to be managed programmatically instead of doing it all
by hand each time. Builds and runs natively on **both Windows and
Linux**.

The Cfx Portal has no public API or API keys. Its website talks to
`portal-api.cfx.re` using nothing but your logged-in browser session
cookie, so that's what this tool uses too: it reads the cookie straight
out of an installed, logged-in browser (Chrome by default, on either OS)
and reuses it. Nothing is sent anywhere except to `portal.cfx.re` /
`portal-api.cfx.re` and the (Rockstar-hosted) file URLs it gives back.

> The API endpoints this tool talks to are **undocumented** — they were
> found by inspecting the network requests the portal website itself
> makes. They could change at any time without notice; if something
> stops working, that's the first thing to suspect.

## Setup

1. Download the binary for your OS from the [latest release](https://github.com/VIRUXE/cfxportal/releases/latest).
2. Log in to <https://portal.cfx.re> in Chrome (or another supported browser — see below).

That's it for a normal desktop — commands read the browser session directly.
If your machine has no usable browser (a headless Linux server, or Chrome's
encrypted cookie store — see [below](#if-automatic-cookie-extraction-doesnt-work)),
save a session once and every later command reuses it:

```bash
cfxportal login --cookie "cfx_session=...; other=..."   # saved to your config dir
cfxportal list                                          # no flags needed anymore
cfxportal logout                                        # forget it again
```

## Usage

```bash
# Save your session so later commands need no browser or --cookie.
# With no options it extracts from your browser and caches it; on a
# browserless machine, hand it the cookie (see the fallback section below).
cfxportal login
cfxportal login --cookie "cfx_session=...; other=..."

# Forget the saved session
cfxportal logout

# Who am I logged in as?
cfxportal whoami

# List every asset that's been granted to you
cfxportal list

# Filter the list by name
cfxportal list --search "police"

# List assets you've created/published yourself
cfxportal created

# Download one asset (by grant ID, or partial/case-insensitive name match)
cfxportal download "vespucci"
cfxportal download 27473416

# Back up EVERY granted asset to ./cfx-assets
cfxportal download-all

# ...to somewhere else
cfxportal download-all --out "D:\CfxBackups"

# Transfer a granted asset to another user (you'll get a confirmation
# email from the portal -- the transfer proceeds once you click its link)
cfxportal transfer "vespucci" SomeUsername

# Changed your mind? Cancel while it's still pending
cfxportal transfer "vespucci" --cancel
```

Every command accepts `--browser` if you're logged in somewhere other than
Chrome:

```bash
cfxportal --browser edge list
cfxportal --browser firefox download-all
```

Supported values: `chrome`, `edge`, `brave`, `firefox`, `opera`, `vivaldi`, `chromium`, `librewolf`.

### If automatic cookie extraction doesn't work

Some setups (locked cookie databases, unusual profiles, etc.) can prevent
reading the cookie straight out of the browser — and headless Linux boxes
have no browser to read from at all. In particular, **Chrome 127+ on Windows
encrypts cookies with app-bound encryption**: the per-profile cookie key is
wrapped by Chrome's own elevation service and can only be unwrapped by Chrome
itself, so this tool (like most third-party cookie readers) can't decrypt it
and you'll see a `decrypt_encrypted_value failed` error. Running as
administrator does **not** fix this — elevation alone doesn't unwrap the
app-bound key. Your options:

- Log in to the portal in **Firefox** and pass `--browser firefox` — Firefox
  has no app-bound encryption, so extraction works normally.
- Or grab the cookie by hand and save it once:

  1. Open <https://portal.cfx.re> and log in.
  2. Open DevTools (F12) → **Network** tab, reload the page.
  3. Click any request to `portal-api.cfx.re`, find the **Cookie** request header, and copy its full value.
  4. Save it — validated first, then cached to your config dir for reuse:

     ```bash
     cfxportal login --cookie "cfx_session=...; other=..."
     ```

  From then on every command uses the saved session automatically. When it
  eventually expires (`Not logged in`), repeat the `login` step with a fresh
  cookie, or `cfxportal logout` to clear it.

### Persistent / headless setups

Passing `--cookie` by hand every run gets old fast, especially on a
headless server. Instead:

- **Recommended: `cfxportal login --cookie "..."`.** It validates the cookie,
  then saves it to your platform config directory — **not** the current
  folder, so it follows your user account no matter where you run the tool
  from:
  - Windows: `%APPDATA%\cfxportal\session.cookie`
  - Linux: `~/.config/cfxportal/session.cookie` (`$XDG_CONFIG_HOME`)
  - macOS: `~/Library/Application Support/cfxportal/session.cookie`

  Every later command reuses it with no flags; `cfxportal logout` deletes it.
- Set the `CFXPORTAL_COOKIE` env var once, and every command picks it up
  automatically — no flag needed.
- Or point `--cookie-file` (or the `CFXPORTAL_COOKIE_FILE` env var) at a
  file containing either a raw `Cookie` header, or a Netscape-format
  `cookies.txt` export (e.g. from a "cookies.txt" browser extension) —
  export it from a logged-in browser elsewhere, copy it over, done.

  ```bash
  cfxportal --cookie-file ./cookies.txt list
  ```

- Or simplest of all: just drop a `cookies.txt` next to wherever you run
  `cfxportal` from. If one's found in the current directory and no other
  cookie source was given, it's used automatically.

When several are present, the cookie is resolved in this order: `--cookie` /
`CFXPORTAL_COOKIE` → `--cookie-file` / `CFXPORTAL_COOKIE_FILE` / `./cookies.txt`
→ the saved session from `login` → live browser extraction.

## Scripting / JSON output

Pass `--json` (global, works on any command) to get machine-readable output
instead of human tables — handy for scripts and agents:

```bash
cfxportal whoami --json      # {"authenticated":true,"username":...,"email":...}
cfxportal list --json        # the full array of granted assets
cfxportal download x --json  # {"results":[{"asset":...,"path":"..."}]}
```

On success, JSON is written to **stdout**. On failure the error is written to
**stderr** as `{"ok":false,"error":"..."}` and the process exits non-zero, so
scripts can branch on the exit status and parse stdout only on success.

## Notes

- **Downloads land as whatever filename the portal gives back** (falls back to `<asset name>.zip` if none is provided), inside the `--out` directory (default `./cfx-assets`).
- Assets with multiple game targets (e.g. GTA5 and RDR3 builds of the same asset) download one file per game, suffixed accordingly.
- `download-all` skips assets the creator has disabled by default (they can't be downloaded anyway) — pass `--no-skip-disabled` to attempt them too.
- Apart from `transfer`, this tool only ever *reads* your assets and downloads files you already own. `transfer` is the single command that changes anything on the portal — it always asks for confirmation first (skip with `--yes`), and a pending transfer can be cancelled with `--cancel` right up until it completes. Completed transfers are irreversible.


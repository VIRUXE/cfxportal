//! Authentication helpers.
//!
//! The Cfx Portal (portal.cfx.re) has no public API keys - the website
//! itself authenticates purely via a browser session cookie set when you
//! log in with your Cfx/Rockstar account. This module gets that same
//! session either by lifting the cookie straight out of an installed,
//! logged-in browser (recommended, and fully automatic on both Windows
//! and Linux), or from a value pasted in manually as a fallback.

use reqwest::blocking::Client;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, COOKIE, USER_AGENT};
use serde::{Deserialize, Serialize};

const ME_URL: &str = "https://portal-api.cfx.re/v1/me";

// Cookies for the portal are set on the cfx.re domain (portal.cfx.re is a
// subdomain of it), so we ask for anything under cfx.re.
const COOKIE_DOMAIN: &str = "cfx.re";

pub const SUPPORTED_BROWSERS: &[&str] = &[
    "chrome", "edge", "brave", "firefox", "opera", "vivaldi", "chromium", "librewolf",
];

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct Me {
    pub id: i64,
    pub username: String,
    pub email: String,
}

/// Read a cookie from standard input, for `login --cookie-stdin`. This keeps
/// the (credential) cookie out of shell history and the process argument
/// list, unlike passing it as `login "<cookie>"`.
pub fn read_cookie_stdin() -> Result<String, String> {
    use std::io::Read;
    let mut buf = String::new();
    std::io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| format!("Could not read cookie from stdin: {e}"))?;
    let trimmed = buf.trim().to_string();
    if trimmed.is_empty() {
        return Err("No cookie was provided on stdin.".to_string());
    }
    Ok(trimmed)
}

/// Lift the portal session cookie straight out of a logged-in browser.
///
/// This can fail on recent Chrome builds, whose cookie store uses app-bound
/// encryption that third-party tools can't read (`decrypt_encrypted_value
/// failed`); in that case fall back to `login "<cookie>"` / `--cookie-file`.
pub fn extract_cookie_header(browser: &str) -> Result<String, String> {
    let domains = Some(vec![COOKIE_DOMAIN.to_string()]);
    let browser_lower = browser.to_lowercase();

    let cookies = match browser_lower.as_str() {
        "chrome" => rookie::chrome(domains),
        "edge" => rookie::edge(domains),
        "brave" => rookie::brave(domains),
        "firefox" => rookie::firefox(domains),
        "opera" => rookie::opera(domains),
        "vivaldi" => rookie::vivaldi(domains),
        "chromium" => rookie::chromium(domains),
        "librewolf" => rookie::librewolf(domains),
        other => {
            return Err(format!(
                "Unsupported --browser '{other}'. Choose one of: {}",
                SUPPORTED_BROWSERS.join(", ")
            ))
        }
    }
    .map_err(|e| {
        format!(
            "Could not read the Cfx Portal session cookie from {browser}: {e}\n\n\
This usually means either:\n\
  - you're not logged in to https://portal.cfx.re in that browser, or\n\
  - the browser's cookie database is locked (fully close the browser and try again), or\n\
  - recent Chrome versions encrypt their cookies (app-bound encryption) in a way \
this tool can't read -- pass --browser firefox if you're logged in there, or use the \
manual cookie below, or\n\
  - you use a different browser -- pass --browser edge / --browser firefox / etc.\n\n\
Manual fallback (works everywhere, including headless Linux): open portal.cfx.re, \
open DevTools (F12) > Network, reload, click the `me` request \
(filter the list for `me` — it's GET portal-api.cfx.re/v1/me), copy the \
`Cookie` request header, then save it once with:\n\
      cfxportal login \"<paste here>\"\n\
After that every command reuses it automatically -- no browser or flags needed."
        )
    })?;

    // Only keep cookies that actually apply to the portal, in case the browser
    // has other cfx.re subdomain cookies (e.g. forum.cfx.re) that aren't needed.
    let relevant: Vec<_> = cookies
        .iter()
        .filter(|c| c.domain.contains("cfx.re"))
        .collect();

    if relevant.is_empty() {
        return Err(format!(
            "No cfx.re cookies found in {browser}. Log in to https://portal.cfx.re in that \
browser first, or paste the cookie with `cfxportal login \"<cookie>\"`."
        ));
    }

    Ok(relevant
        .iter()
        .map(|c| format!("{}={}", c.name, c.value))
        .collect::<Vec<_>>()
        .join("; "))
}

/// Parse a cookie header out of a file, which is either:
///   - a raw 'Cookie' header value ("name=value; name2=value2"), or
///   - a Netscape-format cookies.txt (as produced by browser export extensions),
///     in which case only cfx.re-domain cookies are kept.
///
/// This is meant for headless setups (e.g. a Linux server with no browser
/// installed) where cookie auto-extraction isn't possible: export
/// cookies.txt from a logged-in browser elsewhere, copy it over, and point
/// --cookie-file at it.
pub fn read_cookie_file(path: &std::path::Path) -> Result<String, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("Could not read cookie file '{}': {e}", path.display()))?;

    let netscape_cookies: Vec<String> = content
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let fields: Vec<&str> = l.split('\t').collect();
            let (domain, name, value) = (fields.first()?, fields.get(5)?, fields.get(6)?);
            domain.contains("cfx.re").then(|| format!("{name}={value}"))
        })
        .collect();

    if !netscape_cookies.is_empty() {
        return Ok(netscape_cookies.join("; "));
    }

    let raw = content.trim();
    if raw.is_empty() {
        return Err(format!("Cookie file '{}' is empty.", path.display()));
    }
    Ok(raw.to_string())
}

/// Build an authenticated blocking HTTP client for portal-api.cfx.re from an
/// already-resolved cookie header. Cookie resolution (browser extraction,
/// saved session, manual value) is the caller's job.
pub fn build_client(cookie_header: &str) -> Result<Client, String> {
    let mut headers = HeaderMap::new();
    headers.insert(
        COOKIE,
        HeaderValue::from_str(cookie_header).map_err(|e| format!("Invalid cookie value: {e}"))?,
    );
    headers.insert(
        USER_AGENT,
        HeaderValue::from_static("cfx-portal-asset-manager-rs/0.1 (+local tool)"),
    );
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));

    Client::builder()
        .default_headers(headers)
        .build()
        .map_err(|e| format!("Could not build HTTP client: {e}"))
}

/// Fetch the logged-in user's profile, raising a friendly error if not authenticated.
pub fn whoami(client: &Client) -> Result<Me, String> {
    let resp = client
        .get(ME_URL)
        .send()
        .map_err(|e| format!("Request to {ME_URL} failed: {e}"))?;

    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(format!(
            "Not logged in ({status} from {ME_URL}). Log in to https://portal.cfx.re in your \
browser and try again, check that --browser points at the browser you're actually logged \
in with, or -- if you saved a cookie earlier -- it may have expired; refresh it with \
`cfxportal login \"<new cookie>\"`."
        ));
    }
    let resp = resp
        .error_for_status()
        .map_err(|e| format!("Unexpected response from {ME_URL}: {e}"))?;

    resp.json::<Me>()
        .map_err(|e| format!("Could not parse response from {ME_URL}: {e}"))
}

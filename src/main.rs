//! Cfx Portal Asset Manager (Rust edition)
//!
//! A small local CLI for managing your assets on https://portal.cfx.re --
//! list everything you own and back it all up to disk -- using your
//! existing browser login session instead of any manual API key (the
//! portal doesn't expose one). Works on both Windows and Linux.

use cfxportal::{api, auth, download, session};

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::OnceLock;

use clap::{Parser, Subcommand};
use comfy_table::{Cell, Color, Table};
use serde::Serialize;

/// Set once from --json at startup; read anywhere via `json_mode()`.
static JSON_MODE: OnceLock<bool> = OnceLock::new();

fn json_mode() -> bool {
    *JSON_MODE.get().unwrap_or(&false)
}

/// Print a value as pretty JSON to stdout (used for --json success output).
fn print_json<T: Serialize>(value: &T) {
    match serde_json::to_string_pretty(value) {
        Ok(s) => println!("{s}"),
        Err(e) => eprintln!("Error: could not serialize output as JSON: {e}"),
    }
}

#[derive(Parser)]
#[command(
    name = "cfxportal",
    version,
    about = "Manage your Cfx Portal (portal.cfx.re) assets from the command line.",
    long_about = "Manage your Cfx Portal (portal.cfx.re) assets from the command line.\n\n\
By default this reads your existing login session straight out of Chrome, so make \
sure you're logged in to https://portal.cfx.re there first."
)]
struct Cli {
    /// Browser to pull the Cfx Portal session cookie from.
    #[arg(long, global = true, default_value = "chrome")]
    browser: String,

    /// Read the cookie from a file instead: either a raw 'Cookie' header, or a
    /// Netscape-format cookies.txt export. Useful on headless Linux where there's
    /// no browser to extract a session from directly.
    /// Can also be set via the CFXPORTAL_COOKIE_FILE env var.
    #[arg(long, global = true, env = "CFXPORTAL_COOKIE_FILE")]
    cookie_file: Option<PathBuf>,

    /// Read the cookie from standard input instead of a flag. Keeps the cookie
    /// out of shell history and the process list -- mainly for `login`, e.g.
    /// `printf '%s' "$COOKIE" | cfxportal login --cookie-stdin`.
    #[arg(long, global = true)]
    cookie_stdin: bool,

    /// Emit machine-readable JSON instead of human-formatted tables/text.
    /// On success, JSON goes to stdout; errors stay on stderr and the exit
    /// code is non-zero, so scripts can branch on the exit status.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Save your session for reuse, so later commands need no cookie argument.
    ///
    /// With no argument it extracts from your browser (like every other command)
    /// and caches the result. On a machine with no usable browser (headless
    /// Linux, or Chrome's encrypted cookie store), paste the cookie as the
    /// argument. Easiest grab: portal.cfx.re → DevTools → Network → click the
    /// `me` request (`GET /v1/me`) → copy the Cookie header, then:
    ///   cfxportal login "<paste the Cookie request header here>"
    Login {
        /// Raw `Cookie` request header from portal.cfx.re (quote it).
        #[arg(value_name = "COOKIE")]
        cookie: Option<String>,
    },
    /// Forget the saved session (deletes the cached cookie file).
    Logout,
    /// Show which Cfx Portal account is currently authenticated.
    Whoami,
    /// List all granted (purchased/received) assets.
    List {
        /// Filter by asset name.
        #[arg(long, default_value = "")]
        search: String,
    },
    /// List assets you've created/published yourself.
    Created {
        /// Filter by asset name.
        #[arg(long, default_value = "")]
        search: String,
    },
    /// Download a single asset, by grant ID or by (partial, case-insensitive) name.
    Download {
        query: String,
        /// Directory to save downloaded files into.
        #[arg(long, default_value = "./cfx-assets")]
        out: PathBuf,
    },
    /// Transfer a granted asset to another portal user (or cancel a pending transfer).
    /// This is the only command that modifies anything on the portal.
    Transfer {
        /// Grant ID or (partial, case-insensitive, unambiguous) asset name.
        asset: String,
        /// Recipient cfx.re username. Required unless --cancel is given.
        user: Option<String>,
        /// Cancel this asset's pending (not yet completed) transfer instead.
        #[arg(long)]
        cancel: bool,
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
    },
    /// Download every granted asset -- a full local backup.
    DownloadAll {
        /// Directory to save downloaded files into.
        #[arg(long, default_value = "./cfx-assets")]
        out: PathBuf,
        /// Attempt disabled assets too (by default they're skipped, since they can't be downloaded anyway).
        #[arg(long)]
        no_skip_disabled: bool,
    },
}

fn die(msg: &str) -> ExitCode {
    if json_mode() {
        let obj = serde_json::json!({ "ok": false, "error": msg });
        eprintln!("{}", serde_json::to_string(&obj).unwrap_or_else(|_| "{\"ok\":false}".to_string()));
    } else {
        eprintln!("Error: {msg}");
    }
    ExitCode::FAILURE
}

/// Where a resolved cookie came from, so we know how to describe it and
/// whether it's worth re-saving.
enum CookieSource {
    /// From `login <cookie>` / --cookie-file / stdin / a ./cookies.txt.
    Provided,
    /// Loaded from the previously saved session file.
    Saved,
    /// Freshly lifted from a logged-in browser.
    Browser,
}

/// Resolve a cookie in priority order:
///   1. an explicitly provided cookie (`login <cookie>` / --cookie-file / stdin / ./cookies.txt)
///   2. the saved session (only when `include_saved`)
///   3. auto-extraction from the browser
///
/// `login` passes `include_saved = false` so it always establishes a fresh
/// cookie rather than re-saving whatever is already cached.
fn resolve_cookie(
    cli: &Cli,
    include_saved: bool,
    positional: Option<String>,
) -> Result<(String, CookieSource), String> {
    if cli.cookie_stdin {
        return Ok((auth::read_cookie_stdin()?, CookieSource::Provided));
    }
    if let Some(c) = positional {
        return Ok((c, CookieSource::Provided));
    }

    let cookie_file = cli.cookie_file.clone().or_else(|| {
        let default = PathBuf::from("cookies.txt");
        default.is_file().then_some(default)
    });
    if let Some(path) = cookie_file {
        return Ok((auth::read_cookie_file(&path)?, CookieSource::Provided));
    }

    if include_saved
        && let Some(c) = session::load()
    {
        return Ok((c, CookieSource::Saved));
    }

    Ok((auth::extract_cookie_header(&cli.browser)?, CookieSource::Browser))
}

fn cmd_login(cli: &Cli, positional_cookie: Option<String>) -> ExitCode {
    let (cookie, source) = match resolve_cookie(cli, false, positional_cookie) {
        Ok(v) => v,
        Err(e) => return die(&e),
    };
    let client = match auth::build_client(&cookie) {
        Ok(c) => c,
        Err(e) => return die(&e),
    };
    // Validate before persisting so we never cache a dud cookie.
    let me = match auth::whoami(&client) {
        Ok(me) => me,
        Err(e) => return die(&e),
    };
    let path = match session::save(&cookie) {
        Ok(p) => p,
        Err(e) => return die(&e),
    };

    if json_mode() {
        print_json(&serde_json::json!({
            "ok": true,
            "authenticated": true,
            "username": me.username,
            "email": me.email,
            "session_path": path.display().to_string(),
        }));
        return ExitCode::SUCCESS;
    }

    let via = match source {
        CookieSource::Browser => format!(" (extracted from {})", cli.browser),
        CookieSource::Provided => " (from the cookie you provided)".to_string(),
        CookieSource::Saved => String::new(),
    };
    println!("Logged in as {} ({}){via}.", me.username, me.email);
    println!(
        "Session saved to {}.\nEvery command now reuses it automatically -- no cookie \
argument needed. Run `cfxportal logout` to forget it.",
        path.display()
    );
    ExitCode::SUCCESS
}

fn cmd_logout() -> ExitCode {
    match session::clear() {
        Ok(removed) => {
            if json_mode() {
                print_json(&serde_json::json!({
                    "ok": true,
                    "removed": removed.as_ref().map(|p| p.display().to_string()),
                }));
            } else if let Some(p) = removed {
                println!("Logged out -- removed saved session at {}.", p.display());
            } else {
                println!("No saved session to remove.");
            }
            ExitCode::SUCCESS
        }
        Err(e) => die(&e),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    JSON_MODE.set(cli.json).ok();

    match &cli.command {
        Commands::Login { cookie } => return cmd_login(&cli, cookie.clone()),
        Commands::Logout => return cmd_logout(),
        _ => {}
    }

    let (cookie, _source) = match resolve_cookie(&cli, true, None) {
        Ok(v) => v,
        Err(e) => return die(&e),
    };
    let client = match auth::build_client(&cookie) {
        Ok(c) => c,
        Err(e) => return die(&e),
    };
    let me = match auth::whoami(&client) {
        Ok(me) => me,
        Err(e) => return die(&e),
    };

    match cli.command {
        Commands::Login { .. } | Commands::Logout => unreachable!("handled above"),
        Commands::Whoami => {
            if json_mode() {
                print_json(&serde_json::json!({
                    "authenticated": true,
                    "id": me.id,
                    "username": me.username,
                    "email": me.email,
                }));
            } else {
                println!("Logged in as {} ({})", me.username, me.email);
            }
            ExitCode::SUCCESS
        }
        Commands::List { search } => cmd_list(&client, &search),
        Commands::Created { search } => cmd_created(&client, &search),
        Commands::Download { query, out } => cmd_download(&client, &query, &out),
        Commands::Transfer { asset, user, cancel, yes } => {
            cmd_transfer(&client, &asset, user.as_deref(), cancel, yes)
        }
        Commands::DownloadAll { out, no_skip_disabled } => {
            cmd_download_all(&client, &out, !no_skip_disabled)
        }
    }
}

fn date_only(s: &str) -> &str {
    &s[..s.len().min(10)]
}

fn cmd_list(client: &reqwest::blocking::Client, search: &str) -> ExitCode {
    let grants = match api::list_granted_assets(client, search) {
        Ok(g) => g,
        Err(e) => return die(&e),
    };

    if json_mode() {
        print_json(&grants);
        return ExitCode::SUCCESS;
    }

    let mut table = Table::new();
    table.set_header(vec!["Grant ID", "Asset", "Creator", "Received", "Updated", "Status"]);

    for g in &grants {
        let (status_text, color) = if g.asset.is_disabled {
            ("disabled", Color::Red)
        } else if g.updated_since_last_download {
            ("update available", Color::Yellow)
        } else {
            ("ok", Color::Green)
        };
        table.add_row(vec![
            Cell::new(g.grant_id),
            Cell::new(&g.asset.name),
            Cell::new(&g.asset.author),
            Cell::new(date_only(&g.received_at)),
            Cell::new(date_only(&g.updated_at)),
            Cell::new(status_text).fg(color),
        ]);
    }

    println!("{table}");
    println!("{} asset(s)", grants.len());
    ExitCode::SUCCESS
}

fn cmd_created(client: &reqwest::blocking::Client, search: &str) -> ExitCode {
    let items = match api::list_created_assets(client, search) {
        Ok(i) => i,
        Err(e) => return die(&e),
    };

    if json_mode() {
        print_json(&items);
        return ExitCode::SUCCESS;
    }

    if items.is_empty() {
        println!("No created assets found on this account.");
        return ExitCode::SUCCESS;
    }

    let mut table = Table::new();
    table.set_header(vec!["Asset ID", "Name", "State"]);

    for item in &items {
        let asset = item.get("asset").unwrap_or(item);
        let id = asset.get("id").and_then(|v| v.as_i64()).unwrap_or_default();
        let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("?");
        let state = asset.get("state").and_then(|v| v.as_str()).unwrap_or("?");
        table.add_row(vec![Cell::new(id), Cell::new(name), Cell::new(state)]);
    }

    println!("{table}");
    println!("{} asset(s)", items.len());
    ExitCode::SUCCESS
}

fn confirm(prompt: &str) -> bool {
    use std::io::Write;
    print!("{prompt} [y/N] ");
    std::io::stdout().flush().ok();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

fn cmd_transfer(
    client: &reqwest::blocking::Client,
    asset: &str,
    user: Option<&str>,
    cancel: bool,
    yes: bool,
) -> ExitCode {
    match (cancel, user) {
        (true, Some(_)) => return die("--cancel takes no recipient; drop the user argument."),
        (false, None) => return die("Missing recipient: cfxportal transfer <asset> <user>"),
        _ => {}
    }

    let grants = match api::list_granted_assets(client, "") {
        Ok(g) => g,
        Err(e) => return die(&e),
    };
    let grant = match api::resolve_unique_grant(&grants, asset) {
        Ok(g) => g,
        Err(e) => return die(&e),
    };

    if cancel {
        let Some(transfer) = &grant.grant_transfer else {
            return die(&format!("'{}' has no pending transfer to cancel.", grant.asset.name));
        };
        let prompt = format!(
            "Cancel the pending transfer of '{}' to '{}'?",
            grant.asset.name, transfer.to_username
        );
        if !yes && !confirm(&prompt) {
            println!("Aborted.");
            return ExitCode::SUCCESS;
        }
        return match api::cancel_transfer(client, transfer.id) {
            Ok(()) => {
                println!("Transfer of '{}' cancelled.", grant.asset.name);
                ExitCode::SUCCESS
            }
            Err(e) => die(&e),
        };
    }

    let user = user.unwrap();
    if !grant.transferable {
        return die(&format!("'{}' is not transferable.", grant.asset.name));
    }
    if let Some(transfer) = &grant.grant_transfer {
        return die(&format!(
            "'{}' already has a pending transfer to '{}'. Cancel it first with --cancel.",
            grant.asset.name, transfer.to_username
        ));
    }
    let prompt = format!(
        "Transfer '{}' (grant {}) to '{user}'? Once completed, transfers are irreversible.",
        grant.asset.name, grant.grant_id
    );
    if !yes && !confirm(&prompt) {
        println!("Aborted.");
        return ExitCode::SUCCESS;
    }
    match api::transfer_grant(client, grant.grant_id, user) {
        Ok(()) => {
            println!(
                "Transfer of '{}' to '{user}' initiated. The portal has emailed YOU a \
confirmation link -- the transfer only proceeds once you click it. Until then it stays \
pending; cancel any time with: cfxportal transfer \"{}\" --cancel",
                grant.asset.name, grant.asset.name
            );
            ExitCode::SUCCESS
        }
        Err(e) => die(&e),
    }
}

/// The outcome of trying to download one pack (build) of one asset. One
/// asset can yield several of these (e.g. separate GTA5 and RDR3 builds).
#[derive(Serialize)]
struct DownloadResult {
    asset: String,
    grant_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    game: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped: Option<String>,
}

impl DownloadResult {
    fn base(grant: &api::Grant, game: Option<String>) -> Self {
        DownloadResult {
            asset: grant.asset.name.clone(),
            grant_id: grant.grant_id,
            game,
            path: None,
            error: None,
            skipped: None,
        }
    }
}

fn download_grant(
    client: &reqwest::blocking::Client,
    grant: &api::Grant,
    out_dir: &std::path::Path,
) -> Vec<DownloadResult> {
    let human = !json_mode();
    let mut results = Vec::new();

    let version = match grant.primary_version() {
        Some(v) if !v.packs.is_empty() => v,
        _ => {
            if human {
                println!("No downloadable build for '{}', skipping.", grant.asset.name);
            }
            let mut r = DownloadResult::base(grant, None);
            r.skipped = Some("no downloadable build".to_string());
            results.push(r);
            return results;
        }
    };

    for pack in &version.packs {
        let game = (!pack.game.is_empty()).then(|| pack.game.clone());

        let url = match api::get_download_url(client, grant.grant_id, version.id, pack.id) {
            Ok(u) => u,
            Err(e) => {
                if human {
                    println!("Could not get a download link for '{}': {e}", grant.asset.name);
                }
                let mut r = DownloadResult::base(grant, game);
                r.error = Some(e);
                results.push(r);
                continue;
            }
        };

        let suffix = if pack.game.is_empty() {
            String::new()
        } else {
            format!("_{}", pack.game)
        };
        let fallback_name = format!("{}{}.zip", grant.asset.name, suffix);

        let mut r = DownloadResult::base(grant, game);
        match download::download_file(client, &url, out_dir, &fallback_name) {
            Ok(dest) => {
                if human {
                    println!("Saved {}", dest.display());
                }
                r.path = Some(dest.display().to_string());
            }
            Err(e) => {
                if human {
                    println!("Failed to save '{}': {e}", grant.asset.name);
                }
                r.error = Some(e);
            }
        }
        results.push(r);
    }
    results
}

fn cmd_download(client: &reqwest::blocking::Client, query: &str, out: &std::path::Path) -> ExitCode {
    let grants = match api::list_granted_assets(client, "") {
        Ok(g) => g,
        Err(e) => return die(&e),
    };

    let mut matches: Vec<&api::Grant> = Vec::new();
    if let Ok(id) = query.parse::<i64>()
        && let Some(g) = grants.iter().find(|g| g.grant_id == id) {
            matches.push(g);
        }
    if matches.is_empty() {
        let q = query.to_lowercase();
        matches = grants
            .iter()
            .filter(|g| g.asset.name.to_lowercase().contains(&q))
            .collect();
    }

    if matches.is_empty() {
        return die(&format!("No granted asset matches '{query}'."));
    }
    if matches.len() > 1 && !json_mode() {
        println!("{} assets match '{query}':", matches.len());
        for m in &matches {
            println!("  - {} (grant {})", m.asset.name, m.grant_id);
        }
    }

    let mut results = Vec::new();
    for grant in matches {
        results.extend(download_grant(client, grant, out));
    }
    if json_mode() {
        print_json(&serde_json::json!({ "results": results }));
    }
    ExitCode::SUCCESS
}

fn cmd_download_all(
    client: &reqwest::blocking::Client,
    out: &std::path::Path,
    skip_disabled: bool,
) -> ExitCode {
    let grants = match api::list_granted_assets(client, "") {
        Ok(g) => g,
        Err(e) => return die(&e),
    };
    if !json_mode() {
        println!("Found {} granted asset(s). Saving to {}.", grants.len(), out.display());
    }

    let mut results = Vec::new();
    let (mut ok, mut skipped) = (0u32, 0u32);
    for grant in &grants {
        if skip_disabled && grant.asset.is_disabled {
            if !json_mode() {
                println!("Skipping disabled asset: {}", grant.asset.name);
            }
            let mut r = DownloadResult::base(grant, None);
            r.skipped = Some("disabled".to_string());
            results.push(r);
            skipped += 1;
            continue;
        }
        results.extend(download_grant(client, grant, out));
        ok += 1;
    }

    if json_mode() {
        print_json(&serde_json::json!({
            "results": results,
            "processed": ok,
            "skipped": skipped,
            "out": out.display().to_string(),
        }));
    } else {
        println!("Done. {ok} processed, {skipped} skipped.");
    }
    ExitCode::SUCCESS
}

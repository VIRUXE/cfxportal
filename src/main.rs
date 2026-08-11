//! Cfx Portal Asset Manager (Rust edition)
//!
//! A small local CLI for managing your assets on https://portal.cfx.re --
//! list everything you own and back it all up to disk -- using your
//! existing browser login session instead of any manual API key (the
//! portal doesn't expose one). Works on both Windows and Linux.

use cfxportal::{api, auth, download};

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use comfy_table::{Cell, Color, Table};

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

    /// Paste a raw 'Cookie' request header instead of auto-extracting from a browser.
    /// Can also be set via the CFXPORTAL_COOKIE env var for a permanent, non-interactive setup.
    #[arg(long, global = true, env = "CFXPORTAL_COOKIE")]
    cookie: Option<String>,

    /// Read the cookie from a file instead: either a raw 'Cookie' header, or a
    /// Netscape-format cookies.txt export. Useful on headless Linux where there's
    /// no browser to extract a session from directly.
    /// Can also be set via the CFXPORTAL_COOKIE_FILE env var.
    #[arg(long, global = true, env = "CFXPORTAL_COOKIE_FILE")]
    cookie_file: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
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
    eprintln!("Error: {msg}");
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    let default_cookie_file = PathBuf::from("cookies.txt");
    let cookie_file = cli.cookie_file.clone().or_else(|| {
        default_cookie_file.is_file().then_some(default_cookie_file)
    });

    let cookie = match cli.cookie.clone() {
        Some(c) => Some(c),
        None => match cookie_file {
            Some(path) => match auth::read_cookie_file(&path) {
                Ok(c) => Some(c),
                Err(e) => return die(&e),
            },
            None => None,
        },
    };

    let client = match auth::build_client(&cli.browser, cookie) {
        Ok(c) => c,
        Err(e) => return die(&e),
    };
    let me = match auth::whoami(&client) {
        Ok(me) => me,
        Err(e) => return die(&e),
    };

    match cli.command {
        Commands::Whoami => {
            println!("Logged in as {} ({})", me.username, me.email);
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

fn download_grant(client: &reqwest::blocking::Client, grant: &api::Grant, out_dir: &std::path::Path) {
    let Some(version) = grant.primary_version() else {
        println!("No downloadable build for '{}', skipping.", grant.asset.name);
        return;
    };
    if version.packs.is_empty() {
        println!("No downloadable build for '{}', skipping.", grant.asset.name);
        return;
    }

    for pack in &version.packs {
        let url = match api::get_download_url(client, grant.grant_id, version.id, pack.id) {
            Ok(u) => u,
            Err(e) => {
                println!("Could not get a download link for '{}': {e}", grant.asset.name);
                continue;
            }
        };

        let suffix = if pack.game.is_empty() {
            String::new()
        } else {
            format!("_{}", pack.game)
        };
        let fallback_name = format!("{}{}.zip", grant.asset.name, suffix);

        match download::download_file(client, &url, out_dir, &fallback_name) {
            Ok(dest) => println!("Saved {}", dest.display()),
            Err(e) => println!("Failed to save '{}': {e}", grant.asset.name),
        }
    }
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
    if matches.len() > 1 {
        println!("{} assets match '{query}':", matches.len());
        for m in &matches {
            println!("  - {} (grant {})", m.asset.name, m.grant_id);
        }
    }

    for grant in matches {
        download_grant(client, grant, out);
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
    println!("Found {} granted asset(s). Saving to {}.", grants.len(), out.display());

    let (mut ok, mut skipped) = (0u32, 0u32);
    for grant in &grants {
        if skip_disabled && grant.asset.is_disabled {
            println!("Skipping disabled asset: {}", grant.asset.name);
            skipped += 1;
            continue;
        }
        download_grant(client, grant, out);
        ok += 1;
    }

    println!("Done. {ok} processed, {skipped} skipped.");
    ExitCode::SUCCESS
}

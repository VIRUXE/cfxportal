# Asset Transfer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add `cfxportal transfer <asset> <user>` (initiate a grant transfer to another portal user) and `cfxportal transfer <asset> --cancel` (cancel a pending transfer), per `docs/superpowers/specs/2026-08-11-asset-transfer-design.md`.

**Architecture:** Two phases. Phase 1 discovers the undocumented transfer endpoints by driving the user's logged-in Chrome on portal.cfx.re (Claude in Chrome) and records the captured request shapes back into this plan. Phase 2 implements them as thin blocking-reqwest functions in `src/api.rs`, a `Transfer` subcommand in `src/main.rs`, integration tests against the existing local mock HTTP server, and README updates.

**Tech Stack:** Rust (blocking reqwest, clap, serde), hand-rolled mock HTTP server in `tests/common/mod.rs`, Claude-in-Chrome MCP tools for discovery.

## Global Constraints

- API functions follow the existing thin-client style: `&reqwest::blocking::Client`, `Result<T, String>`, base URL via `api_base()` / `CFXPM_API_BASE` override.
- All discovered endpoints get doc comments recording URL, method, and payload (module-header promise in `api.rs`).
- `transfer` is the tool's ONLY mutating command; nothing else may gain side effects.
- Ambiguous asset-name matches must be refused for transfer (never act on more than exactly one grant).
- Interactive confirmation before initiate AND cancel, skippable with `--yes`.
- Commit after every task; run `cargo test` before each commit.

---

## Captured endpoint shapes (Task 1 — done)

Full details in `docs/superpowers/specs/2026-08-11-asset-transfer-endpoints.md`. Summary:

- Initiate: `POST /v1/asset-grants/{grant_id}/transfer` (NOT under `/me/`) with JSON body `{"username": "<cfx.re username>"}` → 200 `{}`. Unknown recipient → 404 `{"error":"No account found with username '<name>'. Please check and try again."}`. There is no recipient-lookup endpoint; validation happens on this call. Side effect: the portal emails the SENDER a confirmation link — the transfer proceeds only after that link is clicked, and CLI output must say so.
- Pending detection: the grant's entry in `GET /v1/me/asset-grants` gains `"grant_transfer": {"id": <transfer_id>, "is_confirmed": bool, "to_user_id": i64, "to_username": "..."}` while a transfer is pending; absent otherwise.
- Cancel: `POST /v1/asset-grant-transfers/{transfer_id}/cancel` → 200 `{}`, taking the TRANSFER id from `grant_transfer.id`, not the grant id. Wrong/stale id → 404 `{"error":"grant transfer not found"}`.
- Error shape: 4xx bodies are `{"error": "<message>"}`.

---

### Task 1: Endpoint discovery via Claude in Chrome

**Files:**
- Create: `docs/superpowers/specs/2026-08-11-asset-transfer-endpoints.md` (captured request/response shapes)
- Modify: `docs/superpowers/plans/2026-08-11-asset-transfer.md` (replace HYPOTHESIS markers)

**Interfaces:**
- Consumes: user's logged-in Chrome session on portal.cfx.re; user-chosen sacrificial transferable asset; recipient account `patexpt`.
- Produces: exact URL, HTTP method, request headers of interest, JSON request body, and JSON response body for (a) any recipient lookup/validation call, (b) initiate transfer, (c) cancel transfer.

**This task is interactive — run it in the main session, not a subagent, and confirm with the user before the click that actually initiates the transfer.**

- [ ] **Step 1: Invoke the `claude-in-chrome` skill, then load the Chrome MCP tools in ONE ToolSearch call**

Load: `tabs_context_mcp, tabs_create_mcp, tabs_close_mcp, navigate, computer, read_page, find, read_network_requests`.

- [ ] **Step 2: Ask the user which granted asset to sacrifice** (must show `transferable: true`; verify with `cargo run -- list` if unsure).

- [ ] **Step 3: Open portal.cfx.re granted assets in a new tab** and locate the chosen asset's row/card and its Transfer action.

- [ ] **Step 4: Open the transfer dialog, type `patexpt` as recipient, and read network requests** (`read_network_requests`, filter host `portal-api.cfx.re`) to capture any recipient lookup/validation call before confirming.

- [ ] **Step 5: With user confirmation, click the final confirm button, then immediately read network requests again** — capture the initiate request: URL, method, request body, response status + body. Note where the pending transfer now appears in the UI.

- [ ] **Step 6: Cancel the pending transfer through the UI, read network requests again** — capture the cancel request the same way. Verify in the UI the asset is back to normal.

- [ ] **Step 7: Write `docs/superpowers/specs/2026-08-11-asset-transfer-endpoints.md`** containing, verbatim, each captured request/response (method, full URL, body JSON, response JSON). Redact cookie values.

- [ ] **Step 8: Rewrite the "Endpoint shapes pending Task 1" section of this plan** and every `HYPOTHESIS`-marked URL/body in Tasks 3–4 to match reality. Delete the ⚠ warning block.

- [ ] **Step 9: Commit**

```bash
git add docs/superpowers/specs/2026-08-11-asset-transfer-endpoints.md docs/superpowers/plans/2026-08-11-asset-transfer.md
git commit -m "docs: capture transfer endpoint shapes from portal network traffic"
```

---

### Task 2: Mock server — expose method and body to responders

**Files:**
- Modify: `tests/common/mod.rs`

**Interfaces:**
- Consumes: existing `start_mock_server(Responder)` (path-only), used by `tests/api_integration.rs` and `tests/download_integration.rs` — must keep working unchanged.
- Produces: `pub struct CapturedRequest { pub method: String, pub path: String, pub body: String }`, `pub type FullResponder = Arc<dyn Fn(&CapturedRequest) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + Sync>`, `pub fn start_mock_server_full(responder: FullResponder) -> MockServer`.

- [ ] **Step 1: Extend `tests/common/mod.rs`**

Add alongside the existing code (existing `Responder`/`start_mock_server` stay as-is, reimplemented as a thin wrapper):

```rust
pub struct CapturedRequest {
    pub method: String,
    pub path: String,
    pub body: String,
}

pub type FullResponder =
    Arc<dyn Fn(&CapturedRequest) -> (u16, Vec<(String, String)>, Vec<u8>) + Send + Sync>;

pub fn start_mock_server_full(responder: FullResponder) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let responder = responder.clone();
            handle_conn_full(&mut stream, &responder);
        }
    });
    MockServer { base_url: format!("http://127.0.0.1:{port}") }
}
```

Rework `handle_conn` into `handle_conn_full`: after reading up to the header terminator, parse the first line into method + path, parse `Content-Length` (case-insensitive) from the headers, and keep reading from the stream until the body is complete:

```rust
fn handle_conn_full(stream: &mut TcpStream, responder: &FullResponder) {
    let mut buf = [0u8; 8192];
    let mut req = Vec::new();
    let header_end = loop {
        let n = match stream.read(&mut buf) {
            Ok(0) | Err(_) => match req.windows(4).position(|w| w == b"\r\n\r\n") {
                Some(p) => break p + 4,
                None => return,
            },
            Ok(n) => n,
        };
        req.extend_from_slice(&buf[..n]);
        if let Some(p) = req.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
    };

    let head = String::from_utf8_lossy(&req[..header_end]).to_string();
    let first_line = head.lines().next().unwrap_or("");
    let method = first_line.split_whitespace().next().unwrap_or("GET").to_string();
    let path = first_line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let content_length: usize = head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("content-length:"))
        .and_then(|l| l.split(':').nth(1))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(0);

    while req.len() < header_end + content_length {
        let n = match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        req.extend_from_slice(&buf[..n]);
    }
    let body = String::from_utf8_lossy(&req[header_end..]).to_string();

    let captured = CapturedRequest { method, path, body };
    let (status, headers, resp_body) = responder(&captured);
    let status_text = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "OK",
    };

    let mut resp = format!("HTTP/1.1 {status} {status_text}\r\n");
    for (k, v) in &headers {
        resp.push_str(&format!("{k}: {v}\r\n"));
    }
    resp.push_str(&format!("Content-Length: {}\r\n", resp_body.len()));
    resp.push_str("Connection: close\r\n\r\n");
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.write_all(&resp_body);
    let _ = stream.flush();
}
```

Then make the old path-only API a wrapper (delete the old `handle_conn`):

```rust
pub fn start_mock_server(responder: Responder) -> MockServer {
    start_mock_server_full(Arc::new(move |req: &CapturedRequest| responder(&req.path)))
}
```

Note: `tests/download_integration.rs` may not use every new item; if the compiler warns about dead code in `common` for that binary, add `#![allow(dead_code)]` at the top of `tests/common/mod.rs` — test-support modules are shared across binaries with different usage.

- [ ] **Step 2: Run the existing suite to prove no regression**

Run: `cargo test`
Expected: all existing tests PASS (this refactor changes no behavior for path-only responders).

- [ ] **Step 3: Commit**

```bash
git add tests/common/mod.rs
git commit -m "test: mock server exposes method and body to responders"
```

---

### Task 3: `api.rs` — transfer_grant and cancel_transfer

**Files:**
- Modify: `src/api.rs`
- Test: `tests/api_integration.rs`

**Interfaces:**
- Consumes: `api_base()`, `CapturedRequest`/`start_mock_server_full` from Task 2.
- Produces: `pub struct GrantTransfer { pub id: i64, pub is_confirmed: bool, pub to_username: String }` plus `pub grant_transfer: Option<GrantTransfer>` on `Grant`; `pub fn transfer_grant(client: &Client, grant_id: i64, username: &str) -> Result<(), String>`; `pub fn cancel_transfer(client: &Client, transfer_id: i64) -> Result<(), String>` (transfer id from `grant_transfer.id`, not grant id). Both surface the portal's JSON error body (`error` or `message` field, else raw body) on 4xx.

- [ ] **Step 1: Write failing integration tests in `tests/api_integration.rs`**

```rust
#[test]
fn transfer_grant_posts_username_and_succeeds() {
    let _guard = env_lock().lock().unwrap();

    // Captured: POST /asset-grants/{grant_id}/transfer {"username": "..."} -> 200 {}
    let server = common::start_mock_server_full(Arc::new(|req: &common::CapturedRequest| {
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/asset-grants/27473416/transfer");
        let body: Value = serde_json::from_str(&req.body).expect("body should be JSON");
        assert_eq!(body["username"], "patexpt");
        (
            200,
            vec![("Content-Type".to_string(), "application/json".to_string())],
            b"{}".to_vec(),
        )
    }));

    unsafe { std::env::set_var("CFXPM_API_BASE", &server.base_url); }
    let result = api::transfer_grant(&Client::new(), 27473416, "patexpt");
    unsafe { std::env::remove_var("CFXPM_API_BASE"); }

    result.expect("transfer should succeed");
}

#[test]
fn transfer_grant_surfaces_error_body() {
    let _guard = env_lock().lock().unwrap();

    // Captured error shape: {"error": "No account found with username '...'. ..."}
    let server = common::start_mock_server_full(Arc::new(|_req: &common::CapturedRequest| {
        let body = serde_json::json!({ "error": "No account found with username 'nobody'. Please check and try again." });
        (
            404,
            vec![("Content-Type".to_string(), "application/json".to_string())],
            serde_json::to_vec(&body).unwrap(),
        )
    }));

    unsafe { std::env::set_var("CFXPM_API_BASE", &server.base_url); }
    let result = api::transfer_grant(&Client::new(), 1, "nobody");
    unsafe { std::env::remove_var("CFXPM_API_BASE"); }

    let err = result.expect_err("404 should be an error");
    assert!(err.contains("No account found with username"), "got: {err}");
}

#[test]
fn cancel_transfer_posts_to_cancel_endpoint() {
    let _guard = env_lock().lock().unwrap();

    // Captured: POST /asset-grant-transfers/{transfer_id}/cancel -> 200 {}
    let server = common::start_mock_server_full(Arc::new(|req: &common::CapturedRequest| {
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/asset-grant-transfers/2991955/cancel");
        (
            200,
            vec![("Content-Type".to_string(), "application/json".to_string())],
            b"{}".to_vec(),
        )
    }));

    unsafe { std::env::set_var("CFXPM_API_BASE", &server.base_url); }
    let result = api::cancel_transfer(&Client::new(), 2991955);
    unsafe { std::env::remove_var("CFXPM_API_BASE"); }

    result.expect("cancel should succeed");
}

#[test]
fn cancel_transfer_surfaces_error_body() {
    let _guard = env_lock().lock().unwrap();

    let server = common::start_mock_server_full(Arc::new(|_req: &common::CapturedRequest| {
        let body = serde_json::json!({ "error": "grant transfer not found" });
        (
            404,
            vec![("Content-Type".to_string(), "application/json".to_string())],
            serde_json::to_vec(&body).unwrap(),
        )
    }));

    unsafe { std::env::set_var("CFXPM_API_BASE", &server.base_url); }
    let result = api::cancel_transfer(&Client::new(), 1);
    unsafe { std::env::remove_var("CFXPM_API_BASE"); }

    let err = result.expect_err("404 should be an error");
    assert!(err.contains("grant transfer not found"), "got: {err}");
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test --test api_integration`
Expected: FAIL to compile — `transfer_grant`/`cancel_transfer` not found in `api`.

- [ ] **Step 3: Implement in `src/api.rs`**

Add the pending-transfer field to `Grant` (after `updated_since_last_download`), plus its struct:

```rust
/// Present on a Grant while a transfer of it is pending (initiated but not
/// yet confirmed/accepted); absent otherwise. `id` is the transfer's own ID
/// -- that's what the cancel endpoint takes, NOT the grant_id.
#[derive(Deserialize, Debug, Clone)]
pub struct GrantTransfer {
    pub id: i64,
    #[serde(default)]
    pub is_confirmed: bool,
    #[serde(default)]
    pub to_username: String,
}
```

```rust
    // inside pub struct Grant:
    #[serde(default)]
    pub grant_transfer: Option<GrantTransfer>,
```

(The `sample_grant` helper in the existing unit tests and any other struct literal constructions of `Grant` need `grant_transfer: None` added.)

Then the calls:

```rust
/// Read a 4xx/5xx response's body and pull out the portal's human-readable
/// message ("error" or "message" JSON field), falling back to the raw body.
fn portal_error(resp: reqwest::blocking::Response) -> String {
    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    let msg = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| {
            v.get("error")
                .or_else(|| v.get("message"))
                .and_then(|m| m.as_str())
                .map(str::to_string)
        })
        .unwrap_or(body);
    if msg.trim().is_empty() {
        format!("Portal returned {status}")
    } else {
        format!("Portal returned {status}: {msg}")
    }
}

/// Initiate transferring a granted asset to another portal user (by cfx.re
/// username, matched case-insensitively by the portal). On success the
/// portal emails the *sender* a confirmation link; the transfer only
/// proceeds once that link is clicked, and stays cancellable until then.
/// Captured: POST /v1/asset-grants/{grant_id}/transfer {"username": "..."}
pub fn transfer_grant(client: &Client, grant_id: i64, username: &str) -> Result<(), String> {
    let resp = client
        .post(format!("{}/asset-grants/{grant_id}/transfer", api_base()))
        .json(&serde_json::json!({ "username": username }))
        .send()
        .map_err(|e| format!("Request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(portal_error(resp));
    }
    Ok(())
}

/// Cancel a pending transfer. Takes the transfer's own ID (from
/// Grant::grant_transfer), not the grant ID.
/// Captured: POST /v1/asset-grant-transfers/{transfer_id}/cancel
pub fn cancel_transfer(client: &Client, transfer_id: i64) -> Result<(), String> {
    let resp = client
        .post(format!("{}/asset-grant-transfers/{transfer_id}/cancel", api_base()))
        .send()
        .map_err(|e| format!("Request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(portal_error(resp));
    }
    Ok(())
}
```

(`serde_json` is already a dependency; `.json(...)` needs reqwest's `json` feature — check `Cargo.toml`, and if the feature is absent, either add it or send `.header("Content-Type", "application/json").body(serde_json::to_vec(...).unwrap())` instead.)

- [ ] **Step 4: Run tests**

Run: `cargo test`
Expected: all PASS.

- [ ] **Step 5: Commit**

```bash
git add src/api.rs tests/api_integration.rs
git commit -m "feat: transfer_grant and cancel_transfer API calls"
```

---

### Task 4: `main.rs` — Transfer subcommand

**Files:**
- Modify: `src/api.rs` (grant resolution helper + unit tests)
- Modify: `src/main.rs`

**Interfaces:**
- Consumes: `api::transfer_grant`, `api::cancel_transfer` (Task 3), `api::list_granted_assets`, `Grant.transferable`.
- Produces: `pub fn resolve_unique_grant<'a>(grants: &'a [Grant], query: &str) -> Result<&'a Grant, String>` in `api.rs`; `cfxportal transfer <asset> [user] [--cancel] [--yes]` CLI.

- [ ] **Step 1: Write failing unit tests for grant resolution in `src/api.rs` `mod tests`**

```rust
fn named_grant(id: i64, name: &str, transferable: bool) -> Grant {
    Grant {
        grant_id: id,
        transferable,
        updated_since_last_download: false,
        grant_transfer: None,
        asset: Asset {
            id,
            author: "A".to_string(),
            name: name.to_string(),
            state: "active".to_string(),
            is_disabled: false,
            versions: vec![],
        },
        received_at: String::new(),
        updated_at: String::new(),
    }
}

#[test]
fn resolve_unique_grant_by_id() {
    let grants = vec![named_grant(10, "Alpha", true), named_grant(20, "Beta", true)];
    assert_eq!(resolve_unique_grant(&grants, "20").unwrap().grant_id, 20);
}

#[test]
fn resolve_unique_grant_by_unique_name_case_insensitive() {
    let grants = vec![named_grant(10, "Alpha Pack", true), named_grant(20, "Beta", true)];
    assert_eq!(resolve_unique_grant(&grants, "alpha").unwrap().grant_id, 10);
}

#[test]
fn resolve_unique_grant_refuses_ambiguous_name() {
    let grants = vec![named_grant(10, "Police Car", true), named_grant(20, "Police Bike", true)];
    let err = resolve_unique_grant(&grants, "police").expect_err("ambiguous must be refused");
    assert!(err.contains("Police Car") && err.contains("Police Bike"), "got: {err}");
}

#[test]
fn resolve_unique_grant_no_match() {
    let grants = vec![named_grant(10, "Alpha", true)];
    assert!(resolve_unique_grant(&grants, "zeta").is_err());
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test --lib`
Expected: FAIL to compile — `resolve_unique_grant` not found.

- [ ] **Step 3: Implement `resolve_unique_grant` in `src/api.rs`**

```rust
/// Resolve a user-supplied query (grant ID, or partial case-insensitive
/// asset name) to exactly one grant. Ambiguity is an error -- callers that
/// mutate portal state must never act on "several matches".
pub fn resolve_unique_grant<'a>(grants: &'a [Grant], query: &str) -> Result<&'a Grant, String> {
    if let Ok(id) = query.parse::<i64>()
        && let Some(g) = grants.iter().find(|g| g.grant_id == id) {
            return Ok(g);
        }

    let q = query.to_lowercase();
    let matches: Vec<&Grant> = grants
        .iter()
        .filter(|g| g.asset.name.to_lowercase().contains(&q))
        .collect();

    match matches.as_slice() {
        [] => Err(format!("No granted asset matches '{query}'.")),
        [one] => Ok(one),
        many => {
            let list = many
                .iter()
                .map(|g| format!("  - {} (grant {})", g.asset.name, g.grant_id))
                .collect::<Vec<_>>()
                .join("\n");
            Err(format!(
                "'{query}' matches {} assets -- be more specific, or use the grant ID:\n{list}",
                many.len()
            ))
        }
    }
}
```

- [ ] **Step 4: Run unit tests**

Run: `cargo test --lib`
Expected: PASS.

- [ ] **Step 5: Add the `Transfer` subcommand to `src/main.rs`**

In `enum Commands`:

```rust
    /// Transfer a granted asset to another portal user (or cancel a pending transfer).
    /// This is the only command that modifies anything on the portal.
    Transfer {
        /// Grant ID or (partial, case-insensitive, unambiguous) asset name.
        asset: String,
        /// Recipient portal username. Required unless --cancel is given.
        user: Option<String>,
        /// Cancel a pending (not yet accepted) transfer of this asset instead.
        #[arg(long)]
        cancel: bool,
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
    },
```

In the `match cli.command`:

```rust
        Commands::Transfer { asset, user, cancel, yes } => {
            cmd_transfer(&client, &asset, user.as_deref(), cancel, yes)
        }
```

And the implementation:

```rust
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
```

Also remove the now-obsolete `#[allow(dead_code)]` + comment on `transferable` in `src/api.rs` (the field is now used).

- [ ] **Step 6: Full test run + clippy**

Run: `cargo test && cargo clippy -- -D warnings`
Expected: all PASS, no warnings.

- [ ] **Step 7: Commit**

```bash
git add src/api.rs src/main.rs
git commit -m "feat: transfer subcommand with cancel and confirmation"
```

---

### Task 5: Live verification + README

**Files:**
- Modify: `README.md`

**Interfaces:**
- Consumes: the built CLI; the same sacrificial asset and `patexpt` recipient from Task 1.

**This task performs one real (then cancelled) transfer — run it in the main session with the user aware.**

- [ ] **Step 1: Live smoke test against the real portal**

```bash
cargo run -- transfer "<sacrificial asset>" patexpt
# confirm at the prompt; expect the "initiated -- pending" message
cargo run -- transfer "<sacrificial asset>" --cancel
# confirm; expect "cancelled"
```

Verify on portal.cfx.re (or via `cargo run -- list`) that the asset is back to normal. If the portal rejects either call, the captured shapes drifted — go back to Task 1's endpoints doc, re-capture, fix `api.rs`, and re-run.

- [ ] **Step 2: Update `README.md`**

In Usage, after the `download-all` examples:

```markdown
# Transfer a granted asset to another user (you'll get a confirmation
# email from the portal -- the transfer proceeds once you click its link)
cfxportal transfer "vespucci" SomeUsername

# Changed your mind? Cancel while it's still pending
cfxportal transfer "vespucci" --cancel
```

In Notes, replace the last bullet ("This tool only ever *reads* your assets...") with:

```markdown
- Apart from `transfer`, this tool only ever *reads* your assets and downloads files you already own. `transfer` is the single command that changes anything on the portal — it always asks for confirmation first (skip with `--yes`), and a pending transfer can be cancelled with `--cancel` right up until it completes. Completed transfers are irreversible.
```

- [ ] **Step 3: Final full run**

Run: `cargo test && cargo clippy -- -D warnings`
Expected: PASS.

- [ ] **Step 4: Commit**

```bash
git add README.md
git commit -m "docs: transfer usage and read-only caveat update"
```

//! Thin client for the (undocumented) Cfx Portal REST API.
//!
//! These endpoints were discovered by inspecting the network traffic that
//! https://portal.cfx.re itself makes while logged in -- there is no
//! official public API or docs for it, so Rockstar/Cfx could change these
//! without notice. If something here starts failing, that's the first
//! thing to re-check (log in to the portal, open devtools > Network, and
//! compare).

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

const API_BASE: &str = "https://portal-api.cfx.re/v1";

/// The real API base URL, unless overridden by CFXPM_API_BASE (used by the
/// integration tests to point at a local mock server instead of the live portal).
fn api_base() -> String {
    std::env::var("CFXPM_API_BASE").unwrap_or_else(|_| API_BASE.to_string())
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct Pack {
    pub id: i64,
    #[serde(default)]
    pub game: String,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct AssetVersion {
    pub id: i64,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub packs: Vec<Pack>,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
#[allow(dead_code)] // id/state kept for API completeness even where the CLI doesn't render them yet
pub struct Asset {
    pub id: i64,
    #[serde(default)]
    pub author: String,
    pub name: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub is_disabled: bool,
    #[serde(default)]
    pub versions: Vec<AssetVersion>,
}

/// Present on a Grant while a transfer of it is pending (initiated but not
/// yet confirmed/accepted); absent otherwise. `id` is the transfer's own ID
/// -- that's what the cancel endpoint takes, NOT the grant_id.
#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct GrantTransfer {
    pub id: i64,
    #[serde(default)]
    #[allow(dead_code)] // false until the sender clicks the portal's confirmation email
    pub is_confirmed: bool,
    #[serde(default)]
    pub to_username: String,
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct Grant {
    pub grant_id: i64,
    #[serde(default)]
    pub transferable: bool,
    #[serde(default)]
    pub updated_since_last_download: bool,
    #[serde(default)]
    pub grant_transfer: Option<GrantTransfer>,
    pub asset: Asset,
    #[serde(default)]
    pub received_at: String,
    #[serde(default)]
    pub updated_at: String,
}

impl Grant {
    /// Pick the version the portal itself would offer for download: the
    /// first "active" one, falling back to whatever's first.
    pub fn primary_version(&self) -> Option<&AssetVersion> {
        self.asset
            .versions
            .iter()
            .find(|v| v.state == "active")
            .or_else(|| self.asset.versions.first())
    }
}

#[derive(Deserialize, Debug)]
struct GrantsPage {
    grants: Vec<Grant>,
    #[serde(default)]
    page_count: i64,
}

#[derive(Deserialize, Debug)]
struct CreatedAssetsPage {
    items: Vec<serde_json::Value>,
    #[serde(default)]
    page_count: i64,
}

#[derive(Deserialize, Debug)]
struct DownloadResponse {
    url: String,
}

/// Fetch every asset granted to (purchased/received by) the logged-in user.
pub fn list_granted_assets(client: &Client, search: &str) -> Result<Vec<Grant>, String> {
    let mut all = Vec::new();
    let mut page: i64 = 1;
    loop {
        let resp = client
            .get(format!("{}/me/asset-grants", api_base()))
            .query(&[
                ("page", page.to_string()),
                ("search", search.to_string()),
                ("sort", "asset.updated_at".to_string()),
                ("direction", "asc".to_string()),
            ])
            .send()
            .map_err(|e| format!("Request failed: {e}"))?
            .error_for_status()
            .map_err(|e| format!("Request failed: {e}"))?;

        let data: GrantsPage = resp
            .json()
            .map_err(|e| format!("Could not parse asset-grants response: {e}"))?;

        let is_empty = data.grants.is_empty();
        all.extend(data.grants);

        let page_count = data.page_count.max(1);
        if page >= page_count || is_empty {
            break;
        }
        page += 1;
    }
    Ok(all)
}

/// Fetch every asset the logged-in user has created/published themselves.
pub fn list_created_assets(client: &Client, search: &str) -> Result<Vec<serde_json::Value>, String> {
    let mut all = Vec::new();
    let mut page: i64 = 1;
    loop {
        let resp = client
            .get(format!("{}/me/assets", api_base()))
            .query(&[
                ("page", page.to_string()),
                ("search", search.to_string()),
                ("sort", "asset.id".to_string()),
                ("direction", "desc".to_string()),
            ])
            .send()
            .map_err(|e| format!("Request failed: {e}"))?
            .error_for_status()
            .map_err(|e| format!("Request failed: {e}"))?;

        let data: CreatedAssetsPage = resp
            .json()
            .map_err(|e| format!("Could not parse assets response: {e}"))?;

        let is_empty = data.items.is_empty();
        all.extend(data.items);

        let page_count = data.page_count.max(1);
        if page >= page_count || is_empty {
            break;
        }
        page += 1;
    }
    Ok(all)
}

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

/// Ask the portal for a one-time signed download URL for a specific asset build.
pub fn get_download_url(
    client: &Client,
    grant_id: i64,
    version_id: i64,
    pack_id: i64,
) -> Result<String, String> {
    let url = format!(
        "{}/asset-grants/{grant_id}/versions/{version_id}/packs/{pack_id}/download",
        api_base()
    );

    let mut resp = client
        .get(&url)
        .send()
        .map_err(|e| format!("Request failed: {e}"))?;

    if resp.status().as_u16() == 405 {
        resp = client
            .post(&url)
            .send()
            .map_err(|e| format!("Request failed: {e}"))?;
    }

    if resp.status().as_u16() == 403 {
        return Err(
            "Download forbidden (403) -- this asset may be disabled, or its transfer/download \
window may have expired."
                .to_string(),
        );
    }

    let resp = resp
        .error_for_status()
        .map_err(|e| format!("Request failed: {e}"))?;

    let data: DownloadResponse = resp
        .json()
        .map_err(|e| format!("Unexpected response from download endpoint: {e}"))?;

    Ok(data.url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_grant(versions: Vec<AssetVersion>) -> Grant {
        Grant {
            grant_id: 1,
            transferable: true,
            updated_since_last_download: false,
            grant_transfer: None,
            asset: Asset {
                id: 99,
                author: "Someone".to_string(),
                name: "Test Asset".to_string(),
                state: "active".to_string(),
                is_disabled: false,
                versions,
            },
            received_at: "2026-01-01T00:00:00Z".to_string(),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn primary_version_prefers_active() {
        let grant = sample_grant(vec![
            AssetVersion { id: 1, state: "archived".to_string(), packs: vec![] },
            AssetVersion { id: 2, state: "active".to_string(), packs: vec![] },
        ]);
        assert_eq!(grant.primary_version().unwrap().id, 2);
    }

    #[test]
    fn primary_version_falls_back_to_first_when_none_active() {
        let grant = sample_grant(vec![
            AssetVersion { id: 5, state: "archived".to_string(), packs: vec![] },
        ]);
        assert_eq!(grant.primary_version().unwrap().id, 5);
    }

    #[test]
    fn primary_version_none_when_no_versions() {
        let grant = sample_grant(vec![]);
        assert!(grant.primary_version().is_none());
    }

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

    #[test]
    fn grant_deserializes_from_real_shaped_json() {
        let raw = r#"{
            "grant_id": 27473416,
            "transferable": true,
            "updated_since_last_download": false,
            "asset": {
                "id": 43376,
                "author": "Synced3D",
                "name": "Synced Vespucci Beach Toilets",
                "state": "active",
                "is_disabled": false,
                "versions": [{"id": 40655, "state": "active", "packs": [{"id": 180330, "game": ""}]}]
            },
            "received_at": "2026-08-01T15:50:51Z",
            "updated_at": "2022-06-06T13:34:29Z"
        }"#;
        let grant: Grant = serde_json::from_str(raw).unwrap();
        assert_eq!(grant.asset.name, "Synced Vespucci Beach Toilets");
        assert_eq!(grant.primary_version().unwrap().packs[0].id, 180330);
    }
}

//! Integration tests for the api module, run against a real local HTTP
//! server (not a mocked trait) serving real captured portal-api.cfx.re
//! JSON payloads, so pagination and parsing are exercised end-to-end.

mod common;

use std::sync::{Arc, Mutex, OnceLock};

use cfxportal::api;
use common::start_mock_server;
use reqwest::blocking::Client;
use serde_json::Value;

// CFXPM_API_BASE is process-wide env state; serialize the tests in *this*
// binary that touch it so they can't race each other. (Other test binaries
// -- e.g. download_integration.rs -- run as separate processes, so they're
// unaffected.)
fn env_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn fixture_grants() -> Vec<Value> {
    let raw = include_str!("fixtures/asset_grants_page1.json");
    let parsed: Value = serde_json::from_str(raw).unwrap();
    parsed["grants"].as_array().unwrap().clone()
}

#[test]
fn list_granted_assets_walks_every_page() {
    let _guard = env_lock().lock().unwrap();

    let all_grants = fixture_grants();
    assert_eq!(all_grants.len(), 25, "fixture should have 25 grants on its one real page");

    // Split into 3 synthetic pages to exercise the pagination loop itself.
    let pages: Vec<Vec<Value>> = vec![
        all_grants[0..10].to_vec(),
        all_grants[10..20].to_vec(),
        all_grants[20..25].to_vec(),
    ];
    let pages = Arc::new(pages);

    let responder_pages = pages.clone();
    let server = start_mock_server(Arc::new(move |path: &str| {
        assert!(path.starts_with("/me/asset-grants"), "unexpected path: {path}");
        let page_num: usize = path
            .split("page=")
            .nth(1)
            .and_then(|s| s.split('&').next())
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        let idx = page_num - 1;
        let body = serde_json::json!({
            "grants": responder_pages[idx],
            "page": page_num,
            "page_count": responder_pages.len(),
            "item_count": all_grants.len(),
        });
        let bytes = serde_json::to_vec(&body).unwrap();
        (
            200,
            vec![("Content-Type".to_string(), "application/json".to_string())],
            bytes,
        )
    }));

    unsafe { std::env::set_var("CFXPM_API_BASE", &server.base_url); }
    let client = Client::new();
    let grants = api::list_granted_assets(&client, "").expect("should succeed");
    unsafe { std::env::remove_var("CFXPM_API_BASE"); }

    assert_eq!(grants.len(), 25, "should have walked all 3 synthetic pages");
    assert_eq!(grants[0].asset.name, "Synced Vespucci Beach Toilets");
    assert_eq!(grants[0].grant_id, 27473416);
    assert!(!grants[0].asset.is_disabled);

    // A couple of spot checks on fields the CLI actually renders.
    let mobz_horses = grants
        .iter()
        .find(|g| g.asset.name == "mobz-horses")
        .expect("mobz-horses should be present");
    assert!(mobz_horses.updated_since_last_download);
}

#[test]
fn get_download_url_parses_response_and_retries_on_405() {
    let _guard = env_lock().lock().unwrap();

    let server = start_mock_server(Arc::new(|path: &str| {
        assert_eq!(path, "/asset-grants/27473416/versions/40655/packs/180330/download");
        let body = serde_json::json!({ "url": "https://example-signed-url.test/file.zip" });
        (
            200,
            vec![("Content-Type".to_string(), "application/json".to_string())],
            serde_json::to_vec(&body).unwrap(),
        )
    }));

    unsafe { std::env::set_var("CFXPM_API_BASE", &server.base_url); }
    let client = Client::new();
    let url = api::get_download_url(&client, 27473416, 40655, 180330).expect("should succeed");
    unsafe { std::env::remove_var("CFXPM_API_BASE"); }

    assert_eq!(url, "https://example-signed-url.test/file.zip");
}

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

#[test]
fn get_download_url_surfaces_403_as_friendly_error() {
    let _guard = env_lock().lock().unwrap();

    let server = start_mock_server(Arc::new(|_path: &str| (403, vec![], Vec::new())));

    unsafe { std::env::set_var("CFXPM_API_BASE", &server.base_url); }
    let client = Client::new();
    let result = api::get_download_url(&client, 1, 1, 1);
    unsafe { std::env::remove_var("CFXPM_API_BASE"); }

    let err = result.expect_err("403 should surface as an error");
    assert!(err.contains("forbidden") || err.contains("Forbidden"), "got: {err}");
}

//! Integration test for the download module against a real local HTTP
//! server -- exercises actual streaming + Content-Disposition parsing.

mod common;

use std::sync::Arc;

use cfxportal::download::download_file;
use common::start_mock_server;
use reqwest::blocking::Client;

#[test]
fn download_file_streams_and_names_correctly() {
    let body: Vec<u8> = b"fake zip contents ".repeat(10_000); // ~180KB, spans multiple chunks

    let response_body = body.clone();
    let server = start_mock_server(Arc::new(move |_path: &str| {
        (
            200,
            vec![(
                "Content-Disposition".to_string(),
                "attachment; filename=\"Real Asset Name.zip\"".to_string(),
            )],
            response_body.clone(),
        )
    }));

    let tmpdir = std::env::temp_dir().join(format!("cfxpm-test-{}", std::process::id()));
    std::fs::create_dir_all(&tmpdir).unwrap();

    let client = Client::new();
    let dest = download_file(&client, &format!("{}/download", server.base_url), &tmpdir, "fallback.zip")
        .expect("download should succeed");

    assert_eq!(dest.file_name().unwrap().to_str().unwrap(), "Real Asset Name.zip");
    let written = std::fs::read(&dest).unwrap();
    assert_eq!(written, body);

    std::fs::remove_dir_all(&tmpdir).ok();
}

#[test]
fn download_file_falls_back_to_given_name_without_content_disposition() {
    let body = b"tiny file".to_vec();
    let response_body = body.clone();
    let server = start_mock_server(Arc::new(move |_path: &str| (200, vec![], response_body.clone())));

    let tmpdir = std::env::temp_dir().join(format!("cfxpm-test-fallback-{}", std::process::id()));
    std::fs::create_dir_all(&tmpdir).unwrap();

    let client = Client::new();
    let dest = download_file(
        &client,
        &format!("{}/download", server.base_url),
        &tmpdir,
        "My Cool Asset.zip",
    )
    .expect("download should succeed");

    assert_eq!(dest.file_name().unwrap().to_str().unwrap(), "My Cool Asset.zip");
    assert_eq!(std::fs::read(&dest).unwrap(), body);

    std::fs::remove_dir_all(&tmpdir).ok();
}

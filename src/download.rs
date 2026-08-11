//! File-download helpers.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use indicatif::{ProgressBar, ProgressStyle};
use reqwest::blocking::Client;
use reqwest::header::CONTENT_DISPOSITION;

const CHUNK: usize = 256 * 1024;

fn safe_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c })
        .collect();
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() {
        "asset".to_string()
    } else {
        cleaned
    }
}

fn filename_from_headers(headers: &reqwest::header::HeaderMap, fallback: &str) -> String {
    if let Some(cd) = headers.get(CONTENT_DISPOSITION)
        && let Ok(s) = cd.to_str() {
            for part in s.split(';') {
                let part = part.trim();
                if let Some(rest) = part.strip_prefix("filename=") {
                    return rest.trim_matches('"').to_string();
                }
                if let Some(rest) = part.strip_prefix("filename*=UTF-8''") {
                    return rest.trim_matches('"').to_string();
                }
            }
        }
    fallback.to_string()
}

/// Stream a (presigned, no-auth-needed) asset build URL to disk with a progress bar.
pub fn download_file(
    client: &Client,
    url: &str,
    dest_dir: &Path,
    fallback_name: &str,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dest_dir).map_err(|e| format!("Could not create {dest_dir:?}: {e}"))?;

    let resp = client
        .get(url)
        .send()
        .map_err(|e| format!("Download request failed: {e}"))?;
    let resp = resp
        .error_for_status()
        .map_err(|e| format!("Download request failed: {e}"))?;

    let filename = safe_filename(&filename_from_headers(resp.headers(), fallback_name));
    let dest_path = dest_dir.join(&filename);
    let total = resp.content_length().unwrap_or(0);

    let pb = ProgressBar::new(total);
    if total > 0 {
        pb.set_style(
            ProgressStyle::with_template(
                "{msg:.bold} [{bar:30.cyan/blue}] {bytes}/{total_bytes} ({bytes_per_sec}, {eta})",
            )
            .unwrap()
            .progress_chars("=> "),
        );
    } else {
        pb.set_style(
            ProgressStyle::with_template("{msg:.bold} {bytes} downloaded ({bytes_per_sec})").unwrap(),
        );
    }
    pb.set_message(fallback_name.to_string());

    let mut resp = resp;
    let mut file =
        File::create(&dest_path).map_err(|e| format!("Could not create {dest_path:?}: {e}"))?;
    let mut buf = [0u8; CHUNK];
    let mut written: u64 = 0;
    loop {
        let n = resp
            .read(&mut buf)
            .map_err(|e| format!("Download interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Could not write to {dest_path:?}: {e}"))?;
        written += n as u64;
        pb.set_position(written);
    }
    pb.finish_and_clear();

    Ok(dest_path)
}

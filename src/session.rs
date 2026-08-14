//! Persisted login session.
//!
//! Extracting a cookie from a browser doesn't work everywhere -- headless
//! Linux boxes have no browser at all, and recent Chrome builds encrypt
//! their cookie store in a way third-party tools can't read. For those
//! cases the cookie is supplied once (via `login --cookie ...`) and cached
//! here, in the user's config directory, so every later command reuses it
//! without any flags.
//!
//! The file lives in the platform config dir (never the current working
//! directory), so it follows the user rather than whatever folder they
//! happen to run the tool from:
//!   - Windows: %APPDATA%\cfxportal\session.cookie
//!   - Linux:   ~/.config/cfxportal/session.cookie   ($XDG_CONFIG_HOME)
//!   - macOS:   ~/Library/Application Support/cfxportal/session.cookie

use std::path::PathBuf;

const APP_DIR: &str = "cfxportal";
const FILE_NAME: &str = "session.cookie";

/// Where the cached session cookie lives, if a config dir can be determined.
pub fn path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join(APP_DIR).join(FILE_NAME))
}

/// Load the cached cookie, if one has been saved and is non-empty.
pub fn load() -> Option<String> {
    let content = std::fs::read_to_string(path()?).ok()?;
    let trimmed = content.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Save a cookie for reuse by later commands. Returns the path written to.
pub fn save(cookie: &str) -> Result<PathBuf, String> {
    let p = path().ok_or_else(|| {
        "Could not determine a config directory to save the session in. \
Set CFXPORTAL_COOKIE instead, or pass --cookie on each call."
            .to_string()
    })?;

    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create config directory '{}': {e}", parent.display()))?;
    }

    std::fs::write(&p, cookie.trim())
        .map_err(|e| format!("Could not write session file '{}': {e}", p.display()))?;

    // The cookie is a live credential; keep it readable only by its owner
    // on unix. Best-effort -- a failure here doesn't invalidate the save.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
    }

    Ok(p)
}

/// Delete the cached session, if any. Returns the removed path, or None if
/// there was nothing to remove.
pub fn clear() -> Result<Option<PathBuf>, String> {
    let Some(p) = path() else { return Ok(None) };
    if !p.exists() {
        return Ok(None);
    }
    std::fs::remove_file(&p)
        .map_err(|e| format!("Could not remove session file '{}': {e}", p.display()))?;
    Ok(Some(p))
}

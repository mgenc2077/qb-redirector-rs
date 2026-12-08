use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::time::Duration;

use reqwest::blocking::{Client, multipart};

pub fn client() -> Result<Client, String> {
    Client::builder()
        .cookie_store(true)
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Could not create HTTP client: {e}"))
}

pub fn login(
    client: &Client,
    base_url: &str,
    username: &str,
    password: &str,
) -> Result<(), String> {
    let response = client
        .post(format!("{base_url}/api/v2/auth/login"))
        .form(&[("username", username), ("password", password)])
        .send()
        .map_err(|e| format!("Login request failed: {}", error_chain(&e)))?;
    let status = response.status();
    let body = response.text().unwrap_or_default();
    // qBittorrent 4.x answers 200 with "Ok." or "Fails."; 5.x answers 204
    // with an empty body on success.
    if status.is_success() && matches!(body.trim(), "" | "Ok.") {
        Ok(())
    } else {
        Err(format!("Login failed (HTTP {}): {}", status.as_u16(), body.trim()))
    }
}

/// An error with all its causes; reqwest's own message stops at "error
/// sending request" and leaves the reason (refused, timed out, TLS, DNS) to
/// the source chain.
fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// Returns the instance's category names, sorted alphabetically.
pub fn fetch_categories(client: &Client, base_url: &str) -> Result<Vec<String>, String> {
    let response = client
        .get(format!("{base_url}/api/v2/torrents/categories"))
        .send()
        .map_err(|e| format!("Category request failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Category request failed (HTTP {})", response.status().as_u16()));
    }
    // The response maps category name -> details; the BTreeMap keys give us
    // the sorted names directly.
    let categories: BTreeMap<String, serde_json::Value> = response
        .json()
        .map_err(|e| format!("Could not parse category list: {e}"))?;
    Ok(categories.into_keys().collect())
}

/// Hashes of all torrents currently known to the instance.
pub fn list_hashes(client: &Client, base_url: &str) -> Result<HashSet<String>, String> {
    let response = client
        .get(format!("{base_url}/api/v2/torrents/info"))
        .send()
        .map_err(|e| format!("Torrent list request failed: {e}"))?;
    let torrents: Vec<serde_json::Value> = response
        .json()
        .map_err(|e| format!("Could not parse torrent list: {e}"))?;
    Ok(torrents
        .iter()
        .filter_map(|t| t["hash"].as_str().map(String::from))
        .collect())
}

pub struct TorrentFile {
    pub id: i64,
    pub name: String,
    pub size: u64,
}

/// The files of one torrent; empty until (magnet) metadata is available.
pub fn fetch_files(client: &Client, base_url: &str, hash: &str) -> Result<Vec<TorrentFile>, String> {
    let response = client
        .get(format!("{base_url}/api/v2/torrents/files"))
        .query(&[("hash", hash)])
        .send()
        .map_err(|e| format!("File list request failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("File list request failed (HTTP {})", response.status().as_u16()));
    }
    let files: Vec<serde_json::Value> = response
        .json()
        .map_err(|e| format!("Could not parse file list: {e}"))?;
    Ok(files
        .iter()
        .enumerate()
        .map(|(position, f)| TorrentFile {
            // Older API versions have no "index" field; there the position in
            // the array is the file id.
            id: f["index"].as_i64().unwrap_or(position as i64),
            name: f["name"].as_str().unwrap_or("?").to_string(),
            size: f["size"].as_u64().unwrap_or(0),
        })
        .collect())
}

/// Marks the given file ids as "do not download".
pub fn skip_files(client: &Client, base_url: &str, hash: &str, ids: &[i64]) -> Result<(), String> {
    let id_list = ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("|");
    let response = client
        .post(format!("{base_url}/api/v2/torrents/filePrio"))
        .form(&[("hash", hash), ("id", &id_list), ("priority", "0")])
        .send()
        .map_err(|e| format!("File priority request failed: {e}"))?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(format!("File priority request failed (HTTP {})", response.status().as_u16()))
    }
}

/// POSTs `hashes=<hash>` to the first of the given endpoints the server
/// knows; qBittorrent 5.x renamed pause/resume to stop/start.
fn torrent_action(
    client: &Client,
    base_url: &str,
    endpoints: &[&str],
    hash: &str,
) -> Result<(), String> {
    let mut last_status = 0;
    for endpoint in endpoints {
        let response = client
            .post(format!("{base_url}/api/v2/torrents/{endpoint}"))
            .form(&[("hashes", hash)])
            .send()
            .map_err(|e| format!("{endpoint} request failed: {e}"))?;
        last_status = response.status().as_u16();
        if response.status().is_success() {
            return Ok(());
        }
        if last_status != 404 {
            break;
        }
    }
    Err(format!("{} request failed (HTTP {last_status})", endpoints[0]))
}

pub fn start_torrent(client: &Client, base_url: &str, hash: &str) -> Result<(), String> {
    torrent_action(client, base_url, &["start", "resume"], hash)
}

pub fn stop_torrent(client: &Client, base_url: &str, hash: &str) -> Result<(), String> {
    torrent_action(client, base_url, &["stop", "pause"], hash)
}

pub fn delete_torrent(client: &Client, base_url: &str, hash: &str) -> Result<(), String> {
    let response = client
        .post(format!("{base_url}/api/v2/torrents/delete"))
        .form(&[("hashes", hash), ("deleteFiles", "true")])
        .send()
        .map_err(|e| format!("Delete request failed: {e}"))?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(format!("Delete request failed (HTTP {})", response.status().as_u16()))
    }
}

/// Returns the instance's default save path (a path on the server).
pub fn fetch_default_save_path(client: &Client, base_url: &str) -> Result<String, String> {
    let response = client
        .get(format!("{base_url}/api/v2/app/defaultSavePath"))
        .send()
        .map_err(|e| format!("Save path request failed: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Save path request failed (HTTP {})", response.status().as_u16()));
    }
    Ok(response.text().map_err(|e| e.to_string())?.trim().to_string())
}

#[derive(Default)]
pub struct AddOptions {
    pub category: Option<String>,
    pub save_path: Option<String>,
    /// Add without starting; qBittorrent 5.x wants "stopped", 4.x "paused" —
    /// the unknown one is ignored.
    pub stopped: bool,
}

impl AddOptions {
    /// Auto torrent management makes the category's save path apply, but it
    /// also overrides an explicit save path — so it is only sent when a
    /// category is given without one.
    fn auto_tmm(&self) -> bool {
        self.category.is_some() && self.save_path.is_none()
    }

    fn form_fields(&self) -> Vec<(&'static str, String)> {
        let mut fields = Vec::new();
        if self.stopped {
            fields.push(("stopped", "true".to_string()));
            fields.push(("paused", "true".to_string()));
        }
        if let Some(category) = &self.category {
            fields.push(("category", category.clone()));
        }
        if self.auto_tmm() {
            fields.push(("autoTMM", "true".to_string()));
        }
        if let Some(save_path) = &self.save_path {
            fields.push(("savepath", save_path.clone()));
        }
        fields
    }
}

pub fn add_magnet(
    client: &Client,
    base_url: &str,
    magnet: &str,
    options: &AddOptions,
) -> Result<(), String> {
    let mut form = vec![("urls", magnet.to_string())];
    form.extend(options.form_fields());
    let response = client
        .post(format!("{base_url}/api/v2/torrents/add"))
        .form(&form)
        .send()
        .map_err(|e| format!("Request failed: {e}"))?;
    check_add_response(response.status().as_u16())
}

pub fn add_torrent_file(
    client: &Client,
    base_url: &str,
    path: &Path,
    options: &AddOptions,
) -> Result<(), String> {
    let file_part = multipart::Part::bytes(
        std::fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?,
    )
    .file_name(
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "upload.torrent".to_string()),
    )
    .mime_str("application/x-bittorrent")
    .map_err(|e| e.to_string())?;
    let mut form = multipart::Form::new().part("torrents", file_part);
    for (name, value) in options.form_fields() {
        form = form.text(name, value);
    }
    let response = client
        .post(format!("{base_url}/api/v2/torrents/add"))
        .multipart(form)
        .send()
        .map_err(|e| format!("Request failed: {e}"))?;
    check_add_response(response.status().as_u16())
}

fn check_add_response(status: u16) -> Result<(), String> {
    // The ts.net endpoints answer 204 No Content instead of the plain 200 the
    // bash prototype saw on localhost, so accept any 2xx.
    if (200..300).contains(&status) {
        Ok(())
    } else if status == 401 || status == 403 {
        // qBittorrent answers 403 to any request without a valid session.
        Err(format!(
            "Failed to add torrent. HTTP Status: {status} (not logged in: check this \
             instance's username and password in config.toml)"
        ))
    } else {
        Err(format!("Failed to add torrent. HTTP Status: {status}"))
    }
}

pub fn is_magnet(target: &str) -> bool {
    target.len() >= 7 && target[..7].eq_ignore_ascii_case("magnet:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnet_detection() {
        assert!(is_magnet("magnet:?xt=urn:btih:abc"));
        assert!(is_magnet("MAGNET:?xt=urn:btih:abc"));
        assert!(!is_magnet("/home/user/file.torrent"));
        assert!(!is_magnet("magnet"));
        assert!(!is_magnet(""));
    }

    #[test]
    fn add_options_fields() {
        // category alone -> autoTMM so the category's save path applies
        let with_category = AddOptions {
            category: Some("Anime".into()),
            save_path: None,
            stopped: true,
        };
        assert_eq!(
            with_category.form_fields(),
            [
                ("stopped", "true".to_string()),
                ("paused", "true".to_string()),
                ("category", "Anime".to_string()),
                ("autoTMM", "true".to_string()),
            ]
        );
        // explicit save path -> no autoTMM, or it would override the path
        let with_both = AddOptions {
            category: Some("Anime".into()),
            save_path: Some("/downloads/x".into()),
            stopped: false,
        };
        assert_eq!(
            with_both.form_fields(),
            [
                ("category", "Anime".to_string()),
                ("savepath", "/downloads/x".to_string()),
            ]
        );
    }

    #[test]
    fn add_response_check() {
        assert!(check_add_response(200).is_ok());
        assert!(check_add_response(204).is_ok());
        assert_eq!(
            check_add_response(415).unwrap_err(),
            "Failed to add torrent. HTTP Status: 415"
        );
        assert!(check_add_response(403).unwrap_err().contains("not logged in"));
    }
}

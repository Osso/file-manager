//! Pure-Rust WebDAV (RFC 4918) client over HTTP/HTTPS powered by `reqwest`.
//!
//! Supports Nextcloud, OwnCloud, Apache `mod_dav`, Nginx WebDAV, Synology, and standard
//! RFC 4918 WebDAV servers with zero external native C dependencies.

use std::path::Path;
use std::time::Duration;

use chrono::DateTime;
use reqwest::{Client, Method, RequestBuilder};
use texplorer_core::{
    EntryFlags, FileEntry, Location, NetworkConnection, classify_extension, join_remote_path,
    normalize_remote_path,
};
use tokio::io::AsyncWriteExt;

use crate::remote::RemoteCredentials;

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:resourcetype/>
    <d:getcontentlength/>
    <d:getlastmodified/>
  </d:prop>
</d:propfind>"#;

fn build_http_client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(60))
        .user_agent("TExplorer/1.0 (WebDAV)")
        .build()
        .map_err(|e| format!("Failed creating WebDAV HTTP client: {e}"))
}

fn apply_auth(req: RequestBuilder, conn: &NetworkConnection, creds: &RemoteCredentials) -> RequestBuilder {
    let user = conn.username.trim();
    if user.is_empty() {
        req
    } else {
        req.basic_auth(user, creds.password.as_deref())
    }
}

/// Builds the full WebDAV target URL for `(conn, remote_path)`.
///
/// Accepts either a full URL in `conn.host` (`https://cloud.example.com/dav` or
/// `http://192.168.1.50:8080`) or a bare hostname/IP with `conn.port`.
pub fn build_webdav_url(conn: &NetworkConnection, remote_path: &str) -> Result<String, String> {
    let raw_host = conn.host.trim().trim_end_matches('/');
    if raw_host.is_empty() {
        return Err("WebDAV host URL cannot be empty.".to_string());
    }

    let base = if raw_host.starts_with("http://") || raw_host.starts_with("https://") {
        raw_host.to_string()
    } else if let Some(rest) = raw_host
        .strip_prefix("webdavs://")
        .or_else(|| raw_host.strip_prefix("davs://"))
    {
        format!("https://{rest}")
    } else if let Some(rest) = raw_host
        .strip_prefix("webdav://")
        .or_else(|| raw_host.strip_prefix("dav://"))
    {
        format!("http://{rest}")
    } else {
        let (scheme, default_port) = if conn.port == 80 || conn.port == 8080 {
            ("http", 80)
        } else {
            ("https", 443)
        };
        if conn.port == 0 || conn.port == default_port {
            format!("{scheme}://{raw_host}")
        } else {
            format!("{scheme}://{raw_host}:{}", conn.port)
        }
    };

    let norm = normalize_remote_path(remote_path);
    let encoded = percent_encode_path(&norm);
    if encoded == "/" {
        Ok(format!("{base}/"))
    } else {
        Ok(format!("{base}{encoded}"))
    }
}

fn percent_encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for seg in path.split('/') {
        if seg.is_empty() {
            continue;
        }
        out.push('/');
        for b in seg.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                out.push(b as char);
            } else {
                out.push('%');
                out.push(hex_digit(b >> 4));
                out.push(hex_digit(b & 0x0f));
            }
        }
    }
    if out.is_empty() {
        "/".to_string()
    } else {
        out
    }
}

fn hex_digit(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'A' + (nibble - 10)) as char,
        _ => '0',
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2]))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// Lists immediate directory children via WebDAV `PROPFIND` (`Depth: 1`).
pub async fn list_dir(
    conn: &NetworkConnection,
    creds: &RemoteCredentials,
    remote_path: &str,
) -> Result<Vec<FileEntry>, String> {
    let client = build_http_client()?;
    let norm_path = normalize_remote_path(remote_path);
    let mut url = build_webdav_url(conn, &norm_path)?;
    if !url.ends_with('/') {
        url.push('/');
    }

    let method = Method::from_bytes(b"PROPFIND")
        .map_err(|e| format!("Invalid WebDAV PROPFIND method: {e}"))?;
    let resp = apply_auth(client.request(method, &url), conn, creds)
        .header("Depth", "1")
        .header("Content-Type", "application/xml; charset=utf-8")
        .body(PROPFIND_BODY)
        .send()
        .await
        .map_err(|e| format!("WebDAV request to {url} failed: {e}"))?;

    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(format!(
            "WebDAV authentication failed ({status}) — check username and password."
        ));
    }
    if !(status.is_success() || status.as_u16() == 207) {
        return Err(format!("WebDAV PROPFIND \"{norm_path}\" returned HTTP {status}."));
    }

    let xml = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading WebDAV response body: {e}"))?;

    let req_path = extract_url_path(&url);
    Ok(parse_webdav_multistatus(&xml, &req_path, conn, &norm_path))
}

/// Reads up to `max_bytes` from a WebDAV file for inline Inspector / QuickLook preview.
pub async fn read_file_bytes(
    conn: &NetworkConnection,
    creds: &RemoteCredentials,
    remote_path: &str,
    max_bytes: usize,
) -> Result<(Vec<u8>, bool), String> {
    let client = build_http_client()?;
    let url = build_webdav_url(conn, remote_path)?;
    let resp = apply_auth(client.get(&url), conn, creds)
        .header("Range", format!("bytes=0-{max_bytes}"))
        .send()
        .await
        .map_err(|e| format!("WebDAV GET \"{remote_path}\" failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "WebDAV GET \"{remote_path}\" returned HTTP {}.",
            resp.status()
        ));
    }
    let mut data = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading WebDAV body: {e}"))?
        .to_vec();
    let truncated = data.len() > max_bytes;
    if truncated {
        data.truncate(max_bytes);
    }
    Ok((data, truncated))
}

/// Downloads a WebDAV file to `local_dest`.
pub async fn download_file(
    conn: &NetworkConnection,
    creds: &RemoteCredentials,
    remote_path: &str,
    local_dest: &Path,
) -> Result<u64, String> {
    let client = build_http_client()?;
    let url = build_webdav_url(conn, remote_path)?;
    let mut resp = apply_auth(client.get(&url), conn, creds)
        .send()
        .await
        .map_err(|e| format!("WebDAV download \"{remote_path}\" failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "WebDAV download \"{remote_path}\" returned HTTP {}.",
            resp.status()
        ));
    }
    let mut local = tokio::fs::File::create(local_dest)
        .await
        .map_err(|e| format!("Failed creating \"{}\": {e}", local_dest.display()))?;
    let mut total = 0u64;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("WebDAV stream error: {e}"))?
    {
        local
            .write_all(&chunk)
            .await
            .map_err(|e| format!("Failed writing local file: {e}"))?;
        total = total.saturating_add(chunk.len() as u64);
    }
    local
        .flush()
        .await
        .map_err(|e| format!("Failed flushing local file: {e}"))?;
    Ok(total)
}

/// Uploads a local file to `remote_dest` via HTTP `PUT`.
pub async fn upload_file(
    conn: &NetworkConnection,
    creds: &RemoteCredentials,
    local_src: &Path,
    remote_dest: &str,
) -> Result<u64, String> {
    let client = build_http_client()?;
    let url = build_webdav_url(conn, remote_dest)?;
    let data = tokio::fs::read(local_src)
        .await
        .map_err(|e| format!("Failed reading \"{}\": {e}", local_src.display()))?;
    let len = data.len() as u64;
    let resp = apply_auth(client.put(&url), conn, creds)
        .body(data)
        .send()
        .await
        .map_err(|e| format!("WebDAV upload \"{remote_dest}\" failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "WebDAV upload \"{remote_dest}\" returned HTTP {}.",
            resp.status()
        ));
    }
    Ok(len)
}

/// Creates a WebDAV collection (folder) via HTTP `MKCOL`.
pub async fn create_dir(
    conn: &NetworkConnection,
    creds: &RemoteCredentials,
    remote_dir: &str,
) -> Result<(), String> {
    let client = build_http_client()?;
    let url = build_webdav_url(conn, remote_dir)?;
    let method =
        Method::from_bytes(b"MKCOL").map_err(|e| format!("Invalid WebDAV MKCOL method: {e}"))?;
    let resp = apply_auth(client.request(method, &url), conn, creds)
        .send()
        .await
        .map_err(|e| format!("WebDAV MKCOL \"{remote_dir}\" failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "WebDAV MKCOL \"{remote_dir}\" returned HTTP {}.",
            resp.status()
        ));
    }
    Ok(())
}

/// Renames or moves a WebDAV resource via HTTP `MOVE`.
pub async fn rename(
    conn: &NetworkConnection,
    creds: &RemoteCredentials,
    old_path: &str,
    new_path: &str,
) -> Result<(), String> {
    let client = build_http_client()?;
    let src_url = build_webdav_url(conn, old_path)?;
    let dst_url = build_webdav_url(conn, new_path)?;
    let method =
        Method::from_bytes(b"MOVE").map_err(|e| format!("Invalid WebDAV MOVE method: {e}"))?;
    let resp = apply_auth(client.request(method, &src_url), conn, creds)
        .header("Destination", dst_url)
        .header("Overwrite", "T")
        .send()
        .await
        .map_err(|e| format!("WebDAV MOVE failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("WebDAV MOVE returned HTTP {}.", resp.status()));
    }
    Ok(())
}

/// Deletes a WebDAV file or collection via HTTP `DELETE`.
pub async fn delete_entry(
    conn: &NetworkConnection,
    creds: &RemoteCredentials,
    remote_path: &str,
) -> Result<(), String> {
    let client = build_http_client()?;
    let url = build_webdav_url(conn, remote_path)?;
    let resp = apply_auth(client.delete(&url), conn, creds)
        .send()
        .await
        .map_err(|e| format!("WebDAV DELETE \"{remote_path}\" failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "WebDAV DELETE \"{remote_path}\" returned HTTP {}.",
            resp.status()
        ));
    }
    Ok(())
}

fn extract_url_path(url: &str) -> String {
    let after_scheme = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(url);
    match after_scheme.find('/') {
        Some(idx) => after_scheme[idx..].to_string(),
        None => "/".to_string(),
    }
}

/// Parses an RFC 4918 WebDAV `<multistatus>` XML response into `FileEntry` items.
///
/// Handles arbitrary XML namespace prefixes (`<d:response>`, `<D:response>`, `<response>`, etc.)
/// and skips the parent directory response entry itself.
pub fn parse_webdav_multistatus(
    xml: &str,
    requested_url_path: &str,
    conn: &NetworkConnection,
    parent_remote_path: &str,
) -> Vec<FileEntry> {
    let req_norm = normalize_remote_path(&percent_decode(requested_url_path));
    let conn_name = conn.display_name();
    let mut entries = Vec::new();

    for block in extract_xml_blocks(xml, "response") {
        let Some(raw_href) = extract_xml_text(&block, "href") else {
            continue;
        };
        let href_decoded = decode_xml_entities(raw_href.trim());
        let href_path = if href_decoded.contains("://") {
            extract_url_path(&href_decoded)
        } else {
            href_decoded
        };
        let href_trailing_slash = href_path.ends_with('/');
        let href_norm = normalize_remote_path(&percent_decode(&href_path));

        // Skip the directory itself returned in Depth: 1 responses.
        if href_norm == req_norm {
            continue;
        }

        let name = href_norm
            .rsplit('/')
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }

        let is_dir = has_xml_tag(&block, "collection") || href_trailing_slash;
        let size = if is_dir {
            None
        } else {
            extract_xml_text(&block, "getcontentlength")
                .and_then(|s| s.trim().parse::<u64>().ok())
        };
        let modified_secs = extract_xml_text(&block, "getlastmodified")
            .and_then(|s| parse_http_date(s.trim()))
            .unwrap_or(0);

        let ext = if is_dir {
            String::new()
        } else {
            name.rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .unwrap_or_default()
        };
        let (kind, type_label) = classify_extension(&ext, is_dir, false);
        let child_remote = join_remote_path(parent_remote_path, &name);

        let mut flags = EntryFlags::empty();
        if is_dir {
            flags |= EntryFlags::IS_DIR;
        }
        if name.starts_with('.') {
            flags |= EntryFlags::IS_HIDDEN;
        }

        entries.push(FileEntry {
            name,
            extension: ext,
            location: Location::remote(conn.id, conn_name.clone(), conn.protocol, child_remote),
            size,
            modified_secs,
            created_secs: modified_secs,
            flags,
            kind,
            type_label,
        });
    }

    entries
}

fn parse_http_date(raw: &str) -> Option<i64> {
    DateTime::parse_from_rfc2822(raw)
        .or_else(|_| DateTime::parse_from_rfc3339(raw))
        .ok()
        .map(|dt| dt.timestamp())
}

/// Extracts inner slices for all `<[ns:]tag ...>...</[ns:]tag>` blocks (case-insensitive local name).
fn extract_xml_blocks(xml: &str, local_name: &str) -> Vec<String> {
    let lower = xml.to_ascii_lowercase();
    let target = local_name.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut blocks = Vec::new();
    let mut cursor = 0usize;

    while cursor < bytes.len() {
        let Some(rel_lt) = lower[cursor..].find('<') else {
            break;
        };
        let tag_start = cursor + rel_lt;
        let Some(rel_gt) = lower[tag_start..].find('>') else {
            break;
        };
        let tag_end = tag_start + rel_gt;
        let tag_inner = lower[tag_start + 1..tag_end].trim();

        if !tag_inner.starts_with('/')
            && !tag_inner.starts_with('?')
            && !tag_inner.starts_with('!')
            && !tag_inner.ends_with('/')
        {
            let tag_name = tag_inner
                .split_whitespace()
                .next()
                .unwrap_or("");
            let local = tag_name.rsplit_once(':').map(|(_, l)| l).unwrap_or(tag_name);
            if local == target {
                // Find matching closing tag </...:target> or </target>
                let content_start = tag_end + 1;
                if let Some((content_end, after_close)) =
                    find_closing_tag(&lower, content_start, &target)
                {
                    blocks.push(xml[content_start..content_end].to_string());
                    cursor = after_close;
                    continue;
                }
            }
        }
        cursor = tag_end + 1;
    }

    blocks
}

fn find_closing_tag(lower: &str, from: usize, local_name: &str) -> Option<(usize, usize)> {
    let mut pos = from;
    while pos < lower.len() {
        let rel = lower[pos..].find("</")?;
        let close_start = pos + rel;
        let rel_gt = lower[close_start..].find('>')?;
        let close_end = close_start + rel_gt;
        let close_inner = lower[close_start + 2..close_end].trim();
        let local = close_inner
            .rsplit_once(':')
            .map(|(_, l)| l)
            .unwrap_or(close_inner);
        if local == local_name {
            return Some((close_start, close_end + 1));
        }
        pos = close_end + 1;
    }
    None
}

fn extract_xml_text(xml: &str, local_name: &str) -> Option<String> {
    extract_xml_blocks(xml, local_name).into_iter().next()
}

fn has_xml_tag(xml: &str, local_name: &str) -> bool {
    let lower = xml.to_ascii_lowercase();
    let target = local_name.to_ascii_lowercase();
    let mut pos = 0usize;
    while pos < lower.len() {
        let Some(rel_lt) = lower[pos..].find('<') else {
            break;
        };
        let start = pos + rel_lt;
        let Some(rel_gt) = lower[start..].find('>') else {
            break;
        };
        let end = start + rel_gt;
        let inner = lower[start + 1..end].trim().trim_end_matches('/');
        if !inner.starts_with('/') && !inner.starts_with('?') && !inner.starts_with('!') {
            let name = inner.split_whitespace().next().unwrap_or("");
            let local = name.rsplit_once(':').map(|(_, l)| l).unwrap_or(name);
            if local == target {
                return true;
            }
        }
        pos = end + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use texplorer_core::NetworkProtocol;

    #[test]
    fn builds_webdav_urls_from_host_or_full_url() {
        let conn = NetworkConnection {
            protocol: NetworkProtocol::WebDav,
            host: "cloud.example.com".to_string(),
            port: 443,
            ..Default::default()
        };
        assert_eq!(
            build_webdav_url(&conn, "/Docs/My Report.pdf").unwrap(),
            "https://cloud.example.com/Docs/My%20Report.pdf"
        );

        let full = NetworkConnection {
            protocol: NetworkProtocol::WebDav,
            host: "http://192.168.1.20:8080/dav/".to_string(),
            port: 8080,
            ..Default::default()
        };
        assert_eq!(
            build_webdav_url(&full, "/projects").unwrap(),
            "http://192.168.1.20:8080/dav/projects"
        );
    }

    #[test]
    fn parses_nextcloud_and_standard_webdav_multistatus_xml() {
        let xml = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/remote.php/dav/files/alice/Docs/</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype><d:collection/></d:resourcetype>
      </d:prop>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/remote.php/dav/files/alice/Docs/Sub%20Folder/</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype><d:collection/></d:resourcetype>
        <d:getlastmodified>Mon, 07 Dec 2026 10:00:00 GMT</d:getlastmodified>
      </d:prop>
    </d:propstat>
  </d:response>
  <D:response>
    <D:href>/remote.php/dav/files/alice/Docs/Report%202026.pdf</D:href>
    <D:propstat>
      <D:prop>
        <D:resourcetype/>
        <D:getcontentlength>42019</D:getcontentlength>
        <D:getlastmodified>Tue, 08 Dec 2026 12:30:00 GMT</D:getlastmodified>
      </D:prop>
    </D:propstat>
  </D:response>
</d:multistatus>"#;

        let conn = NetworkConnection {
            name: "Nextcloud".to_string(),
            protocol: NetworkProtocol::WebDav,
            host: "https://cloud.example.com".to_string(),
            port: 443,
            ..Default::default()
        };
        let entries = parse_webdav_multistatus(
            xml,
            "/remote.php/dav/files/alice/Docs/",
            &conn,
            "/remote.php/dav/files/alice/Docs",
        );
        assert_eq!(entries.len(), 2);

        let folder = entries.iter().find(|e| e.name == "Sub Folder").unwrap();
        assert!(folder.is_dir());
        assert!(folder.size.is_none());
        assert!(folder.modified_secs > 0);

        let file = entries.iter().find(|e| e.name == "Report 2026.pdf").unwrap();
        assert!(!file.is_dir());
        assert_eq!(file.size, Some(42019));
        assert_eq!(file.extension, "pdf");
        assert!(file.modified_secs > 0);
    }
}

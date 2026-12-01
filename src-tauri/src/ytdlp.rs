use anyhow::{Context, Result, anyhow};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use tokio::process::Command;

#[derive(Deserialize)]
struct Pin {
    version: String,
    linux_sha256: String,
    windows_sha256: String,
}

#[derive(Clone, Debug)]
pub struct Audio {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_ms: Option<u64>,
    pub url: String,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
}

fn pin() -> Result<Pin> {
    serde_json::from_str(include_str!("../ytdlp.version")).context("ytdlp pin")
}

fn asset() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp_linux"
    }
}

fn expected_hash(pin: &Pin) -> &str {
    if cfg!(windows) {
        &pin.windows_sha256
    } else {
        &pin.linux_sha256
    }
}

pub async fn ensure(dir: &Path) -> Result<std::path::PathBuf> {
    let pin = pin()?;
    let path = dir.join(format!("{}-{}", pin.version, asset()));
    if path.is_file() && hash_ok(&path, expected_hash(&pin))? {
        return Ok(path);
    }
    tokio::fs::create_dir_all(dir).await?;
    let url = format!(
        "https://github.com/yt-dlp/yt-dlp/releases/download/{}/{}",
        pin.version,
        asset()
    );
    let bytes = crate::http::http_client()
        .get(url)
        .timeout(Duration::from_secs(120))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let digest = hex_sha(&bytes);
    if !digest.eq_ignore_ascii_case(expected_hash(&pin)) {
        return Err(anyhow!("yt-dlp hash mismatch"));
    }
    tokio::fs::write(&path, &bytes).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = tokio::fs::metadata(&path).await?.permissions();
        perms.set_mode(0o755);
        tokio::fs::set_permissions(&path, perms).await?;
    }
    Ok(path)
}

fn hash_ok(path: &Path, expect: &str) -> Result<bool> {
    let bytes = std::fs::read(path)?;
    Ok(hex_sha(&bytes).eq_ignore_ascii_case(expect))
}

fn hex_sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub async fn audio_for_id(bin: &Path, video_id: &str) -> Result<Option<Audio>> {
    if !video_id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        || video_id.len() != 11
    {
        return Ok(None);
    }
    probe(
        bin,
        &[
            "-J",
            "--no-download",
            "--no-warnings",
            "--no-playlist",
            "-f",
            "bestaudio/best",
            &format!("https://www.youtube.com/watch?v={video_id}"),
        ],
    )
    .await
}

pub async fn search(bin: &Path, query: &str) -> Result<Option<Audio>> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(None);
    }
    let spec = format!("ytsearch1:{query}");
    probe(
        bin,
        &[
            "-J",
            "--no-download",
            "--no-warnings",
            "--no-playlist",
            "-f",
            "bestaudio/best",
            &spec,
        ],
    )
    .await
}

async fn probe(bin: &Path, args: &[&str]) -> Result<Option<Audio>> {
    let out = Command::new(bin)
        .args(args)
        .kill_on_drop(true)
        .output()
        .await
        .context("yt-dlp")?;
    if !out.status.success() {
        crate::dlog!(
            "music",
            "yt-dlp status {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        return Ok(None);
    }
    let value: Value = serde_json::from_slice(&out.stdout).context("yt-dlp json")?;
    Ok(parse_audio(&value))
}

fn parse_audio(value: &Value) -> Option<Audio> {
    let video = value
        .get("entries")
        .and_then(|e| e.as_array())
        .and_then(|e| e.first())
        .unwrap_or(value);
    let id = video.get("id")?.as_str()?.to_string();
    let title = video
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let artist = video
        .get("artist")
        .and_then(|v| v.as_str())
        .or_else(|| video.get("uploader").and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let duration_ms = video
        .get("duration")
        .and_then(|v| v.as_f64())
        .map(|s| (s * 1000.0) as u64);
    let format = video
        .get("formats")
        .and_then(|v| v.as_array())
        .and_then(|formats| {
            formats.iter().rev().find(|f| {
                f.get("url").and_then(|u| u.as_str()).is_some()
                    && f.get("acodec").and_then(|v| v.as_str()) != Some("none")
                    && f.get("vcodec").and_then(|v| v.as_str()) == Some("none")
            })
        })
        .or_else(|| video.get("url").and_then(|u| u.as_str()).map(|_| video))?;
    let url = format
        .get("url")
        .and_then(|u| u.as_str())
        .or_else(|| video.get("url").and_then(|u| u.as_str()))?
        .to_string();
    let headers = format
        .get("http_headers")
        .or_else(|| video.get("http_headers"));
    let header = |name: &str| {
        headers
            .and_then(|h| h.get(name))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    };
    Some(Audio {
        id,
        title,
        artist,
        duration_ms,
        url,
        referer: header("Referer").or_else(|| header("referer")),
        user_agent: header("User-Agent").or_else(|| header("user-agent")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn audio_only_format_is_preferred() {
        let value = serde_json::json!({
            "id": "abcdefghijk",
            "title": "Song",
            "uploader": "Artist",
            "duration": 12.5,
            "formats": [
                {"url": "https://example.test/video", "vcodec": "avc1", "acodec": "mp4a"},
                {"url": "https://example.test/audio", "vcodec": "none", "acodec": "opus",
                 "http_headers": {"Referer": "https://www.youtube.com/", "User-Agent": "ua"}}
            ]
        });
        let audio = parse_audio(&value).unwrap();
        assert_eq!(audio.url, "https://example.test/audio");
        assert_eq!(audio.duration_ms, Some(12500));
        assert_eq!(audio.referer.as_deref(), Some("https://www.youtube.com/"));
        assert_eq!(audio.artist, "Artist");
    }
    #[test]
    fn search_entry_is_unwrapped() {
        let value = serde_json::json!({
            "entries": [{"id": "abcdefghijk", "title": "T", "artist": "A", "url": "https://example.test/a"}]
        });
        assert_eq!(parse_audio(&value).unwrap().id, "abcdefghijk");
    }
}

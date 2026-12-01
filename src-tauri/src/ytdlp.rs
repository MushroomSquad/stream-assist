use anyhow::{Context, Result};
use serde_json::Value;
use std::path::Path;
use tokio::process::Command;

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

use crate::model::{Source, Track};
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
struct Oembed {
    title: String,
    author_name: String,
    thumbnail_url: Option<String>,
}

pub async fn oembed(url: &str) -> Result<Option<Track>> {
    let response = crate::http::http_client()
        .get("https://soundcloud.com/oembed")
        .query(&[("url", url), ("format", "json")])
        .send()
        .await?;
    if matches!(response.status().as_u16(), 401 | 403 | 404) {
        return Ok(None);
    }
    let data: Oembed = response.error_for_status()?.json().await?;
    let (artist, title) = crate::youtube::split_title(&data.title, &data.author_name);
    Ok(Some(Track {
        source: Source::SoundCloud { url: url.into() },
        title,
        artist,
        duration_ms: None,
        explicit: None,
        cover_url: data.thumbnail_url,
    }))
}

#[derive(Deserialize)]
struct Token {
    access_token: String,
}

#[derive(Deserialize)]
struct User {
    username: String,
}
#[derive(Deserialize)]
struct Hit {
    title: String,
    permalink_url: String,
    duration: Option<u64>,
    artwork_url: Option<String>,
    user: User,
}

pub async fn search(client_id: &str, secret: &str, query: &str) -> Result<Option<Track>> {
    let query = query.trim();
    if query.is_empty() || client_id.is_empty() || secret.is_empty() {
        return Ok(None);
    }
    let token: Token = crate::http::http_client()
        .post("https://secure.soundcloud.com/oauth/token")
        .basic_auth(client_id, Some(secret))
        .form(&[("grant_type", "client_credentials")])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let data: serde_json::Value = crate::http::http_client()
        .get("https://api.soundcloud.com/tracks")
        .header(
            reqwest::header::AUTHORIZATION,
            format!("OAuth {}", token.access_token),
        )
        .query(&[
            ("q", query),
            ("access", "playable"),
            ("limit", "1"),
            ("linked_partitioning", "true"),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let Some(row) = data
        .get("collection")
        .and_then(|value| value.as_array())
        .or_else(|| data.as_array())
        .and_then(|rows| rows.first())
    else {
        return Ok(None);
    };
    let hit: Hit = serde_json::from_value(row.clone())?;
    Ok(Some(Track {
        source: Source::SoundCloud {
            url: hit.permalink_url,
        },
        title: hit.title,
        artist: hit.user.username,
        duration_ms: hit.duration,
        explicit: None,
        cover_url: hit.artwork_url,
    }))
}

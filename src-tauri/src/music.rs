use crate::{
    i18n,
    limits::{self, Limits},
    model::{Origin, QueueItem, Source, Step, Track},
    request::RequestInput,
    soundcloud,
    spotify::Spotify,
    youtube,
};
use anyhow::Result;
use std::path::Path;
pub struct Prepared {
    pub track: Track,
    pub plan: Vec<Step>,
    pub origin: Origin,
}
pub enum Resolution {
    Ready(Prepared),
    /// Kept for callers that already picked one track and only need the limit check.
    Candidates(Vec<Track>),
    NotFound,
}
pub enum Decision {
    Enqueue(Prepared),
    Reject(String),
}

fn named_query(query: &str) -> Option<(&str, &str)> {
    [" — ", " – ", " - "].into_iter().find_map(|separator| {
        let (artist, title) = query.split_once(separator)?;
        let (artist, title) = (artist.trim(), title.trim());
        (!artist.is_empty() && !title.is_empty()).then_some((artist, title))
    })
}

fn same_name(a: &str, b: &str) -> bool {
    normalize_title(a).replace('ё', "е") == normalize_title(b).replace('ё', "е")
}

fn select_requested_track(query: &str, candidates: Vec<Track>) -> Vec<Track> {
    match named_query(query) {
        Some((artist, title)) => candidates
            .into_iter()
            .filter(|track| {
                same_name(&track.title, title)
                    && (same_name(&track.artist, artist)
                        || track.artist.split(", ").any(|name| same_name(name, artist)))
            })
            .take(1)
            .collect(),
        None => candidates.into_iter().take(1).collect(),
    }
}
pub fn normalize_title(s: &str) -> String {
    const NOISE: &[&str] = &[
        "official music video",
        "official video",
        "official audio",
        "lyric video",
        "lyrics",
        "mv",
        "hd",
    ];
    let lower = s.to_lowercase();
    let mut clean = String::new();
    let mut chars = lower.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '(' || c == '[' {
            let close = if c == '(' { ')' } else { ']' };
            let mut phrase = String::new();
            for ch in chars.by_ref() {
                if ch == close {
                    break;
                }
                phrase.push(ch);
            }
            if !NOISE.contains(&phrase.trim()) {
                clean.push(c);
                clean.push_str(&phrase);
                clean.push(close);
            }
        } else {
            clean.push(c);
        }
    }
    let mut clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    loop {
        let mut stripped = false;
        for phrase in NOISE {
            if let Some(prefix) = clean.strip_suffix(phrase) {
                if prefix.is_empty()
                    || prefix.ends_with(|c: char| {
                        c.is_whitespace() || matches!(c, '-' | '–' | '—' | '|')
                    })
                {
                    clean = prefix
                        .trim_end_matches(|c: char| {
                            c.is_whitespace() || matches!(c, '-' | '–' | '—' | '|')
                        })
                        .to_string();
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            break;
        }
    }
    clean
}

fn spotify_query(query: &str) -> String {
    match named_query(query) {
        Some((artist, title)) => {
            let literal = |value: &str| value.replace(['"', '\\'], " ");
            format!(
                "artist:\"{}\" track:\"{}\"",
                literal(artist),
                literal(title)
            )
        }
        None => query.to_string(),
    }
}

/// What to try after the first concrete track, for this kind of request.
pub fn remainder(input: &RequestInput, spotify: bool) -> Vec<Step> {
    match input {
        RequestInput::YouTube(_) => vec![Step::SoundCloudSearch],
        RequestInput::SpotifyTrack(_) => vec![Step::YouTubeSearch, Step::SoundCloudSearch],
        RequestInput::Query(_) => {
            let mut steps = vec![];
            if spotify {
                steps.push(Step::SpotifySearch);
            }
            steps.push(Step::SoundCloudSearch);
            steps
        }
        RequestInput::SoundCloud(_) => {
            let mut steps = vec![Step::YouTubeSearch];
            if spotify {
                steps.push(Step::SpotifySearch);
            }
            steps
        }
        RequestInput::Empty => vec![],
    }
}

pub async fn resolve(
    input: RequestInput,
    sp: Option<&Spotify>,
    yt_base: &str,
    ytdlp: Option<&Path>,
    soundcloud_key: Option<(&str, &str)>,
) -> Result<Resolution> {
    let spotify_on = sp.is_some();
    let plan = remainder(&input, spotify_on);
    let ready = |track: Track, plan: Vec<Step>, origin: Origin| {
        Ok(Resolution::Ready(Prepared {
            track,
            plan,
            origin,
        }))
    };
    match input {
        RequestInput::Empty => Ok(Resolution::NotFound),
        RequestInput::YouTube(id) => {
            let Some(track) = youtube::oembed(&id, yt_base).await? else {
                return Ok(Resolution::NotFound);
            };
            ready(track, plan, Origin::YouTube { video_id: id })
        }
        RequestInput::SpotifyTrack(id) => {
            let Some(sp) = sp else {
                return Ok(Resolution::NotFound);
            };
            let track = sp.track(&id).await?;
            let uri = match &track.source {
                Source::Spotify { uri } => uri.clone(),
                _ => format!("spotify:track:{id}"),
            };
            ready(track, plan, Origin::Spotify { uri })
        }
        RequestInput::SoundCloud(url) => {
            let Some(track) = soundcloud::oembed(&url).await? else {
                return Ok(Resolution::NotFound);
            };
            ready(track, plan, Origin::SoundCloud { url })
        }
        RequestInput::Query(q) => {
            if let Some(bin) = ytdlp
                && let Some(hit) = crate::ytdlp::search(bin, &q).await?
            {
                let track = Track {
                    source: Source::YouTube { video_id: hit.id },
                    title: hit.title,
                    artist: hit.artist,
                    duration_ms: hit.duration_ms,
                    explicit: None,
                    cover_url: None,
                };
                return ready(track, plan, Origin::Query);
            }
            if let Some(sp) = sp {
                let candidates = sp.search_track(&spotify_query(&q)).await?;
                if let Some(track) = select_requested_track(&q, candidates).into_iter().next() {
                    return ready(track, vec![Step::SoundCloudSearch], Origin::Query);
                }
            }
            if let Some((id, secret)) = soundcloud_key
                && let Some(track) = soundcloud::search(id, secret, &q).await?
            {
                return ready(track, vec![], Origin::Query);
            }
            Ok(Resolution::NotFound)
        }
    }
}
pub fn decide(
    res: Resolution,
    limits: &Limits,
    requester: &str,
    queue: &[QueueItem],
    current: Option<&QueueItem>,
    recent: &[Source],
) -> Decision {
    let prepared = match res {
        Resolution::Ready(prepared) => Some(prepared),
        Resolution::Candidates(ts) => ts.into_iter().next().map(|track| Prepared {
            track,
            plan: vec![],
            origin: Origin::Query,
        }),
        Resolution::NotFound => None,
    };
    if let Some(prepared) = prepared {
        return match limits::check(limits, &prepared.track, requester, queue, current, recent) {
            Ok(()) => Decision::Enqueue(prepared),
            Err(v) => Decision::Reject(i18n::violation_text(&v).into()),
        };
    }
    Decision::Reject(i18n::TEXT_NOT_FOUND.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn track(title: &str, artist: &str) -> Track {
        Track {
            source: Source::Spotify { uri: title.into() },
            title: title.into(),
            artist: artist.into(),
            duration_ms: Some(1000),
            explicit: None,
            cover_url: None,
        }
    }
    #[test]
    fn remainder_follows_the_request_kind() {
        use crate::request::RequestInput;
        assert!(matches!(
            remainder(&RequestInput::YouTube("id".into()), true).as_slice(),
            [Step::SoundCloudSearch]
        ));
        assert!(matches!(
            remainder(&RequestInput::SpotifyTrack("id".into()), false).as_slice(),
            [Step::YouTubeSearch, Step::SoundCloudSearch]
        ));
        assert!(matches!(
            remainder(&RequestInput::Query("song".into()), true).as_slice(),
            [Step::SpotifySearch, Step::SoundCloudSearch]
        ));
        assert!(matches!(
            remainder(&RequestInput::Query("song".into()), false).as_slice(),
            [Step::SoundCloudSearch]
        ));
        assert!(matches!(
            remainder(
                &RequestInput::SoundCloud("https://soundcloud.com/a/b".into()),
                true
            )
            .as_slice(),
            [Step::YouTubeSearch, Step::SpotifySearch]
        ));
    }
    #[test]
    fn explicit_request_selects_requested_song_instead_of_first_artist_hit() {
        let selected = select_requested_track(
            "ПАНЦУШОТ — Семенем",
            vec![
                track("Девочка из меда", "ПАНЦУШОТ, KSB muzic"),
                track("Семенем", "ПАНЦУШОТ"),
            ],
        );
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].title, "Семенем");
    }
    #[test]
    fn explicit_request_rejects_different_song_or_artist() {
        for candidate in [
            track("Девочка из меда", "ПАНЦУШОТ"),
            track("Семенем", "Другой исполнитель"),
        ] {
            assert!(select_requested_track("ПАНЦУШОТ — Семенем", vec![candidate]).is_empty());
        }
    }
    #[test]
    fn repeat_does_not_fall_through_to_another_song() {
        let wanted = track("Семенем", "ПАНЦУШОТ");
        assert!(
            matches!(decide(Resolution::Candidates(vec![wanted.clone(), track("Девочка из меда", "ПАНЦУШОТ")]),
            &Limits::default(), "viewer", &[], None, &[wanted.source]), Decision::Reject(reason)
            if reason == i18n::violation_text(&limits::LimitViolation::Repeat))
        );
    }
    #[test]
    fn query_separators_keep_hyphens_inside_artist_names() {
        for query in [
            "AC-DC — Thunderstruck",
            "AC-DC – Thunderstruck",
            "AC-DC - Thunderstruck",
        ] {
            assert_eq!(named_query(query), Some(("AC-DC", "Thunderstruck")));
        }
        assert_eq!(named_query("Thunderstruck"), None);
    }
}

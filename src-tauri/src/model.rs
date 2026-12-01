use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Spotify { uri: String },
    YouTube { video_id: String },
    SoundCloud { url: String },
}

/// What the viewer actually asked for. A later step that plays something else is announced once.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Origin {
    #[default]
    Query,
    YouTube {
        video_id: String,
    },
    Spotify {
        uri: String,
    },
    SoundCloud {
        url: String,
    },
}

/// Remaining attempts after the track currently in `source`. Tried only before the item starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    YouTube { video_id: String },
    YouTubeSearch,
    Spotify { uri: String },
    SpotifySearch,
    SoundCloud { url: String },
    SoundCloudSearch,
}

pub fn same_request(origin: &Origin, source: &Source) -> bool {
    match (origin, source) {
        (Origin::Query, _) => true,
        (Origin::YouTube { video_id }, Source::YouTube { video_id: id }) => video_id == id,
        (Origin::Spotify { uri }, Source::Spotify { uri: id }) => uri == id,
        (Origin::SoundCloud { url }, Source::SoundCloud { url: id }) => url == id,
        _ => false,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub source: Source,
    pub title: String,
    pub artist: String,
    pub duration_ms: Option<u64>,
    pub explicit: Option<bool>,
    pub cover_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RedemptionRef {
    pub reward_id: String,
    pub redemption_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: i64,
    pub track: Track,
    pub requester: String,
    pub redemption: Option<RedemptionRef>,
    pub started: bool,
    #[serde(default)]
    pub plan: Vec<Step>,
    #[serde(default)]
    pub origin: Origin,
    /// YouTube is playing through the local stream instead of the embed player.
    #[serde(default)]
    pub direct: bool,
    #[serde(default)]
    pub told: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Redemption {
    pub r: RedemptionRef,
    pub user_login: String,
    pub user_input: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaybackSnapshot {
    pub device_id: Option<String>,
    pub is_playing: bool,
    pub track_uri: Option<String>,
    pub progress_ms: u64,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix timestamp in seconds.
    pub expires_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PlayError {
    NoDevice,
    Unauthorized,
    Api(u16),
    Net,
    NotStarted,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fragment {
    pub kind: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub user_login: String,
    pub broadcaster_id: String,
    pub source_broadcaster_id: Option<String>,
    pub fragments: Vec<Fragment>,
    pub badges: Vec<String>,
}

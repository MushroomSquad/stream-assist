pub mod themes;
mod ws;
use crate::player::{self, WidgetState};
use anyhow::Result;
use axum::{
    Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
pub use themes::{ThemeMeta, import_theme_zip, list_themes};
use tokio::sync::{broadcast, mpsc, watch};
pub type DebugFn =
    Arc<dyn Fn() -> futures_util::future::BoxFuture<'static, serde_json::Value> + Send + Sync>;
pub fn noop_debug() -> DebugFn {
    Arc::new(|| Box::pin(async { serde_json::json!({}) }))
}
fn host_allowed(headers: &HeaderMap, port: u16) -> bool {
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    [format!("127.0.0.1:{port}"), format!("localhost:{port}")]
        .iter()
        .any(|s| Some(s.as_str()) == host)
}
async fn debug_response(State(a): State<App>, headers: HeaderMap) -> Response {
    // Pages (themes share this origin) send Referer/Origin or Sec-Fetch-Site; curl sends none.
    if !host_allowed(&headers, a.port)
        || headers.get("Sec-Fetch-Site").is_some_and(|v| v != "none")
        || headers.contains_key(header::REFERER)
        || headers.contains_key(header::ORIGIN)
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    (
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json((a.debug)().await),
    )
        .into_response()
}
async fn media_stream(State(a): State<App>, headers: HeaderMap, Path(id): Path<i64>) -> Response {
    if !host_allowed(&headers, a.port) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let grant = a
        .media
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
        .cloned();
    let Some(grant) = grant else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(client) = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
    else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    let mut req = client.get(grant.url);
    if let Some(referer) = grant.referer {
        req = req.header(header::REFERER, referer);
    }
    if let Some(agent) = grant.user_agent {
        req = req.header(header::USER_AGENT, agent);
    }
    if let Some(range) = headers.get(header::RANGE) {
        req = req.header(header::RANGE, range.clone());
    }
    let Ok(upstream) = req.send().await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    let status = upstream.status();
    let mut builder = Response::builder().status(status);
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
    ] {
        if let Some(value) = upstream.headers().get(&name) {
            builder = builder.header(name, value);
        }
    }
    builder
        .body(axum::body::Body::from_stream(upstream.bytes_stream()))
        .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}
#[derive(Clone, Debug, Serialize)]
pub enum WsOut {
    State(WidgetState),
    YtPlay {
        item_id: i64,
        video_id: String,
        start_ms: u64,
    },
    YtUnmute,
    YtStop,
    YtPause,
    YtResume,
    TtsPlay {
        id: u64,
    },
    TtsStop,
    Reload,
    MediaPlay {
        item_id: i64,
    },
    ScPlay {
        item_id: i64,
        url: String,
    },
}
#[derive(Debug)]
pub enum TtsWidgetEvent {
    Connected,
    Ended(u64),
    Error(u64),
    Disconnected,
}
#[derive(Clone)]
pub struct MediaGrant {
    pub url: String,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
}
pub struct ServerChannels {
    pub ready: watch::Receiver<bool>,
    pub running_port: u16,
    pub task: Option<tokio::task::JoinHandle<()>>,
    pub out_tx: broadcast::Sender<WsOut>,
    pub tts_rx: Option<mpsc::Receiver<TtsWidgetEvent>>,
    pub yt_rx: mpsc::Receiver<player::Input>,
    pub oauth_rx: mpsc::Receiver<(Result<String, String>, String)>,
    pub media: Arc<Mutex<HashMap<i64, MediaGrant>>>,
}
#[derive(Clone)]
struct App {
    debug: DebugFn,
    port: u16,
    themes: PathBuf,
    tts_dir: PathBuf,
    active: Arc<RwLock<String>>,
    last: watch::Receiver<WidgetState>,
    out: broadcast::Sender<WsOut>,
    yt: mpsc::Sender<player::Input>,
    oauth: mpsc::Sender<(Result<String, String>, String)>,
    player: Arc<tokio::sync::Mutex<Option<watch::Sender<bool>>>>,
    tts: mpsc::Sender<TtsWidgetEvent>,
    tts_player: Arc<tokio::sync::Mutex<Option<watch::Sender<bool>>>>,
    media: Arc<Mutex<HashMap<i64, MediaGrant>>>,
}
fn build(
    port: u16,
    themes: PathBuf,
    active: Arc<RwLock<String>>,
    last: watch::Receiver<WidgetState>,
    tts_dir: PathBuf,
    debug: DebugFn,
) -> (Router, ServerChannels) {
    let (out, out_rx) = broadcast::channel(64);
    drop(out_rx);
    let (yt, yt_rx) = mpsc::channel(64);
    let (tts, tts_rx) = mpsc::channel(64);
    let (oauth, oauth_rx) = mpsc::channel(16);
    let media = Arc::new(Mutex::new(HashMap::new()));
    let app = App {
        debug,
        port,
        themes,
        tts_dir,
        active,
        last,
        out: out.clone(),
        yt,
        oauth,
        player: Arc::default(),
        tts,
        tts_player: Arc::default(),
        media: media.clone(),
    };
    (
        Router::new()
            .route("/widget/music", get(music))
            .route(
                "/widget/tts",
                get(|| async {
                    axum::response::Html(include_str!("../../assets/widget/tts.html"))
                }),
            )
            .route("/tts/{file}", get(tts_audio))
            .route(
                "/widget/sdk.js",
                get(|| async {
                    (
                        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
                        include_str!("../../assets/widget/sdk.js"),
                    )
                }),
            )
            .route("/widget/theme/{id}/{*file}", get(asset))
            .route("/ws", get(ws::upgrade))
            .route("/debug", get(debug_response))
            .route("/callback/spotify", get(callback))
            .route("/media/{id}", get(media_stream))
            .with_state(app),
        ServerChannels {
            ready: watch::channel(false).1,
            running_port: port,
            task: None,
            out_tx: out,
            tts_rx: Some(tts_rx),
            yt_rx,
            oauth_rx,
            media,
        },
    )
}
/// Keep the driver and settings usable even when the widget listener cannot bind.
pub async fn start_or_disabled(
    port: u16,
    themes: PathBuf,
    active: Arc<RwLock<String>>,
    last: watch::Receiver<WidgetState>,
    tts_dir: PathBuf,
    debug: DebugFn,
) -> (ServerChannels, Option<&'static str>) {
    let first = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await;
    let port = first
        .as_ref()
        .ok()
        .and_then(|listener| listener.local_addr().ok())
        .map(|address| address.port())
        .unwrap_or(port);
    let (router, mut channels) = build(port, themes, active, last, tts_dir, debug);
    let warning = first.as_ref().err().map(|error| {
        if error.kind() == std::io::ErrorKind::AddrInUse {
            "server_port_busy"
        } else {
            "server_start_failed"
        }
    });
    let (ready_tx, ready) = watch::channel(first.is_ok());
    channels.ready = ready;
    channels.task = Some(tokio::spawn(async move {
        let mut listener = first.ok();
        loop {
            if let Some(bound) = listener.take() {
                ready_tx.send_replace(true);
                crate::dlog!("server", "listening {port}");
                if let Err(error) = axum::serve(bound, router.clone()).await {
                    crate::dlog!("server", "listener stopped: {error}");
                }
                ready_tx.send_replace(false);
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))
                .await
                .ok();
        }
    }));
    (channels, warning)
}

pub async fn serve(
    port: u16,
    themes_dir: PathBuf,
    active_theme: Arc<RwLock<String>>,
    last_state: watch::Receiver<WidgetState>,
    tts_dir: PathBuf,
    debug: DebugFn,
) -> Result<ServerChannels> {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await?;
    let (app, mut ch) = build(
        listener.local_addr()?.port(),
        themes_dir,
        active_theme,
        last_state,
        tts_dir,
        debug,
    );
    ch.ready = watch::channel(true).1;
    ch.task = Some(tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            crate::dlog!("server", "Widget server stopped: {e}");
        }
    }));
    Ok(ch)
}
async fn tts_audio(State(a): State<App>, Path(name): Path<String>) -> Response {
    let Some(id) = name.strip_suffix(".wav") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !(1..=20).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_digit()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(a.tts_dir.join(name)).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "audio/wav"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
async fn music(State(a): State<App>) -> Response {
    let id = a.active.read().unwrap_or_else(|e| e.into_inner()).clone();
    file(&a, &id, "index.html")
}
async fn asset(State(a): State<App>, Path((id, path)): Path<(String, String)>) -> Response {
    file(&a, &id, &path)
}
fn file(a: &App, id: &str, path: &str) -> Response {
    match themes::asset(&a.themes, id, path) {
        Some(bytes) => {
            let mime = match path.rsplit('.').next().unwrap_or("") {
                "html" => "text/html; charset=utf-8",
                "css" => "text/css; charset=utf-8",
                "js" => "text/javascript; charset=utf-8",
                "json" => "application/json",
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "svg" => "image/svg+xml",
                "webp" => "image/webp",
                "woff2" => "font/woff2",
                "ttf" => "font/ttf",
                _ => "application/octet-stream",
            };
            ([(header::CONTENT_TYPE, mime)], bytes).into_response()
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    error: Option<String>,
    state: String,
}
async fn callback(State(a): State<App>, Query(q): Query<Callback>) -> Response {
    let (result, message) = match (q.code, q.error) {
        (_, Some(error)) => (Err(error), "Вход отменён, вернитесь в программу"),
        (Some(code), None) => (Ok(code), "Готово, вернитесь в программу"),
        (None, None) => return (StatusCode::BAD_REQUEST, "Missing code or error").into_response(),
    };
    if a.oauth.try_send((result, q.state)).is_err() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "OAuth callback unavailable",
        )
            .into_response();
    }
    axum::response::Html(format!(
        "<!doctype html><meta charset='utf-8'><p>{message}</p>"
    ))
    .into_response()
}
#[cfg(test)]
mod tests;

#[cfg(test)]
mod startup_tests {
    use super::*;

    #[tokio::test]
    async fn busy_port_recovers_on_same_port_with_existing_channels() {
        let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = WidgetState {
            visible: false,
            now: None,
            queue: vec![],
            progress_ms: 0,
            mode: "Idle".into(),
            warning: None,
        };
        let (_tx, rx) = watch::channel(state);
        let (mut server, warning) = start_or_disabled(
            port,
            PathBuf::new(),
            Arc::new(RwLock::new("underground".into())),
            rx,
            PathBuf::new(),
            noop_debug(),
        )
        .await;
        assert_eq!(warning, Some("server_port_busy"));
        assert!(server.task.is_some());
        assert!(!*server.ready.borrow());
        assert_eq!(server.running_port, port);
        assert_eq!(listener.local_addr().unwrap().port(), port);
        drop(listener);
        tokio::time::timeout(
            std::time::Duration::from_secs(4),
            server.ready.wait_for(|ready| *ready),
        )
        .await
        .unwrap()
        .unwrap();
        let response = reqwest::get(format!("http://127.0.0.1:{port}/debug"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let url = format!("http://127.0.0.1:{port}/callback/spotify?code=restored&state=state");
        assert!(reqwest::get(url).await.unwrap().status().is_success());
        let (code, state) = server.oauth_rx.recv().await.unwrap();
        assert_eq!(code.unwrap(), "restored");
        assert_eq!(state, "state");
        server.task.take().unwrap().abort();
    }
}

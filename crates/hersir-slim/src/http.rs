//! The local API and the chat page. Listens on this computer only; every `/api` call carries the token.
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::{Stream, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_stream::wrappers::{BroadcastStream, IntervalStream};

use crate::app::AppRef;
use crate::provider::Control;
use crate::{chat, chief, jobs, projects, state, tools, usage};

#[derive(rust_embed::RustEmbed)]
#[folder = "$CARGO_MANIFEST_DIR/../../ui/dist"]
struct Page;

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        ApiError(StatusCode::BAD_REQUEST, e.to_string())
    }
}

type Api<T = Value> = Result<Json<T>, ApiError>;

fn not_found(what: &str) -> ApiError {
    ApiError(StatusCode::NOT_FOUND, format!("There is no such {what}."))
}

/// Runs work that may touch Git or the disk off the async threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(f).await.map_err(|e| ApiError(StatusCode::INTERNAL_SERVER_ERROR, format!("That went wrong inside the program: {e}")))
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

/// Every `/api` call: from this computer's own page or programs only, and with the token.
async fn guard(State(app): State<AppRef>, req: Request, next: Next) -> Response {
    let port = app.port();
    let ours = |v: &str| {
        let v = v.trim_end_matches('/');
        [format!("127.0.0.1:{port}"), format!("localhost:{port}")].iter().any(|h| v == h || v == format!("http://{h}"))
    };
    let headers = req.headers();
    let header = |name: header::HeaderName| headers.get(name).and_then(|v| v.to_str().ok());
    if header(header::HOST).is_some_and(|h| !ours(h)) || header(header::ORIGIN).is_some_and(|o| !ours(o)) {
        return ApiError(StatusCode::FORBIDDEN, "This address only answers its own page.".into()).into_response();
    }
    // The one call without the token: the page trades the one-time code from `hersir-slim open` for it.
    if req.method() == axum::http::Method::POST && matches!(req.uri().path(), "/enter" | "/api/enter") {
        return next.run(req).await;
    }
    // A file's address is its own key: the id in it can't be guessed, and a picture can't send a header. So the
    // token never has to appear in an address.
    if req.method() == axum::http::Method::GET && ["/uploads/", "/api/uploads/"].iter().any(|at| req.uri().path().starts_with(at)) {
        return next.run(req).await;
    }
    let bearer = header(header::AUTHORIZATION).and_then(|v| v.strip_prefix("Bearer "));
    if !bearer.is_some_and(|t| same(t, &app.token)) {
        return ApiError(StatusCode::UNAUTHORIZED, "Open Hersir Slim with `hersir-slim open`.".into()).into_response();
    }
    next.run(req).await
}

async fn get_state(State(app): State<AppRef>) -> Api {
    Ok(Json(blocking(move || state::json(&app)).await?))
}

#[derive(Deserialize)]
struct ListQuery {
    before: Option<i64>,
    limit: Option<usize>,
    q: Option<String>,
}

async fn list_messages(State(app): State<AppRef>, Query(q): Query<ListQuery>) -> Api {
    let (messages, more) = chat::list(&app.db, q.before, q.limit.unwrap_or(50), q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()));
    Ok(Json(json!({ "messages": messages.iter().map(|m| chat::to_json(&app.db, m)).collect::<Vec<_>>(), "more": more })))
}

#[derive(Deserialize)]
struct NewMessage {
    #[serde(default)]
    text: String,
    #[serde(default)]
    attachments: Vec<String>,
}

async fn post_message(State(app): State<AppRef>, Json(m): Json<NewMessage>) -> Api {
    let attachments: Vec<String> = m.attachments.into_iter().filter(|id| chat::upload(&app.db, id).is_some()).collect();
    if m.text.trim().is_empty() && attachments.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "The message is empty.".into()));
    }
    let message = chief::say(&app, &m.text, &attachments);
    Ok(Json(json!({ "message": chat::to_json(&app.db, &message) })))
}

async fn upload(State(app): State<AppRef>, mut form: Multipart) -> Api {
    while let Some(field) = form.next_field().await.map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("The upload couldn't be read: {e}")))? {
        if field.name() != Some("file") {
            continue;
        }
        let name = field.file_name().unwrap_or("file").to_string();
        let bytes = field.bytes().await.map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("The upload couldn't be read: {e}")))?;
        return Ok(Json(blocking(move || chat::save_upload(&app, &name, &bytes)).await??));
    }
    Err(ApiError(StatusCode::BAD_REQUEST, "The upload has no file in it.".into()))
}

async fn get_upload(State(app): State<AppRef>, Path(id): Path<String>) -> Result<Response, ApiError> {
    let u = chat::upload(&app.db, &id).ok_or_else(|| not_found("file"))?;
    let bytes = tokio::fs::read(&u.path).await.map_err(|_| not_found("file"))?;
    let mime = mime_guess::from_path(&u.name).first_or_octet_stream();
    // Only pictures are shown in the page; anything else is handed over as a download.
    let disposition = if mime.type_() == "image" && mime.subtype() != "svg" { "inline" } else { "attachment" };
    Ok(([
        (header::CONTENT_TYPE, mime.to_string()),
        (header::CONTENT_DISPOSITION, disposition.to_string()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        (header::CACHE_CONTROL, "private, max-age=86400".to_string()),
    ], bytes).into_response())
}

async fn clear_chat(State(app): State<AppRef>) -> Api {
    chat::clear(&app);
    chief::fresh_session(&app);
    Ok(Json(json!({ "ok": true })))
}

async fn events(State(app): State<AppRef>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    // A page is open: somebody is about to say something.
    chief::warm_up(&app);
    // A page that fell behind is told to fetch the state again.
    let live = BroadcastStream::new(app.bus.subscribe()).map(|m| m.unwrap_or_else(|_| json!({ "type": "state" })));
    let pings = IntervalStream::new(tokio::time::interval(Duration::from_secs(20))).map(|_| json!({ "type": "ping" }));
    // The stream ends when the program stops; an open page must not keep it running.
    let stopping = quitting(app.clone());
    Sse::new(futures::stream::select(live, pings).map(|v| Ok(Event::default().data(v.to_string()))).take_until(Box::pin(stopping)))
}

async fn quitting(app: AppRef) {
    while !app.quit.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

async fn chief_warm(State(app): State<AppRef>) -> Api {
    chief::warm_up(&app);
    Ok(Json(json!({ "ok": true })))
}

async fn chief_stop(State(app): State<AppRef>) -> Api {
    let stopping = app.control("chief", Control::Stop);
    Ok(Json(json!({ "ok": true, "stopping": stopping })))
}

#[derive(Deserialize)]
struct Pick {
    provider: Option<String>,
    model: Option<String>,
    effort: Option<String>,
}

async fn chief_pick(State(app): State<AppRef>, Json(p): Json<Pick>) -> Api {
    let clean = |v: Option<String>| v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    tools::set_chief_pick(&app, p.provider.as_deref().unwrap_or("claude"), clean(p.model).as_deref(), clean(p.effort).as_deref())?;
    chief::warm_up(&app); // on what was picked
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct NewProject {
    #[serde(default)]
    folder: String,
    repo: Option<String>,
    #[serde(default)]
    create: bool,
}

async fn add_project(State(app): State<AppRef>, Json(p): Json<NewProject>) -> Api {
    let added = blocking(move || projects::add(&app, &p.folder, p.repo.as_deref(), p.create)).await??;
    Ok(Json(json!({ "project": added.project, "notes": added.notes, "existed": added.existed })))
}

async fn project_stop(State(app): State<AppRef>, Path(id): Path<i64>) -> Api {
    let p = projects::get(&app.db, id).ok_or_else(|| not_found("project"))?;
    Ok(Json(json!({ "ok": true, "stopping": jobs::stop(&app, &p) })))
}

async fn project_activity(State(app): State<AppRef>, Path(id): Path<i64>) -> Api {
    let mut lines = app.db.all("SELECT at, text FROM activity WHERE project_id = ?1 ORDER BY id DESC LIMIT 80", [id], |r| {
        Ok(json!({ "at": r.get::<_, i64>(0)?, "text": r.get::<_, String>(1)? }))
    });
    lines.reverse();
    Ok(Json(json!({ "lines": lines })))
}

#[derive(Deserialize)]
struct Answer {
    allow: bool,
    #[serde(default)]
    always: bool,
}

async fn answer_question(State(app): State<AppRef>, Path(id): Path<i64>, Json(a): Json<Answer>) -> Api {
    tools::answer_permission(&app, id, a.allow, a.always)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct Period {
    from: Option<i64>,
    to: Option<i64>,
}

async fn get_usage(State(app): State<AppRef>, Query(p): Query<Period>) -> Api {
    Ok(Json(usage::report(&app.db, p.from.unwrap_or(0), p.to.unwrap_or(i64::MAX))))
}

async fn call_tool(State(app): State<AppRef>, Path(name): Path<String>, body: Option<Json<Value>>) -> Api {
    let args = body.map(|b| b.0).unwrap_or_else(|| json!({}));
    match blocking(move || tools::call(&app, &name, &args)).await? {
        Ok(text) => Ok(Json(json!({ "text": text }))),
        Err(e) => Err(ApiError(StatusCode::BAD_REQUEST, e.to_string())),
    }
}

async fn quit(State(app): State<AppRef>) -> Api {
    app.quit.store(true, Ordering::Relaxed);
    app.publish(json!({ "type": "ping" }));
    Ok(Json(json!({ "ok": true, "pid": std::process::id() })))
}

/// How long a one-time code from `hersir-slim open` can be traded for the token.
const CODE_LIVES: Duration = Duration::from_secs(60);

/// A one-time code for the page's address. The token itself never goes on a command line or into an address,
/// where another user of this computer could read it from the process list.
async fn door(State(app): State<AppRef>) -> Api {
    let code = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let mut codes = app.codes.lock().unwrap_or_else(|e| e.into_inner());
    codes.retain(|_, made| made.elapsed() < CODE_LIVES);
    codes.insert(code.clone(), std::time::Instant::now());
    Ok(Json(json!({ "code": code })))
}

#[derive(Deserialize)]
struct Enter {
    code: String,
}

async fn enter(State(app): State<AppRef>, Json(e): Json<Enter>) -> Api {
    let made = app.codes.lock().unwrap_or_else(|e| e.into_inner()).remove(&e.code);
    match made {
        Some(made) if made.elapsed() < CODE_LIVES => Ok(Json(json!({ "token": app.token }))),
        _ => Err(ApiError(StatusCode::UNAUTHORIZED, "That link was already used or is too old. Run `hersir-slim open` again.".into())),
    }
}

async fn page(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let (path, file) = match Page::get(path) {
        Some(f) if !path.is_empty() => (path, Some(f)),
        _ => ("index.html", Page::get("index.html")),
    };
    let Some(file) = file else {
        return (StatusCode::NOT_FOUND, "The chat page isn't built into this program. Run `npm run build` in ui/ and build again.").into_response();
    };
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, mime_guess::from_path(path).first_or_octet_stream().to_string().parse().unwrap());
    headers.insert(header::CACHE_CONTROL, if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" }.parse().unwrap());
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    if path == "index.html" {
        headers.insert(header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'".parse().unwrap());
        headers.insert(header::REFERRER_POLICY, "no-referrer".parse().unwrap());
    }
    (headers, Body::from(file.data.into_owned())).into_response()
}

pub fn router(app: AppRef) -> Router {
    let api = Router::new()
        .route("/state", get(get_state))
        .route("/messages", get(list_messages).post(post_message))
        .route("/upload", post(upload))
        .route("/uploads/:id", get(get_upload))
        .route("/chat/clear", post(clear_chat))
        .route("/events", get(events))
        .route("/chief/stop", post(chief_stop))
        .route("/chief/warm", post(chief_warm))
        .route("/chief/pick", post(chief_pick))
        .route("/projects", post(add_project))
        .route("/projects/:id/stop", post(project_stop))
        .route("/projects/:id/activity", get(project_activity))
        .route("/questions/:id", post(answer_question))
        .route("/usage", get(get_usage))
        .route("/tool/:name", post(call_tool))
        .route("/quit", post(quit))
        .route("/door", post(door))
        .route("/enter", post(enter))
        .fallback(|| async { not_found("address") })
        .layer(DefaultBodyLimit::max(60 * 1024 * 1024))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app);
    Router::new().nest("/api", api).fallback(page)
}

/// Starts listening on this computer only. `port` 0 takes any free port. Returns the port it got.
pub async fn listen(app: &AppRef, port: u16) -> anyhow::Result<(u16, tokio::net::TcpListener)> {
    let listener = match tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await {
        Ok(l) => l,
        Err(_) if port != 0 => tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await?,
        Err(e) => return Err(e.into()),
    };
    let port = listener.local_addr()?.port();
    app.port.store(port, Ordering::Relaxed);
    Ok((port, listener))
}

pub async fn serve(app: AppRef, listener: tokio::net::TcpListener) -> anyhow::Result<()> {
    let server = std::future::IntoFuture::into_future(axum::serve(listener, router(app.clone())).with_graceful_shutdown(quitting(app.clone())));
    // Requests under way get a moment to finish; a connection that stays open doesn't keep the program alive.
    let patience = async {
        quitting(app).await;
        tokio::time::sleep(Duration::from_secs(3)).await;
    };
    tokio::select! {
        served = server => served?,
        _ = patience => {}
    }
    Ok(())
}

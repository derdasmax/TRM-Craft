//! Modpacks für Freunde: Seite und Datei hinter einem geheimen Link, ohne Anmeldung. Sonst ist hier nichts erreichbar.
//! Läuft als eigener kleiner Server im Heimnetz und zusätzlich über den Tunnel des Fernzugriffs.

use crate::server::Backend;
use axum::extract::{Path, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

pub enum Pack {
    /// Fertige HTML-Seite ohne Skripte.
    Page(String),
    File {
        path: PathBuf,
        name: String,
    },
}

type B = State<Arc<dyn Backend>>;

fn routes(b: Arc<dyn Backend>) -> Router {
    Router::new().nest("/pack", nested(b)).fallback(|| async { missing() })
}

fn missing() -> Response {
    let text = "Diesen Link gibt es nicht mehr. Frag nach einem neuen.";
    (StatusCode::NOT_FOUND, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response()
}

async fn find(b: Arc<dyn Backend>, token: String, file: bool) -> Option<Pack> {
    // Der Link ist 32 Zeichen lang; alles andere braucht gar nicht erst gesucht zu werden.
    if token.len() != 32 || !token.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    tokio::task::spawn_blocking(move || b.pack(&token, file)).await.ok().flatten()
}

async fn page(State(b): B, Path(token): Path<String>) -> Response {
    match find(b, token, false).await {
        Some(Pack::Page(html)) => {
            let head = [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'",
                ),
                (header::REFERRER_POLICY, "no-referrer"),
                (header::CACHE_CONTROL, "no-store"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ];
            (head, html).into_response()
        }
        _ => missing(),
    }
}

async fn file(State(b): B, Path((token, _name)): Path<(String, String)>) -> Response {
    let Some(Pack::File { path, name }) = find(b, token, true).await else {
        return missing();
    };
    let Ok(f) = tokio::fs::File::open(&path).await else {
        return missing();
    };
    let size = f.metadata().await.map(|m| m.len()).unwrap_or(0);
    let mut r = axum::body::Body::from_stream(tokio_util::io::ReaderStream::with_capacity(f, 64 * 1024)).into_response();
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/x-modrinth-modpack+zip"));
    h.insert(header::CONTENT_LENGTH, size.into());
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    let clean: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' })
        .collect();
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{clean}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    r
}

/// Dieselben Seiten für den Server des Fernzugriffs, dort schon unter `/pack`.
pub(crate) fn nested(b: Arc<dyn Backend>) -> Router {
    Router::new()
        .route("/{token}", get(page))
        .route("/{token}/{file}", get(file))
        .fallback(|| async { missing() })
        .with_state(b)
}

/// Der eigene Server für Links im Heimnetz oder über eine Portfreigabe.
#[derive(Default)]
pub struct Share(Mutex<Option<(u16, axum_server::Handle<SocketAddr>)>>);

impl Share {
    pub fn port(&self) -> Option<u16> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|l| l.0)
    }

    pub fn start(&self, rt: &tokio::runtime::Handle, port: u16, b: Arc<dyn Backend>) -> Result<(), String> {
        let mut live = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if live.as_ref().is_some_and(|l| l.0 == port) {
            return Ok(());
        }
        if let Some((_, h)) = live.take() {
            h.shutdown();
        }
        let l = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                format!("Port {port} ist schon belegt. Wähle einen anderen Port.")
            } else {
                format!("Die Freigabe konnte nicht starten: {e}")
            }
        })?;
        l.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = l.local_addr().map_err(|e| e.to_string())?.port();
        let handle = axum_server::Handle::new();
        let (h, app) = (handle.clone(), routes(b).into_make_service());
        rt.spawn(async move {
            let Ok(mut s) = axum_server::from_tcp(l) else { return };
            s.http_builder()
                .http1()
                .timer(hyper_util::rt::TokioTimer::new())
                .header_read_timeout(Duration::from_secs(15));
            let _ = s.handle(h).serve(app).await;
        });
        *live = Some((port, handle));
        Ok(())
    }

    pub fn stop(&self) {
        if let Some((_, h)) = self.0.lock().unwrap_or_else(PoisonError::into_inner).take() {
            h.graceful_shutdown(Some(Duration::from_secs(1)));
        }
    }
}

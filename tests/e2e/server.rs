use std::path::{Component, Path, PathBuf};

use axum::Router;
use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

pub struct Site {
    pub port: u16,
    pub url: String,
}

fn site_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/site")
}

async fn serve_file(uri: Uri) -> Response {
    let mut path = site_root();
    for c in Path::new(uri.path().trim_start_matches('/')).components() {
        match c {
            Component::Normal(p) => path.push(p),
            _ => return StatusCode::BAD_REQUEST.into_response(),
        }
    }
    if path.is_dir() {
        path.push("index.html");
    }
    let content_type = match path.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        _ => "text/plain; charset=utf-8",
    };
    match std::fs::read(&path) {
        Ok(body) => ([(header::CONTENT_TYPE, content_type)], body).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Serves the fixture site on a random 127.0.0.1 port from a background thread.
pub fn start() -> Site {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let app = Router::new().fallback(serve_file);
            axum::serve(listener, app).await.unwrap();
        });
    });
    Site {
        port,
        url: format!("http://127.0.0.1:{port}/"),
    }
}

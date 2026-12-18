//! Serves the built React frontend that is embedded into the binary at compile time.

use axum::body::Body;
use axum::http::{header, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

/// `npm run build` output. Release builds embed it; debug builds read it from disk at runtime.
#[derive(RustEmbed)]
#[folder = "../dist"]
#[allow_missing = true]
struct Frontend;

const INDEX: &str = "index.html";

pub fn is_frontend_available() -> bool {
    Frontend::get(INDEX).is_some()
}

pub async fn serve(method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { INDEX } else { path };

    match Frontend::get(path) {
        Some(file) => {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            // Vite puts a content hash in every file name under assets/, so they never change.
            let cache = if path.starts_with("assets/") {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            let mut response = Response::new(Body::from(file.data));
            let headers = response.headers_mut();
            if let Ok(value) = HeaderValue::from_str(mime.as_ref()) {
                headers.insert(header::CONTENT_TYPE, value);
            }
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
            response
        }
        None if path == INDEX => (
            StatusCode::SERVICE_UNAVAILABLE,
            "MyDevice frontend is not built. Run `npm ci && npm run build`, then rebuild the server.\n",
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

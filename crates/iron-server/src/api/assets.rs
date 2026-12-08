use axum::extract::Request;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

const NOT_BUILT: &str = "<!doctype html>
<html lang=\"en\"><head><meta charset=\"utf-8\"><title>IRON</title></head>
<body><main><h1>IRON</h1>
<p>This binary was built without the dashboard: <code>ui/dist</code> did not exist when it was compiled.
Build it with <code>npm ci &amp;&amp; npm run build</code> in <code>ui/</code>, then rebuild the binary.
The API under <code>/api/v1/</code> works without it.</p></main></body></html>
";

#[must_use]
pub fn has_ui() -> bool {
    ASSETS.iter().any(|(path, _)| *path == "index.html")
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "json" => "application/json",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn found(path: &str, bytes: &'static [u8]) -> Response {
    let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    let mut response = bytes.into_response();
    response.headers_mut().insert(CONTENT_TYPE, HeaderValue::from_static(content_type(path)));
    response.headers_mut().insert(CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}

pub async fn serve(request: Request) -> Response {
    if request.method() != Method::GET && request.method() != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let path = request.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    if let Some((name, bytes)) = ASSETS.iter().find(|(name, _)| *name == path) {
        return found(name, bytes);
    }
    if path == "index.html" {
        return found("index.html", NOT_BUILT.as_bytes());
    }
    (StatusCode::NOT_FOUND, "not found").into_response()
}

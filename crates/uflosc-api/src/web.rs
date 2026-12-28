// SPDX-License-Identifier: AGPL-3.0-or-later
//! The web app, embedded into the binary.

use axum::{
    http::{HeaderMap, Uri},
    response::Response,
};
use kernoid_embed::{Folder, Web};

/// The web app, built by `pnpm build` into this crate and embedded into the binary; a build without it serves the API
/// alone.
pub static WEB_APP: Folder = kernoid_embed::folder!("web");

/// What the web app may load: itself only – no script, style, font or connection elsewhere, no frames.
const POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
font-src 'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

/// The page shown where the web app is not built into the binary.
const NO_WEB_APP: &str = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>uflosc</title>\
<body style=\"font-family:system-ui;max-width:40rem;margin:4rem auto;padding:0 1rem\"><h1>uflosc</h1>\
<p>The API runs at <code>/api/v1</code>, described at <code>/api/v1/openapi.json</code>. This build has no web app \
– run <code>pnpm build</code> in <code>web/</code> and build again.</p>";

/// A file of the web app; any other path is the app itself, which routes by the address.
pub async fn web_app(uri: Uri, headers: HeaderMap) -> Response {
    Web::new(&WEB_APP, POLICY).not_built(NO_WEB_APP).answer(uri.path(), &headers)
}

//! Per-request UI language (Indonesian / English), taken from the `X-MyDevice-Lang` header.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use std::convert::Infallible;

pub const LANG_HEADER: &str = "x-mydevice-lang";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Id,
    En,
}

impl Lang {
    pub fn is_en(self) -> bool {
        self == Lang::En
    }

    pub fn tr<'a>(self, id: &'a str, en: &'a str) -> &'a str {
        if self.is_en() {
            en
        } else {
            id
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Lang {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let lang = parts
            .headers
            .get(LANG_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.trim().to_ascii_lowercase());
        Ok(match lang.as_deref() {
            Some("id") => Lang::Id,
            _ => Lang::En,
        })
    }
}

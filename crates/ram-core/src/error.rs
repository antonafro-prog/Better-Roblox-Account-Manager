use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("network error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("crypto error: {0}")]
    Crypto(String),
    #[error("credential store error: {0}")]
    Keyring(String),
    #[error("Roblox API returned {status}: {message}")]
    Roblox { status: u16, message: String },
    #[error("the .ROBLOSECURITY cookie is invalid or expired")]
    InvalidCookie,
    #[error("rate limited by Roblox, retry after {0}s")]
    RateLimited(u64),
    #[error("{0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("not supported on this platform: {0}")]
    Unsupported(&'static str),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Error::Invalid(msg.into())
    }
}

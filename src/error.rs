/// Why a connection attempt failed.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// The channel is not live.
    NotLive,
    /// No TikTok account with that handle.
    UserNotFound,
    /// TikTok refused the WebSocket for this device (`DEVICE_BLOCKED`), after a few retries with fresh cookies.
    DeviceBlocked,
    /// The WebSocket handshake took too long.
    Timeout,
    /// Anything else (network error, unexpected answer), with details.
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotLive => f.write_str("channel is not live"),
            Error::UserNotFound => f.write_str("user not found"),
            Error::DeviceBlocked => f.write_str("TikTok blocked this device (DEVICE_BLOCKED)"),
            Error::Timeout => f.write_str("WebSocket handshake timed out"),
            Error::Other(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}

impl serde::Serialize for Error {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

pub(crate) fn other(e: impl std::fmt::Display) -> Error {
    Error::Other(e.to_string())
}

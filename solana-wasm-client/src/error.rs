//! Unified error type for the `solana-wasm-client` crate.

use std::fmt;

/// Errors that can occur during RPC calls, transaction building, or
/// data serialization.
#[derive(Debug)]
pub enum ClientError {
    /// HTTP transport error (waki or host-level).
    Http(String),
    /// JSON-RPC protocol error (non-200, parse failure, missing `result`).
    Rpc { code: i64, message: String },
    /// Invalid base58 input.
    Base58(String),
    /// Borsh serialization / deserialization error.
    Borsh(String),
    /// Transaction construction error.
    Transaction(String),
    /// Response shaping / truncation error.
    Shape(String),
    /// Configuration error (missing RPC URL, etc.).
    Config(String),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(msg) => write!(f, "HTTP error: {msg}"),
            Self::Rpc { code, message } => write!(f, "RPC error {code}: {message}"),
            Self::Base58(msg) => write!(f, "base58 error: {msg}"),
            Self::Borsh(msg) => write!(f, "Borsh error: {msg}"),
            Self::Transaction(msg) => write!(f, "transaction error: {msg}"),
            Self::Shape(msg) => write!(f, "shape error: {msg}"),
            Self::Config(msg) => write!(f, "config error: {msg}"),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<serde_json::Error> for ClientError {
    fn from(e: serde_json::Error) -> Self {
        Self::Borsh(e.to_string())
    }
}

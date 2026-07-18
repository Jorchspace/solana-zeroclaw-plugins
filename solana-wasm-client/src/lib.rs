//! # solana-wasm-client
//!
//! A pure-Rust, wasm32-wasip2-friendly Solana toolkit for ZeroClaw plugins.
//!
//! ## Design
//!
//! - **No `solana-sdk` dependency.** The standard SDK pulls in `rand`,
//!   `ed25519-dalek`, `tokio`, and other crates that do not compile for
//!   `wasm32-wasip2`.  This crate re-implements the minimum necessary subset:
//!   base58, Borsh-serializable key types, JSON-RPC calls over `waki`, and
//!   versioned-transaction construction.
//!
//! - **Pure-core, thin-shim split.** Every module compiles and tests on the
//!   host with plain `cargo test`.  The optional `waki` HTTP backend is
//!   gated behind `#[cfg(target_family = "wasm")]`.
//!
//! - **MIT licensed.** Plug it into any ZeroClaw plugin (Track A–D) without
//!   worrying about license compatibility.
//!
//! ## Modules
//!
//! | Module | Purpose |
//! |--------|---------|
//! | [`base58`] | Bitcoin base58 encode/decode (zero dependencies) |
//! | [`types`] | Borsh-serializable Solana primitives (`Pubkey`, `Hash`, …) |
//! | [`rpc`] | JSON-RPC client trait + `waki`-backed implementation |
//! | [`transaction`] | `VersionedTransaction`, `Instruction`, `Message` construction |
//! | [`nonce`] | Durable transaction nonce helpers |
//! | [`shape`] | Response shaping for LLM context windows |
//! | [`error`] | Unified error type |

pub mod base58;
pub mod error;
pub mod nonce;
pub mod rpc;
pub mod shape;
pub mod transaction;
pub mod types;

pub use error::ClientError;
pub use types::Pubkey;

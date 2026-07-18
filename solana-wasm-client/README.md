# solana-wasm-client

A pure-Rust, **wasm32-wasip2-compatible** Solana toolkit for
[ZeroClaw](https://github.com/zeroclaw-labs/zeroclaw) plugins.

**Zero `solana-sdk` dependency.**  The standard SDK pulls in `rand`,
`ed25519-dalek`, `tokio`, and other crates that do not compile for
`wasm32-wasip2`.  This crate re-implements the minimum necessary subset
so that **any ZeroClaw plugin can talk to Solana**.

## Modules

| Module | What it does |
|--------|-------------|
| `base58` | Bitcoin base58 encode/decode — zero dependencies, ~100 lines |
| `types` | `Pubkey`, `Hash`, `Signature`, compact-u16 — Borsh wire format |
| `rpc` | JSON-RPC trait + `MockRpcClient` (test) + `WakiRpcClient` (wasm) |
| `transaction` | `VersionedTransaction` builder (v0 + legacy), `Instruction`, SPL transfer |
| `nonce` | Durable transaction nonce helpers for approval-gated flows |
| `shape` | Response shaping for LLM context windows (`format_token_amount`, etc.) |
| `error` | Unified `ClientError` type |

## Quick start

```bash
# Host tests (no wasm toolchain needed)
cargo test

# Build for ZeroClaw plugin embedding (used by plugin crates)
cargo build --release
```

## Why not use solana-sdk?

`solana-sdk` depends on:

- `rand` → pulls in `getrandom` which needs `wasi:random` (unstable in wasip2)
- `ed25519-dalek` → pulls in `curve25519-dalek` → pulls in `rand` again
- `tokio` → async runtime, not available in WASM components
- `sha2`, `hmac`, `bs58` → these *do* compile, but the transitive dependency tree is enormous

Rather than fighting 200+ dependencies, this crate implements ~800 lines of
pure Rust that covers 90% of what a ZeroClaw plugin needs: RPC calls, address
encoding, and transaction construction.

## Architecture

```
Pure core (rlib — compiles on host + wasm)
├── src/base58.rs        ← zero deps
├── src/types.rs         ← serde + hand-rolled Borsh
├── src/error.rs
├── src/transaction.rs   ← no wasm deps
├── src/nonce.rs
├── src/shape.rs
├── src/rpc.rs           ← MockRpcClient (host) | WakiRpcClient (#[cfg(wasm)])

Thin shim (#[cfg(target_family = "wasm")])
└── WakiRpcClient uses `waki` 0.5.1 for blocking wasi:http
```

## Tests

```bash
cargo test                          # All host-run tests
cargo test --test base58_tests      # Just base58
```

No live network.  All RPC-dependent tests use `MockRpcClient`.

## License

MIT

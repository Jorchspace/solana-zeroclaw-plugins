//! JSON-RPC client for Solana — host-testable trait + `waki`-backed impl.
//!
//! ## Design
//!
//! - `RpcClient` trait defines the interface: `call`, `get_account`, etc.
//! - `MockRpcClient` implements the trait with canned responses for `cargo test`.
//! - `WakiRpcClient` (behind `#[cfg(target_family = "wasm")]`) uses the
//!   blocking `waki` HTTP client to talk to a real RPC endpoint.
//!
//! All Solana RPC calls are `POST` with `{"jsonrpc":"2.0","id":1,...}`.
//! The response is `{"jsonrpc":"2.0","result":...,"id":1}` or
//! `{"jsonrpc":"2.0","error":{...},"id":1}`.

use crate::error::ClientError;
use crate::types::Pubkey;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// JSON-RPC wire types
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct RpcRequest<'a> {
    jsonrpc: &'a str,
    id: u64,
    method: &'a str,
    params: serde_json::Value,
}

#[derive(Deserialize, Debug)]
struct RpcResponse {
    #[allow(dead_code)]
    jsonrpc: String,
    #[serde(default)]
    result: Option<serde_json::Value>,
    #[serde(default)]
    error: Option<RpcErrorPayload>,
    #[allow(dead_code)]
    id: u64,
}

#[derive(Deserialize, Debug)]
struct RpcErrorPayload {
    code: i64,
    message: String,
}

// ---------------------------------------------------------------------------
// Response types (minimal — add fields as needed)
// ---------------------------------------------------------------------------

/// Account info returned by `getAccountInfo`.
#[derive(Deserialize, Debug, Clone)]
pub struct AccountInfo {
    pub lamports: u64,
    pub owner: String,
    pub executable: bool,
    #[serde(rename = "rentEpoch")]
    pub rent_epoch: u64,
    pub data: Vec<String>, // [base64_data, encoding]
    pub space: u64,
}

/// Value wrapper used in RPC responses.
#[derive(Deserialize, Debug, Clone)]
pub struct RpcValue<T> {
    pub value: T,
}

/// Context with slot.
#[derive(Deserialize, Debug, Clone)]
pub struct RpcContext {
    pub slot: u64,
}

/// Value + context.
#[derive(Deserialize, Debug, Clone)]
pub struct RpcContextValue<T> {
    pub context: RpcContext,
    pub value: T,
}

/// Token account info (parsed).
#[derive(Deserialize, Debug, Clone)]
pub struct TokenAccount {
    pub pubkey: String,
    pub account: AccountInfo,
}

/// Token largest account entry.
#[derive(Deserialize, Debug, Clone)]
pub struct TokenLargestAccount {
    pub address: String,
    pub amount: String,
    pub decimals: u8,
    #[serde(rename = "uiAmount")]
    pub ui_amount: f64,
}

// ---------------------------------------------------------------------------
// RPC trait
// ---------------------------------------------------------------------------

/// Transport-agnostic Solana JSON-RPC client.
///
/// Implementations: `MockRpcClient` (test), `WakiRpcClient` (wasm).
pub trait RpcClientLike {
    /// Low-level: POST a JSON-RPC request, return the `result` field.
    fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<T, ClientError>;

    // -- convenience methods ------------------------------------------------

    /// Get the latest blockhash.
    fn get_latest_blockhash(&self) -> Result<crate::types::Hash, ClientError> {
        #[derive(Deserialize)]
        struct BlockhashResult {
            blockhash: String,
        }
        let r: RpcContextValue<BlockhashResult> =
            self.call("getLatestBlockhash", serde_json::json!([{"commitment": "confirmed"}]))?;
        crate::types::Hash::from_base58(&r.value.blockhash)
    }

    /// Get account info for a single pubkey.
    fn get_account_info(&self, pubkey: &Pubkey) -> Result<Option<AccountInfo>, ClientError> {
        let r: RpcValue<Option<AccountInfo>> = self.call(
            "getAccountInfo",
            serde_json::json!([pubkey.to_base58(), {"encoding": "base64"}]),
        )?;
        Ok(r.value)
    }

    /// Get multiple accounts at once.
    fn get_multiple_accounts(
        &self,
        pubkeys: &[Pubkey],
    ) -> Result<Vec<Option<AccountInfo>>, ClientError> {
        let keys: Vec<String> = pubkeys.iter().map(|p| p.to_base58()).collect();
        let r: RpcValue<Vec<Option<AccountInfo>>> = self.call(
            "getMultipleAccounts",
            serde_json::json!([keys, {"encoding": "base64"}]),
        )?;
        Ok(r.value)
    }

    /// Get all token accounts owned by an address.
    fn get_token_accounts_by_owner(
        &self,
        owner: &Pubkey,
    ) -> Result<Vec<TokenAccount>, ClientError> {
        let r: RpcValue<Vec<TokenAccount>> = self.call(
            "getTokenAccountsByOwner",
            serde_json::json!([
                owner.to_base58(),
                {"programId": "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"},
                {"encoding": "jsonParsed"}
            ]),
        )?;
        Ok(r.value)
    }

    /// Get the largest token holders for a mint (DAS-style).
    fn get_token_largest_accounts(
        &self,
        mint: &Pubkey,
    ) -> Result<Vec<TokenLargestAccount>, ClientError> {
        let r: RpcValue<Vec<TokenLargestAccount>> = self.call(
            "getTokenLargestAccounts",
            serde_json::json!([mint.to_base58()]),
        )?;
        Ok(r.value)
    }

    /// Get the token supply.
    fn get_token_supply(&self, mint: &Pubkey) -> Result<u64, ClientError> {
        #[derive(Deserialize)]
        struct SupplyResult {
            amount: String,
        }
        let r: RpcValue<SupplyResult> = self.call(
            "getTokenSupply",
            serde_json::json!([mint.to_base58()]),
        )?;
        r.value
            .amount
            .parse::<u64>()
            .map_err(|e| ClientError::Rpc {
                code: -1,
                message: format!("invalid supply amount: {e}"),
            })
    }

    /// Get transaction signatures for an address.
    fn get_signatures_for_address(
        &self,
        address: &Pubkey,
        limit: u32,
    ) -> Result<Vec<TransactionSignature>, ClientError> {
        let r: Vec<TransactionSignature> = self.call(
            "getSignaturesForAddress",
            serde_json::json!([address.to_base58(), {"limit": limit}]),
        )?;
        Ok(r)
    }

    /// Simulate a transaction.
    fn simulate_transaction(
        &self,
        encoded_tx: &str,
    ) -> Result<SimulationResult, ClientError> {
        let r: RpcContextValue<SimulationResult> = self.call(
            "simulateTransaction",
            serde_json::json!([encoded_tx, {"encoding": "base64", "commitment": "confirmed"}]),
        )?;
        Ok(r.value)
    }

    /// Send a signed transaction.
    fn send_transaction(&self, encoded_tx: &str) -> Result<String, ClientError> {
        let r: String = self.call(
            "sendTransaction",
            serde_json::json!([encoded_tx, {"encoding": "base64"}]),
        )?;
        Ok(r)
    }
}

/// Transaction signature metadata.
#[derive(Deserialize, Debug, Clone)]
pub struct TransactionSignature {
    pub signature: String,
    pub slot: u64,
    #[serde(default)]
    pub err: Option<serde_json::Value>,
}

/// Simulate transaction result.
#[derive(Deserialize, Debug, Clone)]
pub struct SimulationResult {
    #[serde(default)]
    pub err: Option<serde_json::Value>,
    #[serde(default)]
    pub logs: Vec<String>,
    #[serde(rename = "unitsConsumed")]
    #[serde(default)]
    pub units_consumed: u64,
}

// ---------------------------------------------------------------------------
// Mock RPC client (for `cargo test`)
// ---------------------------------------------------------------------------

/// A mock RPC client that returns canned responses.
/// Useful for testing plugin logic without a live network.
pub struct MockRpcClient {
    responses: HashMap<String, serde_json::Value>,
}

impl MockRpcClient {
    pub fn new() -> Self {
        Self {
            responses: HashMap::new(),
        }
    }

    /// Register a canned response for a method.
    pub fn mock_response(&mut self, method: &str, response: serde_json::Value) {
        self.responses.insert(method.to_string(), response);
    }
}

impl Default for MockRpcClient {
    fn default() -> Self {
        Self::new()
    }
}

impl RpcClientLike for MockRpcClient {
    fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        _params: serde_json::Value,
    ) -> Result<T, ClientError> {
        match self.responses.get(method) {
            Some(v) => serde_json::from_value(v.clone()).map_err(ClientError::from),
            None => Err(ClientError::Rpc {
                code: -32601,
                message: format!("mock: no response registered for {method}"),
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// waki-backed RPC client (wasm target only)
// ---------------------------------------------------------------------------

/// A real JSON-RPC client that uses `waki` (blocking `wasi:http`) for
/// outbound HTTPS calls.  Only available under `target_family = "wasm"`.
#[cfg(target_family = "wasm")]
pub struct WakiRpcClient {
    url: String,
    api_key: Option<String>,
}

#[cfg(target_family = "wasm")]
impl WakiRpcClient {
    /// Create a new client pointing at an RPC endpoint.
    ///
    /// `api_key` is optional — if provided, it is sent as an
    /// `Authorization: Bearer <key>` header (Helius / Triton pattern).
    pub fn new(url: String, api_key: Option<String>) -> Self {
        Self { url, api_key }
    }

    // Build headers inline in call() using static strs for waki 0.5.1 compatibility.
}

#[cfg(target_family = "wasm")]
impl RpcClientLike for WakiRpcClient {
    fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<T, ClientError> {
        let request_body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });

        // Build request with Content-Type + optional Bearer auth.
        let auth_header = self.api_key.as_ref().map(|key| format!("Bearer {key}"));
        let headers: Vec<(&str, &str)> = if let Some(ref auth) = auth_header {
            vec![("Content-Type", "application/json"), ("Authorization", auth.as_str())]
        } else {
            vec![("Content-Type", "application/json")]
        };

        let resp: serde_json::Value = waki::Client::new()
            .post(&self.url)
            .headers(headers)
            .json(&request_body)
            .send()
            .map_err(|e| ClientError::Http(e.to_string()))?
            .json()
            .map_err(|e| ClientError::Http(e.to_string()))?;

        let rpc_resp: RpcResponse = serde_json::from_value(resp)
            .map_err(|e| ClientError::Rpc { code: -1, message: e.to_string() })?;

        if let Some(err) = rpc_resp.error {
            return Err(ClientError::Rpc {
                code: err.code,
                message: err.message,
            });
        }

        match rpc_resp.result {
            Some(v) => serde_json::from_value(v).map_err(ClientError::from),
            None => Err(ClientError::Rpc {
                code: -1,
                message: "empty result".into(),
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_get_latest_blockhash() {
        let mut mock = MockRpcClient::new();
        mock.mock_response(
            "getLatestBlockhash",
            serde_json::json!({
                "context": {"slot": 100},
                "value": {"blockhash": "7qeER7P9jBAKzPmpURqGCCgDhREAPokWSUUKBrNVhW19"}
            }),
        );

        let bh = mock.get_latest_blockhash().unwrap();
        assert_eq!(
            bh.to_base58(),
            "7qeER7P9jBAKzPmpURqGCCgDhREAPokWSUUKBrNVhW19"
        );
    }

    #[test]
    fn mock_get_account_info_not_found() {
        let mut mock = MockRpcClient::new();
        mock.mock_response("getAccountInfo", serde_json::json!({"value": null}));

        let pk = Pubkey::new([0u8; 32]);
        let result = mock.get_account_info(&pk).unwrap();
        assert!(result.is_none());
    }
}

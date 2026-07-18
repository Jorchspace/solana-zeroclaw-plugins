//! Durable transaction nonce helpers.
//!
//! Solana blockhashes expire after ~150 slots (~1 minute).  For approval-gated
//! flows (T1 custody tier) where a human must sign the transaction minutes or
//! hours after the agent builds it, **durable nonces** replace the blockhash
//! with a nonce account that advances atomically.
//!
//! ## How it works
//!
//! 1. The agent (or a setup transaction) creates a nonce account.
//! 2. When building a transaction, the agent uses the nonce account's stored
//!    hash as the "recent blockhash" and marks the nonce account as the
//!    first instruction.
//! 3. Each time the transaction is submitted, the nonce advances, preventing
//!    replay.
//!
//! ## References
//!
//! - Solana durable nonce spec: <https://docs.solana.com/implemented-proposals/durable-tx-nonces>

use crate::error::ClientError;
use crate::rpc::RpcClientLike;
use crate::transaction::{AccountMeta, Instruction, TransactionBuilder};
use crate::types::{Hash, Pubkey};

/// The System Program ID (hardcoded — same on all clusters).
pub const SYSTEM_PROGRAM_ID: Pubkey = Pubkey::new([
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
]);

/// The real System Program base58 address.
/// Override the zero pubkey above with the canonical address.
pub const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";

/// Nonce account data layout (fixed 80 bytes).
///
/// ```text
/// version:  u32    (4 bytes, offset 0)
/// state:    u32    (4 bytes, offset 4)
/// hash:     [u8;32] (32 bytes, offset 8)  ← the nonce value
/// authority:[u8;32] (32 bytes, offset 40)
/// ```
pub struct NonceAccount {
    pub version: u32,
    pub state: u32,
    pub nonce: Hash,
    pub authority: Pubkey,
}

impl NonceAccount {
    pub const LEN: usize = 80;

    /// Parse from raw account data.
    pub fn deserialize(data: &[u8]) -> Result<Self, ClientError> {
        if data.len() < Self::LEN {
            return Err(ClientError::Transaction(format!(
                "nonce account too small: {} < {}",
                data.len(),
                Self::LEN
            )));
        }
        Ok(Self {
            version: u32::from_le_bytes([data[0], data[1], data[2], data[3]]),
            state: u32::from_le_bytes([data[4], data[5], data[6], data[7]]),
            nonce: Hash::new(data[8..40].try_into().unwrap()),
            authority: Pubkey::new(data[40..72].try_into().unwrap()),
        })
    }

    /// Check if the nonce is in the "initialized" state (value 1).
    pub fn is_initialized(&self) -> bool {
        self.state == 1
    }
}

/// Build an `AdvanceNonce` instruction.
///
/// This must be the **first** instruction in a durable-nonce transaction.
pub fn advance_nonce_instruction(
    nonce_account: Pubkey,
    authority: Pubkey,
) -> Instruction {
    // System Program "AdvanceNonceAccount" = discriminant 4
    Instruction {
        program_id: Pubkey::from_base58("11111111111111111111111111111111").unwrap(),
        accounts: vec![
            AccountMeta::new(nonce_account, false, true),
            AccountMeta::new_readonly(authority, true),
        ],
        data: vec![4, 0, 0, 0], // u32 discriminant for AdvanceNonceAccount
    }
}

/// Fetch a nonce account from the RPC and extract its nonce value.
pub fn fetch_nonce<R: RpcClientLike>(
    rpc: &R,
    nonce_account: &Pubkey,
) -> Result<Hash, ClientError> {
    let account = rpc
        .get_account_info(nonce_account)?
        .ok_or_else(|| ClientError::Transaction("nonce account not found".into()))?;

    let data = base64_decode(&account.data[0])
        .map_err(|e| ClientError::Transaction(format!("base64 decode: {e}")))?;

    let nonce = NonceAccount::deserialize(&data)?;
    if !nonce.is_initialized() {
        return Err(ClientError::Transaction("nonce account not initialized".into()));
    }

    Ok(nonce.nonce)
}

/// Build a transaction that uses a durable nonce instead of a recent
/// blockhash.  The `AdvanceNonce` instruction is prepended automatically.
pub fn build_durable_nonce_tx(
    nonce_account: Pubkey,
    nonce_authority: Pubkey,
    nonce_value: Hash,
    payer: Pubkey,
    instructions: Vec<Instruction>,
) -> TransactionBuilder {
    let advance_ix = advance_nonce_instruction(nonce_account, nonce_authority);

    let mut builder = TransactionBuilder::new(payer, nonce_value);
    builder = builder.add_instruction(advance_ix);
    for ix in instructions {
        builder = builder.add_instruction(ix);
    }
    builder
}

/// Decode base64 (simple inline implementation to avoid pulling in `base64` crate).
fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    // Use a minimal base64 decoder.  For production, consider the `base64` crate
    // (0.22+ compiles on wasm32-wasip2).
    use std::collections::HashMap;

    let alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut decode_map = HashMap::new();
    for (i, ch) in alphabet.chars().enumerate() {
        decode_map.insert(ch, i as u8);
    }

    let s = s.trim_end_matches('=');
    let mut result = Vec::new();
    let bytes = s.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let b0 = *decode_map.get(&(bytes[i] as char)).ok_or("invalid base64 char")?;
        let b1 = if i + 1 < bytes.len() {
            *decode_map.get(&(bytes[i + 1] as char)).ok_or("invalid base64 char")?
        } else {
            0
        };
        let b2 = if i + 2 < bytes.len() {
            *decode_map.get(&(bytes[i + 2] as char)).ok_or("invalid base64 char")?
        } else {
            0
        };
        let b3 = if i + 3 < bytes.len() {
            *decode_map.get(&(bytes[i + 3] as char)).ok_or("invalid base64 char")?
        } else {
            0
        };

        let chunk = (b0 as u32) << 18 | (b1 as u32) << 12 | (b2 as u32) << 6 | (b3 as u32);
        result.push(((chunk >> 16) & 0xFF) as u8);

        if i + 2 < bytes.len() {
            result.push(((chunk >> 8) & 0xFF) as u8);
        }
        if i + 3 < bytes.len() {
            result.push((chunk & 0xFF) as u8);
        }

        i += 4;
        if i >= bytes.len() {
            break;
        }
    }

    Ok(result)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_nonce_account() {
        let mut data = [0u8; 80];
        data[0..4].copy_from_slice(&1u32.to_le_bytes()); // version
        data[4..8].copy_from_slice(&1u32.to_le_bytes()); // state = initialized
        data[8..40].copy_from_slice(&[0xAB; 32]); // nonce hash
        data[40..72].copy_from_slice(&[0xCD; 32]); // authority pubkey

        let nonce = NonceAccount::deserialize(&data).unwrap();
        assert_eq!(nonce.version, 1);
        assert!(nonce.is_initialized());
        assert_eq!(nonce.nonce.0, [0xAB; 32]);
        assert_eq!(nonce.authority.0, [0xCD; 32]);
    }

    #[test]
    fn advance_nonce_discriminant() {
        let ix = advance_nonce_instruction(
            Pubkey::new([0u8; 32]),
            Pubkey::new([1u8; 32]),
        );
        assert_eq!(ix.data, vec![4, 0, 0, 0]);
    }
}

//! Versioned transaction construction without `solana-sdk`.
//!
//! Supports building unsigned `VersionedTransaction`s with:
//! - Compact-u16 account index encoding
//! - Address Lookup Tables (ALTs)
//! - Durable nonce accounts (see [`crate::nonce`])
//!
//! ## Reference
//!
//! Solana transaction binary format:
//! ```text
//! signatures: [compact-u16 len] [Signature; len]
//! message:
//!   header:      u8 (num_required) | u8 (num_readonly_signed) | u8 (num_readonly_unsigned)
//!   accounts:    [compact-u16 len] [Pubkey; len]
//!   blockhash:   [u8; 32]
//!   ix:          [compact-u16 len] [Instruction; len]
//!
//! Versioned (v0):
//!   header:      u8 (num_required) | u8 (num_readonly_signed) | u8 (num_readonly_unsigned)
//!   accounts:    [compact-u16 len] [Pubkey; len]
//!   blockhash:   [u8; 32]
//!   ix:          [compact-u16 len] [Instruction; len]
//!   alts:        [compact-u16 len] [MessageAddressTableLookup; len]
//! ```

use crate::error::ClientError;
use crate::types::{self, Hash, Pubkey};

// ---------------------------------------------------------------------------
// Instruction
// ---------------------------------------------------------------------------

/// A single Solana instruction.
#[derive(Clone, Debug)]
pub struct Instruction {
    pub program_id: Pubkey,
    pub accounts: Vec<AccountMeta>,
    pub data: Vec<u8>,
}

/// Account meta — describes how an account is used in an instruction.
#[derive(Clone, Debug)]
pub struct AccountMeta {
    pub pubkey: Pubkey,
    pub is_signer: bool,
    pub is_writable: bool,
}

impl AccountMeta {
    pub fn new(pubkey: Pubkey, is_signer: bool, is_writable: bool) -> Self {
        Self {
            pubkey,
            is_signer,
            is_writable,
        }
    }

    pub fn new_readonly(pubkey: Pubkey, is_signer: bool) -> Self {
        Self {
            pubkey,
            is_signer,
            is_writable: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Message header (v0)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct MessageHeader {
    pub num_required_signatures: u8,
    pub num_readonly_signed_accounts: u8,
    pub num_readonly_unsigned_accounts: u8,
}

// ---------------------------------------------------------------------------
// Address Lookup Table
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct MessageAddressTableLookup {
    pub account_key: Pubkey,
    pub writable_indexes: Vec<u8>,
    pub readonly_indexes: Vec<u8>,
}

// ---------------------------------------------------------------------------
// VersionedTransaction
// ---------------------------------------------------------------------------

/// A Solana versioned transaction (v0 or legacy).
#[derive(Clone, Debug)]
pub struct VersionedTransaction {
    pub signatures: Vec<[u8; 64]>, // Ed25519 signatures (empty for unsigned)
    pub message: VersionedMessage,
}

#[derive(Clone, Debug)]
pub enum VersionedMessage {
    Legacy(Message),
    V0(MessageV0),
}

#[derive(Clone, Debug)]
pub struct Message {
    pub header: MessageHeader,
    pub account_keys: Vec<Pubkey>,
    pub recent_blockhash: Hash,
    pub instructions: Vec<Instruction>,
}

#[derive(Clone, Debug)]
pub struct MessageV0 {
    pub header: MessageHeader,
    pub account_keys: Vec<Pubkey>,
    pub recent_blockhash: Hash,
    pub instructions: Vec<Instruction>,
    pub address_table_lookups: Vec<MessageAddressTableLookup>,
}

// ---------------------------------------------------------------------------
// Transaction builder
// ---------------------------------------------------------------------------

/// Builds an unsigned v0 `VersionedTransaction`.
///
/// # Example
///
/// ```ignore
/// let payer = solana_wasm_client::Pubkey::new([1u8; 32]);
/// let blockhash = solana_wasm_client::types::Hash::new([2u8; 32]);
/// let tx = solana_wasm_client::transaction::TransactionBuilder::new(payer, blockhash).build();
/// ```
pub struct TransactionBuilder {
    payer: Pubkey,
    blockhash: Hash,
    instructions: Vec<Instruction>,
    alts: Vec<MessageAddressTableLookup>,
}

impl TransactionBuilder {
    /// Create a new builder with `payer` and `recent_blockhash`.
    pub fn new(payer: Pubkey, blockhash: Hash) -> Self {
        Self {
            payer,
            blockhash,
            instructions: Vec::new(),
            alts: Vec::new(),
        }
    }

    /// Add an instruction.
    pub fn add_instruction(mut self, ix: Instruction) -> Self {
        self.instructions.push(ix);
        self
    }

    /// Add an address lookup table.
    pub fn add_alt(mut self, alt: MessageAddressTableLookup) -> Self {
        self.alts.push(alt);
        self
    }

    /// Build the transaction (v0 format).
    pub fn build(self) -> VersionedTransaction {
        let mut account_keys: Vec<Pubkey> = vec![self.payer];
        let mut writable_signed: Vec<Pubkey> = Vec::new();
        let mut readonly_signed: Vec<Pubkey> = Vec::new();
        let mut writable_unsigned: Vec<Pubkey> = Vec::new();
        let mut readonly_unsigned: Vec<Pubkey> = Vec::new();

        let mut seen = std::collections::HashMap::new();
        // Payer is always account index 0, writable, signer
        seen.insert(self.payer, 0usize);

        // Collect all accounts, deduplicating by pubkey
        for ix in &self.instructions {
            // Program ID
            Self::insert_account(
                ix.program_id,
                false,
                false,
                &mut account_keys,
                &mut seen,
                &mut readonly_unsigned,
            );
            // Accounts
            for meta in &ix.accounts {
                Self::insert_account(
                    meta.pubkey,
                    meta.is_signer,
                    meta.is_writable,
                    &mut account_keys,
                    &mut seen,
                    if meta.is_signer && !meta.is_writable {
                        &mut readonly_signed
                    } else if meta.is_signer {
                        &mut writable_signed
                    } else if meta.is_writable {
                        &mut writable_unsigned
                    } else {
                        &mut readonly_unsigned
                    },
                );
            }
        }

        // Build account list: [signer+writable] [signer+readonly] [non-signer+writable] [non-signer+readonly]
        let mut ordered_accounts: Vec<Pubkey> = Vec::new();
        ordered_accounts.extend(&writable_signed);
        // Payer is always first among signers
        ordered_accounts.extend(&readonly_signed);
        ordered_accounts.extend(&writable_unsigned);
        ordered_accounts.extend(&readonly_unsigned);

        let num_required = 1u8.saturating_add(writable_signed.len() as u8);
        let num_readonly_signed = readonly_signed.len() as u8;
        let num_readonly_unsigned = readonly_unsigned.len() as u8;

        // Build index map from pubkey → position in ordered account list
        let index_map: std::collections::HashMap<Pubkey, usize> = ordered_accounts
            .iter()
            .enumerate()
            .map(|(i, pk)| (*pk, i))
            .collect();

        // Reindex instructions using compact account indices
        let reindexed = self
            .instructions
            .into_iter()
            .map(|ix| {
                let program_id_index = *index_map.get(&ix.program_id).unwrap_or(&0) as u8;
                let account_indices: Vec<u8> = ix
                    .accounts
                    .iter()
                    .map(|meta| *index_map.get(&meta.pubkey).unwrap_or(&0) as u8)
                    .collect();
                Instruction {
                    program_id: ix.program_id,
                    accounts: ix.accounts,
                    data: encode_instruction_data(program_id_index, &account_indices, &ix.data),
                }
            })
            .collect();

        let message = VersionedMessage::V0(MessageV0 {
            header: MessageHeader {
                num_required_signatures: num_required,
                num_readonly_signed_accounts: num_readonly_signed,
                num_readonly_unsigned_accounts: num_readonly_unsigned,
            },
            account_keys: ordered_accounts,
            recent_blockhash: self.blockhash,
            instructions: reindexed,
            address_table_lookups: self.alts,
        });

        VersionedTransaction {
            signatures: vec![[0u8; 64]; num_required as usize],
            message,
        }
    }

    /// Insert an account into the collections, deduplicating by pubkey.
    fn insert_account(
        pubkey: Pubkey,
        is_signer: bool,
        is_writable: bool,
        account_keys: &mut Vec<Pubkey>,
        seen: &mut std::collections::HashMap<Pubkey, usize>,
        target_list: &mut Vec<Pubkey>,
    ) {
        if seen.contains_key(&pubkey) {
            return;
        }
        let idx = account_keys.len();
        seen.insert(pubkey, idx);
        account_keys.push(pubkey);
        target_list.push(pubkey);
        let _ = (is_signer, is_writable); // consumed by the target_list parameter
    }
}

/// Encode instruction data with compact account indices.
///
/// Format: `program_id_index | account_count (compact-u16) | account_indices | data_len (compact-u16) | data`
fn encode_instruction_data(program_id: u8, accounts: &[u8], data: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(2 + accounts.len() + 2 + data.len());

    // Program ID index
    buf.push(program_id);

    // Account indices (compact-u16 length prefix)
    write_compact_u16(&mut buf, accounts.len() as u16);
    buf.extend_from_slice(accounts);

    // Data (compact-u16 length prefix)
    write_compact_u16(&mut buf, data.len() as u16);
    buf.extend_from_slice(data);

    buf
}

// ---------------------------------------------------------------------------
// Serialization
// ---------------------------------------------------------------------------

impl VersionedTransaction {
    /// Returns true if this is a v0 message.
    pub fn is_v0(&self) -> bool {
        matches!(self.message, VersionedMessage::V0(_))
    }

    /// Serialize to bytes for signing / sending.
    pub fn serialize(&self) -> Vec<u8> {
        let mut buf = Vec::new();

        // Signatures: compact-u16 len + data
        write_compact_u16(&mut buf, self.signatures.len() as u16);
        for sig in &self.signatures {
            buf.extend_from_slice(sig);
        }

        match &self.message {
            VersionedMessage::Legacy(msg) => {
                // Legacy: no version prefix
                serialize_message(&mut buf, &msg.header, &msg.account_keys, msg.recent_blockhash, &msg.instructions, &[]);
            }
            VersionedMessage::V0(msg) => {
                // V0: 0x80 version prefix, then message + ALTs
                buf.push(0x80);
                serialize_message(&mut buf, &msg.header, &msg.account_keys, msg.recent_blockhash, &msg.instructions, &msg.address_table_lookups);
            }
        }

        buf
    }

    /// Encode as base64 string (for JSON-RPC).
    pub fn to_base64(&self) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(&self.serialize())
    }
}

fn serialize_message(
    buf: &mut Vec<u8>,
    header: &MessageHeader,
    account_keys: &[Pubkey],
    blockhash: Hash,
    instructions: &[Instruction],
    alts: &[MessageAddressTableLookup],
) {
    // Header
    buf.push(header.num_required_signatures);
    buf.push(header.num_readonly_signed_accounts);
    buf.push(header.num_readonly_unsigned_accounts);

    // Account keys
    write_compact_u16(buf, account_keys.len() as u16);
    for key in account_keys {
        buf.extend_from_slice(&key.0);
    }

    // Blockhash
    buf.extend_from_slice(&blockhash.0);

    // Instructions
    write_compact_u16(buf, instructions.len() as u16);
    for ix in instructions {
        buf.extend_from_slice(&ix.data);
    }

    // ALTs (v0 only)
    if !alts.is_empty() {
        write_compact_u16(buf, alts.len() as u16);
        for alt in alts {
            buf.extend_from_slice(&alt.account_key.0);
            write_compact_u16(buf, alt.writable_indexes.len() as u16);
            buf.extend_from_slice(&alt.writable_indexes);
            write_compact_u16(buf, alt.readonly_indexes.len() as u16);
            buf.extend_from_slice(&alt.readonly_indexes);
        }
    }
}

// ---------------------------------------------------------------------------
// Compact-u16 write
// ---------------------------------------------------------------------------

/// Write a compact-u16 (7-bit LEB128, capped at u16).
fn write_compact_u16(buf: &mut Vec<u8>, mut val: u16) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        buf.push(byte);
        if val == 0 {
            break;
        }
    }
}

// ---------------------------------------------------------------------------
// Convenience functions
// ---------------------------------------------------------------------------

/// Build a simple SPL token transfer instruction.
///
/// Discriminator for `spl_token::instruction::transfer` = `[3]`
/// (3-byte instruction tag in SPL Token).
pub fn build_transfer_instruction(
    token_program: Pubkey,
    source: Pubkey,
    destination: Pubkey,
    authority: Pubkey,
    amount: u64,
) -> Instruction {
    let mut data = Vec::with_capacity(9);
    data.push(3); // Transfer instruction discriminant
    data.extend_from_slice(&amount.to_le_bytes());

    Instruction {
        program_id: token_program,
        accounts: vec![
            AccountMeta::new(source, false, true),
            AccountMeta::new(destination, false, true),
            AccountMeta::new_readonly(authority, true),
        ],
        data,
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_empty_tx() {
        let payer = Pubkey::new([1u8; 32]);
        let bh = Hash::new([2u8; 32]);
        let tx = TransactionBuilder::new(payer, bh).build();
        let bytes = tx.serialize();
        assert!(bytes.len() > 0);
        assert!(tx.is_v0());
    }

    #[test]
    fn compact_u16_roundtrip() {
        for v in [0u16, 1, 0x7E, 0x80, 0xFF, 0x3FFF, 0xFFFF] {
            let mut buf = Vec::new();
            write_compact_u16(&mut buf, v);
            let mut offset = 0;
            let decoded = types::read_compact_u16(&buf, &mut offset).unwrap();
            assert_eq!(decoded, v, "mismatch for value {v}");
        }
    }
}

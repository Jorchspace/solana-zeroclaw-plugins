//! Borsh-serializable Solana primitives — hand-rolled to avoid `solana-sdk`.
//!
//! Every type in this module can be serialized with Borsh and round-tripped
//! through the Solana JSON-RPC.  We do **not** pull in `solana-program` or
//! `borsh` — the serialization logic is minimal enough to write inline.
//!
//! ## Why hand-rolled Borsh?
//!
//! The `borsh` crate itself *does* compile for `wasm32-wasip2`, but the
//! Solana SDK types (`solana_program::pubkey::Pubkey`) come with a mountain
//! of dependencies (`rand`, `curve25519-dalek`, `ed25519-dalek`, `sha2`,
//! `hmac`, …).  Rather than fight that dependency tree, we define clean
//! newtypes that Borsh-serialize to the exact same wire format.

use crate::base58;
use crate::error::ClientError;
use serde::{Deserialize, Serialize};
use std::fmt;

// ---------------------------------------------------------------------------
// Borsh helpers (inline, no `borsh` crate needed for simple types)
// ---------------------------------------------------------------------------

/// Write a `u32` in little-endian (Borsh length prefix).
pub(crate) fn write_u32_le(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

/// Write raw bytes with a Borsh-style length prefix.
pub(crate) fn write_bytes(buf: &mut Vec<u8>, data: &[u8]) {
    write_u32_le(buf, data.len() as u32);
    buf.extend_from_slice(data);
}

/// Read a `u32` in little-endian.
pub(crate) fn read_u32_le(buf: &[u8], offset: &mut usize) -> Result<u32, ClientError> {
    if buf.len() < *offset + 4 {
        return Err(ClientError::Borsh("unexpected EOF reading u32".into()));
    }
    let v = u32::from_le_bytes([buf[*offset], buf[*offset + 1], buf[*offset + 2], buf[*offset + 3]]);
    *offset += 4;
    Ok(v)
}

/// Read `N` bytes.
pub(crate) fn read_n<const N: usize>(buf: &[u8], offset: &mut usize) -> Result<[u8; N], ClientError> {
    if buf.len() < *offset + N {
        return Err(ClientError::Borsh(format!("unexpected EOF reading {N} bytes")));
    }
    let mut arr = [0u8; N];
    arr.copy_from_slice(&buf[*offset..*offset + N]);
    *offset += N;
    Ok(arr)
}

/// Read a Borsh length-prefixed byte vector.
pub(crate) fn read_vec(buf: &[u8], offset: &mut usize) -> Result<Vec<u8>, ClientError> {
    let len = read_u32_le(buf, offset)? as usize;
    if buf.len() < *offset + len {
        return Err(ClientError::Borsh("unexpected EOF reading vec".into()));
    }
    let v = buf[*offset..*offset + len].to_vec();
    *offset += len;
    Ok(v)
}

// ---------------------------------------------------------------------------
// Pubkey
// ---------------------------------------------------------------------------

/// A Solana public key (32 bytes, Ed25519).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Pubkey(pub [u8; 32]);

impl Pubkey {
    pub const LEN: usize = 32;

    /// Create from raw bytes.
    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Create from a base58-encoded string.
    pub fn from_base58(s: &str) -> Result<Self, ClientError> {
        let bytes = base58::decode(s).ok_or_else(|| ClientError::Base58(format!("invalid base58: {s}")))?;
        if bytes.len() != 32 {
            return Err(ClientError::Base58(format!(
                "expected 32 bytes, got {}",
                bytes.len()
            )));
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&bytes);
        Ok(Self(arr))
    }

    /// Encode as base58.
    pub fn to_base58(&self) -> String {
        base58::encode(&self.0)
    }

    /// Borsh-serialize: raw 32 bytes (no length prefix for fixed-size).
    pub fn serialize(&self, buf: &mut Vec<u8>) {
        buf.extend_from_slice(&self.0);
    }

    /// Borsh-deserialize: read 32 bytes.
    pub fn deserialize(data: &[u8], offset: &mut usize) -> Result<Self, ClientError> {
        Ok(Self(read_n::<32>(data, offset)?))
    }
}

impl fmt::Display for Pubkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_base58())
    }
}

impl fmt::Debug for Pubkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Pubkey({})", self.to_base58())
    }
}

impl Serialize for Pubkey {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_base58())
    }
}

impl<'de> Deserialize<'de> for Pubkey {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::from_base58(&s).map_err(serde::de::Error::custom)
    }
}

/// Convenience: parse `"EPjFWdd5..."` into a `Pubkey`.
impl std::str::FromStr for Pubkey {
    type Err = ClientError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_base58(s)
    }
}

// ---------------------------------------------------------------------------
// Hash (32-byte SHA-256 digest, e.g. blockhash)
// ---------------------------------------------------------------------------

/// A SHA-256 hash (32 bytes).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Hash(pub [u8; 32]);

impl Hash {
    pub const LEN: usize = 32;

    pub const fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn from_base58(s: &str) -> Result<Self, ClientError> {
        let bytes = base58::decode(s).ok_or_else(|| ClientError::Base58(format!("invalid base58: {s}")))?;
        if bytes.len() != 32 {
            return Err(ClientError::Base58(format!("expected 32 bytes, got {}", bytes.len())));
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&bytes);
        Ok(Self(arr))
    }

    pub fn to_base58(&self) -> String {
        base58::encode(&self.0)
    }

    pub fn serialize(&self, buf: &mut Vec<u8>) {
        buf.extend_from_slice(&self.0);
    }

    pub fn deserialize(data: &[u8], offset: &mut usize) -> Result<Self, ClientError> {
        Ok(Self(read_n::<32>(data, offset)?))
    }
}

impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_base58())
    }
}

impl fmt::Debug for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Hash({})", self.to_base58())
    }
}

// ---------------------------------------------------------------------------
// Signature (64-byte Ed25519 signature)
// ---------------------------------------------------------------------------

/// An Ed25519 signature (64 bytes).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Signature(pub [u8; 64]);

impl Signature {
    pub const LEN: usize = 64;

    pub fn serialize(&self, buf: &mut Vec<u8>) {
        buf.extend_from_slice(&self.0);
    }

    pub fn deserialize(data: &[u8], offset: &mut usize) -> Result<Self, ClientError> {
        Ok(Self(read_n::<64>(data, offset)?))
    }
}

impl fmt::Debug for Signature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Signature({})", base58::encode(&self.0))
    }
}

// ---------------------------------------------------------------------------
// Compact-u16 (used in Solana transaction format)
// ---------------------------------------------------------------------------

/// Read a compact-u16 per the Solana spec.
/// Format: if first byte < 0x7F, that's the value.
/// If == 0x7F, next two bytes are u16 LE.
/// If > 0x7F, lower 7 bits are the high bits of the length.
/// Read a compact-u16 per the Solana spec (7-bit LEB128 capped at u16).
pub fn read_compact_u16(buf: &[u8], offset: &mut usize) -> Result<u16, ClientError> {
    let mut val: u16 = 0;
    let mut shift: u32 = 0;
    loop {
        if buf.len() <= *offset {
            return Err(ClientError::Borsh("EOF reading compact-u16".into()));
        }
        let byte = buf[*offset];
        *offset += 1;
        val |= ((byte & 0x7F) as u16)
            .checked_shl(shift)
            .ok_or_else(|| ClientError::Borsh("compact-u16 shift overflow".into()))?;
        if byte & 0x80 == 0 {
            break;
        }
        shift += 7;
        if shift >= 16 {
            return Err(ClientError::Borsh("compact-u16 value overflow (> u16)".into()));
        }
    }
    Ok(val)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pubkey_roundtrip_base58() {
        let usdc = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
        let pk = Pubkey::from_base58(usdc).unwrap();
        assert_eq!(pk.to_base58(), usdc);
    }

    #[test]
    fn pubkey_serde_json() {
        let usdc = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
        let pk: Pubkey = serde_json::from_str(&format!("\"{usdc}\"")).unwrap();
        assert_eq!(pk.to_base58(), usdc);
    }

    #[test]
    fn borsh_pubkey_roundtrip() {
        let orig = Pubkey::new([0xAB; 32]);
        let mut buf = Vec::new();
        orig.serialize(&mut buf);
        let mut offset = 0;
        let restored = Pubkey::deserialize(&buf, &mut offset).unwrap();
        assert_eq!(orig, restored);
        assert_eq!(offset, 32);
    }

    #[test]
    fn compact_u16_small() {
        let mut offset = 0;
        assert_eq!(read_compact_u16(&[0x05], &mut offset).unwrap(), 5);
    }

    #[test]
    fn compact_u16_two_byte() {
        // 128 = 0b10000000 → LEB128: [0x80, 0x01]
        let mut offset = 0;
        assert_eq!(read_compact_u16(&[0x80, 0x01], &mut offset).unwrap(), 128);
    }

    #[test]
    fn compact_u16_three_byte() {
        // 16384 = 0x4000 → LEB128: [0x80, 0x80, 0x01]
        let mut offset = 0;
        assert_eq!(read_compact_u16(&[0x80, 0x80, 0x01], &mut offset).unwrap(), 16384);
    }
}

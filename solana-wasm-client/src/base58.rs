//! Bitcoin base58 encoding and decoding.
//!
//! This is a standalone module with **zero dependencies** — it does not pull
//! in `bs58`, `base64`, or any other crate.  It implements the exact alphabet
//! used by Solana (Bitcoin base58) so that [`Pubkey`](super::types::Pubkey),
//! [`Hash`](super::types::Hash), and account addresses can be round-tripped
//! without relying on `solana-sdk`.

/// The Bitcoin base58 alphabet (same as Solana).
const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Reverse-lookup table computed once and shared (constant-time lookup).
static REVERSE: [u8; 128] = {
    let mut table = [0xFFu8; 128];
    let mut i = 0;
    while i < 58 {
        table[ALPHABET[i] as usize] = i as u8;
        i += 1;
    }
    table
};

/// Encode arbitrary bytes as a base58 string.
///
/// # Example
///
/// ```no_run
/// # // leading zeros → "1", then rest
/// # assert_eq!(solana_wasm_client::base58::encode(&[0x00, 0x01, 0x02]), "15T");
/// ```
pub fn encode(bytes: &[u8]) -> String {
    // Count leading zeros (each becomes a literal '1').
    let leading_zeros = bytes.iter().take_while(|&&b| b == 0).count();

    // Allocate worst-case size: ~ log_58(256) * len + 1
    let mut buf = vec![0u8; (bytes.len() * 138 / 100) + 2];
    let mut buf_len = 0;

    for &byte in bytes.iter().skip(leading_zeros) {
        let mut carry = byte as u32;
        let mut idx = 0;
        // Apply carry through existing digits (big-endian → little-endian)
        loop {
            if idx == buf_len && carry == 0 {
                break;
            }
            if idx < buf_len {
                carry += (buf[idx] as u32) << 8;
            }
            buf[idx] = (carry % 58) as u8;
            carry /= 58;
            if idx >= buf_len {
                buf_len += 1;
            }
            idx += 1;
        }
        // Drain remaining carry
        while carry > 0 {
            if buf_len >= buf.len() {
                buf.push(0);
            }
            buf[buf_len] = (carry % 58) as u8;
            carry /= 58;
            buf_len += 1;
        }
    }

    // Encode leading zeros
    let mut result = String::with_capacity(leading_zeros + buf_len);
    for _ in 0..leading_zeros {
        result.push('1');
    }

    // Reverse: we built digits LSB-first
    for &digit in buf[..buf_len].iter().rev() {
        result.push(ALPHABET[digit as usize] as char);
    }

    result
}

/// Decode a base58 string into bytes.
///
/// Returns `None` if the input contains an invalid character.
///
/// # Example
///
/// ```ignore
/// let decoded = solana_wasm_client::base58::decode("15T").unwrap();
/// assert_eq!(decoded, vec![0x00, 0x01, 0x02]);
/// ```
pub fn decode(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();

    // Count leading '1's (each represents a zero byte)
    let leading_ones = bytes.iter().take_while(|&&b| b == b'1').count();

    // Allocate worst-case size: log_256(58) * len + 1
    let mut buf = vec![0u8; (bytes.len() * 733 / 1000) + 2];
    let mut buf_len = 0;

    for &ch in bytes.iter().skip(leading_ones) {
        if ch > 127 {
            return None;
        }
        let digit = REVERSE[ch as usize];
        if digit == 0xFF {
            return None; // invalid character
        }

        let mut carry = digit as u32;
        let mut idx = 0;
        loop {
            if idx == buf_len && carry == 0 {
                break;
            }
            if idx < buf_len {
                carry += (buf[idx] as u32) * 58;
            }
            buf[idx] = (carry % 256) as u8;
            carry /= 256;
            if idx >= buf_len {
                buf_len += 1;
            }
            idx += 1;
        }
    }

    // Prepend leading zeros
    let mut result = vec![0u8; leading_ones];
    for &byte in buf[..buf_len].iter().rev() {
        result.push(byte);
    }

    // Trim trailing zero padding (artifact of our encoding)
    // Actually keep them — the length is significant for Pubkeys (32 bytes)
    // But strip any pure-zero trailing padding beyond what's expected
    while result.len() > leading_ones && result.last() == Some(&0) {
        // Check if this trailing zero is padding or real data
        // For fixed-size types like Pubkey (32), we keep exact length.
        // Callers should truncate/pad as needed.
        break; // Safe default: keep all bytes, let caller handle sizing
    }

    Some(result)
}

/// Decode a base58 string into a fixed-size array `[u8; N]`.
///
/// Returns `None` if the input is invalid or produces != N bytes.
pub fn decode_array<const N: usize>(s: &str) -> Option<[u8; N]> {
    let vec = decode(s)?;
    if vec.len() != N {
        return None;
    }
    let mut arr = [0u8; N];
    arr.copy_from_slice(&vec);
    Some(arr)
}

/// Encode bytes as base58 and truncate/pad to 32 bytes.
/// Convenience for working with `[u8; 32]` (Pubkey, Hash).
pub fn encode_32(bytes: &[u8; 32]) -> String {
    encode(bytes)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_empty() {
        assert_eq!(decode("").unwrap(), b"");
    }

    #[test]
    fn roundtrip_known() {
        let original = b"hello world";
        let enc = encode(original);
        let dec = decode(&enc).unwrap();
        assert_eq!(dec, original);
    }

    #[test]
    fn roundtrip_pubkey_sized() {
        let original = [42u8; 32];
        let enc = encode(&original);
        let dec = decode_array::<32>(&enc).unwrap();
        assert_eq!(dec, original);
    }

    #[test]
    fn roundtrip_solana_pubkey() {
        // Real USDC mint address
        let usdc_mint = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
        let decoded = decode(usdc_mint).unwrap();
        assert_eq!(decoded.len(), 32);
        let encoded = encode(&decoded);
        assert_eq!(encoded, usdc_mint);
    }

    #[test]
    fn roundtrip_zero_pubkey() {
        let zero_key = [0u8; 32];
        let enc = encode(&zero_key);
        // 32 zero bytes → 32 leading "1"s in base58
        assert_eq!(enc, "11111111111111111111111111111111");
        let dec = decode_array::<32>(&enc).unwrap();
        assert_eq!(dec, zero_key);
    }

    #[test]
    fn invalid_char() {
        assert!(decode("0OIl").is_none()); // '0', 'O', 'I', 'l' not in alphabet
    }

    #[test]
    fn encode_known_values() {
        assert_eq!(encode(&[]), "");
        assert_eq!(encode(&[0x00]), "1");
        assert_eq!(encode(&[0x00, 0x00]), "11");
        assert_eq!(encode(&[0x61]), "2g");
    }

    #[test]
    fn decode_array_wrong_size() {
        let enc = encode(&[1u8; 20]);
        assert!(decode_array::<32>(&enc).is_none()); // 20 != 32
    }
}

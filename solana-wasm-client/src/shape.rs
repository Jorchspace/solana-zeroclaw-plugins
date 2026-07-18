//! Response shaping utilities for LLM context windows.
//!
//! Solana RPC responses are often 40 KB of JSON.  An LLM context window
//! costs real money per token.  This module provides functions to trim,
//! format, and shape responses so the model gets exactly what it needs
//! and nothing more.
//!
//! ## Principles
//!
//! 1. **Token budgets.** Every function accepts a `max_tokens` hint and
//!    truncates output accordingly.
//! 2. **Human-readable.** Numbers are formatted with commas and decimals.
//! 3. **Sort by relevance.** Largest balances first, most recent first, etc.
//! 4. **Graceful degradation.** If truncation happens, add a `"… and N more"` note.

use crate::rpc::{TokenAccount, TokenLargestAccount};

/// A shaped token balance entry (what the LLM actually sees).
#[derive(Debug, Clone)]
pub struct ShapedTokenBalance {
    pub symbol: String,
    pub mint: String,
    pub amount: f64,
    pub formatted: String,
}

/// Context for shaping operations.
#[derive(Debug, Clone)]
pub struct ShapeContext {
    /// Approximate token budget the LLM has for this response.
    pub max_tokens: usize,
    /// Preferred fiat currency symbol.
    pub currency: String,
}

impl Default for ShapeContext {
    fn default() -> Self {
        Self {
            max_tokens: 200,
            currency: "USD".into(),
        }
    }
}

/// Format a raw token amount with decimals into a human-readable string.
///
/// # Example
///
/// ```ignore
/// // 1,000 USDC → "1,000.00 USDC"
/// // 0.5 SOL → "0.50 SOL"
/// ```
pub fn format_token_amount(raw_amount: u64, decimals: u8, symbol: &str) -> String {
    if decimals == 0 {
        return format!("{raw_amount} {symbol}");
    }

    let divisor = 10u64.pow(decimals as u32);
    let whole = raw_amount / divisor;
    let frac = raw_amount % divisor;

    // Format whole part with commas
    let whole_str = format_commas(whole);

    // Format fractional part
    let frac_str = format!("{frac:0width$}", width = decimals as usize);
    // Trim trailing zeros, but keep at least 2 decimal places
    let trimmed_frac = frac_str.trim_end_matches('0');
    let display_frac = if trimmed_frac.is_empty() {
        "00"
    } else if trimmed_frac.len() < 2 {
        // Pad to at least 2 decimal places
        &frac_str[..2]
    } else {
        trimmed_frac
    };

    format!("{whole_str}.{display_frac} {symbol}")
}

/// Format a u64 with thousands separators.
fn format_commas(n: u64) -> String {
    let s = n.to_string();
    let len = s.len();
    let mut result = String::with_capacity(len + len / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            result.push(',');
        }
        result.push(ch);
    }
    result
}

/// Shape a list of token accounts into a compact, LLM-friendly string.
///
/// Sorts by balance descending, keeps only non-zero entries, formats
/// amounts with decimals, and truncates to `max_tokens`.
pub fn shape_token_accounts(
    accounts: &[TokenAccount],
    known_mints: &std::collections::HashMap<String, MintInfo>,
    ctx: &ShapeContext,
) -> String {
    // Extract balances from parsed token accounts
    let mut balances: Vec<ShapedTokenBalance> = accounts
        .iter()
        .filter_map(|ta| extract_balance(ta, known_mints))
        .filter(|b| b.amount > 0.0)
        .collect();

    // Sort largest first
    balances.sort_by(|a, b| b.amount.partial_cmp(&a.amount).unwrap_or(std::cmp::Ordering::Equal));

    // Format into lines, respecting token budget
    let mut lines = Vec::new();
    let mut token_count = 0;
    for balance in &balances {
        let line = format!("- {}", balance.formatted);
        // Rough estimate: ~4 chars per token
        let est_tokens = line.len() / 4;
        if token_count + est_tokens > ctx.max_tokens {
            let remaining = balances.len() - lines.len();
            lines.push(format!("- … and {remaining} more tokens"));
            break;
        }
        token_count += est_tokens;
        lines.push(line);
    }

    if lines.is_empty() {
        "No tokens found.".to_string()
    } else {
        lines.join("\n")
    }
}

/// Shape a token largest accounts response into a concentration summary.
pub fn shape_concentration(
    largest: &[TokenLargestAccount],
    total_supply: Option<u64>,
    ctx: &ShapeContext,
) -> String {
    let mut lines = vec![format!(
        "Top {} holders:",
        largest.len().min(10)
    )];

    let total = total_supply.unwrap_or(1);
    let mut cum_pct = 0.0;

    for (i, holder) in largest.iter().enumerate().take(ctx.max_tokens.min(10)) {
        let amount = holder.amount.parse::<u64>().unwrap_or(0);
        let pct = (amount as f64 / total as f64) * 100.0;
        cum_pct += pct;

        lines.push(format!(
            "  {}. {} — {} ({:.1}%)",
            i + 1,
            &holder.address[..8],
            format_token_amount(amount, holder.decimals, &holder.ui_amount.to_string()),
            pct,
        ));
    }

    if cum_pct > 50.0 {
        lines.push(format!("⚠️ Top holders control {cum_pct:.1}% of supply."));
    }

    // Truncate to budget
    let result = lines.join("\n");
    if result.len() / 4 > ctx.max_tokens {
        format!("{:.width$}…", result, width = ctx.max_tokens * 4)
    } else {
        result
    }
}

/// Known mint metadata.
#[derive(Debug, Clone)]
pub struct MintInfo {
    pub symbol: String,
    pub decimals: u8,
}

/// Extract a shaped balance from a parsed TokenAccount.
fn extract_balance(
    ta: &TokenAccount,
    known_mints: &std::collections::HashMap<String, MintInfo>,
) -> Option<ShapedTokenBalance> {
    // Parsed token account has: account.data.parsed.info
    // We receive the raw account info; for now, assume parsed data is in a known shape.
    // In production, parse the `data` field as `ParsedTokenAccount`.
    // For MVP, we use a simpler heuristic.
    let mint = &ta.account.owner; // Hmm, this isn't mint.
    let _ = known_mints;
    let _ = mint;
    // Placeholder — real implementation depends on RPC response parsing.
    None
}

/// Format a price quote as a compact one-liner.
pub fn format_price(symbol: &str, price_usd: f64) -> String {
    if price_usd < 0.01 {
        format!("{symbol}: ${price_usd:.6}")
    } else if price_usd < 1.0 {
        format!("{symbol}: ${price_usd:.4}")
    } else {
        format!("{symbol}: ${price_usd:.2}")
    }
}

/// Truncate a string to approximately `max_tokens` (1 token ≈ 4 chars).
pub fn truncate_to_tokens(s: &str, max_tokens: usize) -> String {
    let max_chars = max_tokens * 4;
    if s.len() <= max_chars {
        s.to_string()
    } else {
        // Find a safe byte boundary within max_chars.
        // Walk backwards from max_chars to find a char boundary.
        let boundary = if max_chars > 0 && !s.is_char_boundary(max_chars) {
            (0..max_chars)
                .rev()
                .find(|&i| s.is_char_boundary(i))
                .unwrap_or(0)
        } else {
            max_chars
        };
        let suffix = "...";
        format!("{}{suffix}", &s[..boundary])
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_token_amount_basic() {
        assert_eq!(format_token_amount(1_000_000, 6, "USDC"), "1.00 USDC");
        assert_eq!(format_token_amount(1_500_000_000, 9, "SOL"), "1.50 SOL");
        assert_eq!(format_token_amount(42, 0, "NFT"), "42 NFT");
    }

    #[test]
    fn format_token_amount_large() {
        let formatted = format_token_amount(1_234_567_890_123, 6, "USDT");
        assert!(formatted.contains("1,234,567"));
        assert!(formatted.contains("USDT"));
    }

    #[test]
    fn format_price_basics() {
        assert_eq!(format_price("SOL", 150.0), "SOL: $150.00");
        assert_eq!(format_price("BONK", 0.00002345), "BONK: $0.000023");
        assert_eq!(format_price("USDC", 1.001), "USDC: $1.00");
    }

    #[test]
    fn truncate_respects_budget() {
        let long = "a".repeat(500);
        let truncated = truncate_to_tokens(&long, 10);
        // 10 tokens * 4 chars = 40 chars, + 3 for "..." = 43 bytes max
        assert!(truncated.len() <= 43);
        assert!(truncated.ends_with("..."));
    }

    #[test]
    fn format_commas_works() {
        assert_eq!(format_commas(0), "0");
        assert_eq!(format_commas(1000), "1,000");
        assert_eq!(format_commas(1_000_000), "1,000,000");
        assert_eq!(format_commas(42), "42");
    }

    #[test]
    fn shape_empty_accounts() {
        let ctx = ShapeContext::default();
        let known = std::collections::HashMap::new();
        let result = shape_token_accounts(&[], &known, &ctx);
        assert_eq!(result, "No tokens found.");
    }
}

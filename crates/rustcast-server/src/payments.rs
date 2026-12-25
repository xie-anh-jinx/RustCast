//! Phase 18B: Hybrid Payment Verification Engine
//!
//! - Web3 EVM On-Chain TX Verification (`eth_getTransactionReceipt` via `RUSTCAST_EVM_RPC_URL`)
//! - Web3 Solana On-Chain Signature Verification (`getSignatureStatuses` via `RUSTCAST_SOLANA_RPC_URL`)
//! - Midtrans Core API Dynamic QRIS Charge + SHA-512 Webhook Signature Verification

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};

/// Result of verifying an on-chain Web3 transaction.
#[derive(Debug, Clone, Serialize)]
pub struct OnChainVerifyResult {
    pub verified: bool,
    pub mode: &'static str,
    pub detail: String,
}

/// Validates EVM transaction hash format (`0x` + 64 hex chars).
pub fn is_valid_evm_tx_hash(tx_hash: &str) -> bool {
    let s = tx_hash.trim();
    s.len() == 66
        && (s.starts_with("0x") || s.starts_with("0X"))
        && s[2..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Validates Solana base58 signature format (64..=100 base58 chars).
pub fn is_valid_solana_signature(sig: &str) -> bool {
    let s = sig.trim();
    (64..=100).contains(&s.len())
        && s.chars().all(|c| {
            matches!(
                c,
                '1'..='9' | 'A'..='H' | 'J'..='N' | 'P'..='Z' | 'a'..='k' | 'm'..='z'
            )
        })
}

/// Verifies an EVM transaction hash via `eth_getTransactionReceipt` when `RUSTCAST_EVM_RPC_URL` is configured.
/// If `RUSTCAST_EVM_RPC_URL` is not set, validates format when a hash is provided.
pub async fn verify_evm_tx(
    client: &reqwest::Client,
    tx_hash: &str,
) -> Result<OnChainVerifyResult, String> {
    let hash = tx_hash.trim();
    if !is_valid_evm_tx_hash(hash) {
        return Err("invalid EVM tx_hash format (expected 0x + 64 hex characters)".into());
    }

    let Ok(rpc_url) = std::env::var("RUSTCAST_EVM_RPC_URL") else {
        return Ok(OnChainVerifyResult {
            verified: false,
            mode: "format_only",
            detail: "RUSTCAST_EVM_RPC_URL not set; verified hash format only".into(),
        });
    };
    if rpc_url.trim().is_empty() {
        return Ok(OnChainVerifyResult {
            verified: false,
            mode: "format_only",
            detail: "RUSTCAST_EVM_RPC_URL empty; verified hash format only".into(),
        });
    }

    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "eth_getTransactionReceipt",
        "params": [hash]
    });

    let resp = client
        .post(rpc_url.trim())
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("EVM RPC request failed: {e}"))?;

    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("invalid EVM RPC JSON response: {e}"))?;

    let Some(receipt) = json.get("result").filter(|v| !v.is_null()) else {
        return Err("EVM transaction receipt not found on-chain yet".into());
    };

    let status = receipt
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if status != "0x1" {
        return Err(format!("EVM transaction reverted or failed (status={status})"));
    }

    Ok(OnChainVerifyResult {
        verified: true,
        mode: "evm_rpc",
        detail: "confirmed on-chain (status=0x1)".into(),
    })
}

/// Verifies a Solana transaction signature via `getSignatureStatuses` when `RUSTCAST_SOLANA_RPC_URL` is set.
pub async fn verify_solana_tx(
    client: &reqwest::Client,
    signature: &str,
) -> Result<OnChainVerifyResult, String> {
    let sig = signature.trim();
    if !is_valid_solana_signature(sig) {
        return Err("invalid Solana transaction signature format".into());
    }

    let Ok(rpc_url) = std::env::var("RUSTCAST_SOLANA_RPC_URL") else {
        return Ok(OnChainVerifyResult {
            verified: false,
            mode: "format_only",
            detail: "RUSTCAST_SOLANA_RPC_URL not set; verified signature format only".into(),
        });
    };
    if rpc_url.trim().is_empty() {
        return Ok(OnChainVerifyResult {
            verified: false,
            mode: "format_only",
            detail: "RUSTCAST_SOLANA_RPC_URL empty; verified signature format only".into(),
        });
    }

    let body = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "getSignatureStatuses",
        "params": [[sig], { "searchTransactionHistory": true }]
    });

    let resp = client
        .post(rpc_url.trim())
        .json(&body)
        .send()
        .await
        .map_err(|e| format!("Solana RPC request failed: {e}"))?;

    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("invalid Solana RPC JSON response: {e}"))?;

    let status_obj = json
        .pointer("/result/value/0")
        .filter(|v| !v.is_null())
        .ok_or_else(|| "Solana signature not found on-chain yet".to_string())?;

    if !status_obj
        .get("err")
        .map(|v| v.is_null())
        .unwrap_or(true)
    {
        return Err("Solana transaction failed on-chain".into());
    }

    let conf = status_obj
        .get("confirmationStatus")
        .and_then(|v| v.as_str())
        .unwrap_or("processed");
    if conf != "confirmed" && conf != "finalized" {
        return Err(format!("Solana transaction not yet confirmed (status={conf})"));
    }

    Ok(OnChainVerifyResult {
        verified: true,
        mode: "solana_rpc",
        detail: format!("confirmed on-chain (confirmationStatus={conf})"),
    })
}

/// Computes Midtrans webhook SHA-512 signature: `SHA512(order_id + status_code + gross_amount + server_key)`.
pub fn compute_midtrans_signature(
    order_id: &str,
    status_code: &str,
    gross_amount: &str,
    server_key: &str,
) -> String {
    let mut hasher = Sha512::new();
    hasher.update(order_id.as_bytes());
    hasher.update(status_code.as_bytes());
    hasher.update(gross_amount.as_bytes());
    hasher.update(server_key.as_bytes());
    hex::encode(hasher.finalize())
}

/// Verifies a Midtrans notification `signature_key` in constant-ish time.
pub fn verify_midtrans_signature(
    order_id: &str,
    status_code: &str,
    gross_amount: &str,
    server_key: &str,
    provided_signature: &str,
) -> bool {
    let expected = compute_midtrans_signature(order_id, status_code, gross_amount, server_key);
    expected.eq_ignore_ascii_case(provided_signature.trim())
}

/// Midtrans Core API dynamic QRIS charge response returned to the client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QrisCheckoutResponse {
    pub order_id: String,
    pub mode: String,
    pub amount_idr: u64,
    pub platform_fee_idr: f64,
    pub recipient_net_idr: f64,
    pub qr_url: Option<String>,
    pub qr_string: Option<String>,
    pub tip_id: u64,
    pub webhook_url: String,
}

/// Creates a live Midtrans Core API QRIS charge when `RUSTCAST_MIDTRANS_SERVER_KEY` is configured.
/// Returns `Ok(Some((qr_url, qr_string)))` when Midtrans is active, or `Ok(None)` in local demo mode.
pub async fn create_midtrans_qris_charge(
    client: &reqwest::Client,
    order_id: &str,
    gross_amount_idr: u64,
    item_name: &str,
) -> Result<Option<(Option<String>, Option<String>)>, String> {
    let Ok(server_key) = std::env::var("RUSTCAST_MIDTRANS_SERVER_KEY") else {
        return Ok(None);
    };
    let key = server_key.trim();
    if key.is_empty() {
        return Ok(None);
    }

    let is_sandbox = std::env::var("RUSTCAST_MIDTRANS_SANDBOX")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(true);
    let endpoint = if is_sandbox {
        "https://api.sandbox.midtrans.com/v2/charge"
    } else {
        "https://api.midtrans.com/v2/charge"
    };

    let auth_header = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{key}:"))
    );

    let payload = serde_json::json!({
        "payment_type": "qris",
        "transaction_details": {
            "order_id": order_id,
            "gross_amount": gross_amount_idr
        },
        "item_details": [{
            "id": order_id,
            "price": gross_amount_idr,
            "quantity": 1,
            "name": item_name.chars().take(50).collect::<String>()
        }],
        "qris": {
            "acquirer": "gopay"
        }
    });

    let resp = client
        .post(endpoint)
        .header("Authorization", auth_header)
        .header("Accept", "application/json")
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("Midtrans QRIS charge request failed: {e}"))?;

    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("invalid Midtrans response JSON: {e}"))?;

    let status_code = json
        .get("status_code")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if status_code != "201" && status_code != "200" {
        let msg = json
            .get("status_message")
            .and_then(|v| v.as_str())
            .unwrap_or("Midtrans QRIS charge rejected");
        return Err(format!("Midtrans error ({status_code}): {msg}"));
    }

    let qr_url = json
        .get("actions")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|a| a.get("name").and_then(|n| n.as_str()) == Some("generate-qr-code"))
                .and_then(|a| a.get("url").and_then(|u| u.as_str()))
        })
        .map(str::to_string);

    let qr_string = json
        .get("qr_string")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    Ok(Some((qr_url, qr_string)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_evm_and_solana_tx_formats() {
        assert!(is_valid_evm_tx_hash(
            "0x0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        ));
        assert!(!is_valid_evm_tx_hash("0x1234"));
        assert!(!is_valid_evm_tx_hash("not-a-hash"));

        assert!(is_valid_solana_signature(
            "5VERv8NMvzbJMEkV8xnrLkEaWRtSz9CosKDYjCJjBRnbJLgp8uirBgmQpjKhoR4tjF3ZpRzrFmBV6UjKdiSZkQUW"
        ));
        assert!(!is_valid_solana_signature("short"));
        assert!(!is_valid_solana_signature("0OIl_invalid_base58_chars_0000000000000000000000000000000000000000000"));
    }

    #[test]
    fn verifies_midtrans_sha512_signature() {
        let sig = compute_midtrans_signature("RCTIP-rustcast-1", "200", "25000.00", "SB-Mid-server-TEST");
        assert_eq!(sig.len(), 128);
        assert!(verify_midtrans_signature(
            "RCTIP-rustcast-1",
            "200",
            "25000.00",
            "SB-Mid-server-TEST",
            &sig
        ));
        assert!(!verify_midtrans_signature(
            "RCTIP-rustcast-1",
            "200",
            "25000.00",
            "WRONG-KEY",
            &sig
        ));
    }
}

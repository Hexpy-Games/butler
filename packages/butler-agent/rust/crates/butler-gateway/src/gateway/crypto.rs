//! Small keyed-hash primitives shared by the gateway's signed tokens:
//! HMAC-SHA256 (RFC 2104), constant-time comparison and random secrets.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const BLOCK_SIZE: usize = 64;

/// HMAC-SHA256 of `payload` under `key`.
pub(crate) fn hmac_sha256(key: &[u8], payload: &[u8]) -> [u8; 32] {
    let mut block = [0_u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.map(|byte| byte ^ 0x36));
    inner.update(payload);
    let mut outer = Sha256::new();
    outer.update(block.map(|byte| byte ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

/// URL-safe base64 (no padding) HMAC-SHA256 of `payload` under `key`.
pub(crate) fn hmac_sha256_base64(key: &[u8], payload: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(hmac_sha256(key, payload))
}

/// Compares two secrets without an early exit on the first differing byte.
pub(crate) fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len() && bool::from(left.ct_eq(right))
}

/// 32 bytes from the operating system's random source (three v4 UUIDs, 366
/// random bits, condensed by SHA-256 so every output bit is uniform).
pub(crate) fn random_bytes() -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(uuid::Uuid::new_v4().as_bytes());
    digest.update(uuid::Uuid::new_v4().as_bytes());
    digest.update(uuid::Uuid::new_v4().as_bytes());
    digest.finalize().into()
}

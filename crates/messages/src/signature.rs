//! Signatures under texts. Each purpose has its own first line, so that a signature
//! for one purpose is useless for any other.

use anyhow::{Context, Result};
use iroh_base::{PublicKey, SecretKey, Signature};

/// The signature in hex.
pub fn sign(key: &SecretKey, purpose: &str, text: &str) -> String {
    let signature = key.sign(format!("{purpose}\n{text}").as_bytes());
    signature
        .to_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn verify(key: &PublicKey, purpose: &str, text: &str, signature: &str) -> Result<()> {
    let signature = from_hex(signature).context("the signature is damaged")?;
    key.verify(format!("{purpose}\n{text}").as_bytes(), &signature)
        .context("the signature is wrong")
}

fn from_hex(text: &str) -> Option<Signature> {
    if text.len() != 2 * Signature::LENGTH || !text.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok();
    let bytes: Vec<u8> = (0..Signature::LENGTH).map(byte).collect::<Option<_>>()?;
    Signature::try_from(bytes.as_slice()).ok()
}

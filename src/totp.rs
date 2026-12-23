//! Authenticator codes (TOTP, RFC 6238). Works with any standard authenticator app.

use crate::crypto::random_bytes;
use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use std::time::{SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;

pub const PERIOD: i64 = 30;
const DRIFT: i64 = 1;

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs() as i64)
}

pub fn new_secret() -> String {
    BASE32_NOPAD.encode(&random_bytes::<20>())
}

pub fn code(secret: &str, step: i64) -> Option<String> {
    let key = BASE32_NOPAD.decode(secret.to_uppercase().as_bytes()).ok()?;
    let mut mac = Hmac::<Sha1>::new_from_slice(&key).ok()?;
    mac.update(&(step as u64).to_be_bytes());
    let sum = mac.finalize().into_bytes();
    let offset = (sum[sum.len() - 1] & 0x0f) as usize;
    let value = u32::from_be_bytes(sum[offset..offset + 4].try_into().ok()?) & 0x7fff_ffff;
    Some(format!("{:06}", value % 1_000_000))
}

/// Returns the time step the code belongs to, so it can't be used a second time.
pub fn verify(secret: &str, typed: &str) -> Option<i64> {
    let typed: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    if typed.len() != 6 {
        return None;
    }
    let current = now() / PERIOD;
    (current - DRIFT..=current + DRIFT)
        .find(|&step| code(secret, step).is_some_and(|expected| bool::from(expected.as_bytes().ct_eq(typed.as_bytes()))))
}

fn escape(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

pub fn link_address(secret: &str, account: &str) -> String {
    format!(
        "otpauth://totp/DPLocker:{}?secret={secret}&issuer=DPLocker&algorithm=SHA1&digits=6&period={PERIOD}",
        escape(account)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_rfc_6238_examples() {
        let secret = BASE32_NOPAD.encode(b"12345678901234567890");
        for (time, expected) in [(59, "287082"), (1111111109, "081804"), (1234567890, "005924"), (20000000000, "353130")] {
            assert_eq!(code(&secret, time / PERIOD).unwrap(), expected);
        }
    }

    #[test]
    fn accepts_only_nearby_codes() {
        let (secret, step) = (new_secret(), now() / PERIOD);
        let typed = code(&secret, step).unwrap();
        assert!(verify(&secret, &format!(" {} {} ", &typed[..3], &typed[3..])).is_some());
        assert_eq!(verify(&secret, &code(&secret, step - 20).unwrap()), None);
        assert_eq!(verify(&secret, "12345"), None);
    }
}

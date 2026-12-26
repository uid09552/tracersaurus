//! The signing secrets and signatures of webhooks (ADR 0028). A secret is not
//! stored: it is derived from the operator's `webhook_signing_key`, so a database leak does
//! not reveal it, and changing the key changes every secret.

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use tracersaurus_application::webhooks::{SigningSecret, SigningSecrets};
use tracersaurus_domain::TenantId;

use crate::config::Config;

/// Shortest accepted signing key, in bytes.
pub const KEY_BYTES_MIN: usize = 32;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// What the derived bytes are for, so that the key signs nothing else by chance.
const PURPOSE: &[u8] = b"tracersaurus-webhook-v1";

/// Standard base64 with padding; `None` for anything else.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let padding = text.len() - text.trim_end_matches('=').len();
    if !text.len().is_multiple_of(4) || padding > 2 {
        return None;
    }
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0u32, 0u32);
    for c in text[..text.len() - padding].bytes() {
        let value = ALPHABET.iter().position(|a| *a == c)?;
        bits = (bits << 6 | u32::try_from(value).ok()?) & 0xFFFF;
        held += 6;
        if held >= 8 {
            held -= 8;
            bytes.push(u8::try_from(bits >> held & 0xFF).ok()?);
        }
    }
    // The bits that fill the last character are zero.
    (bits & ((1 << held) - 1) == 0).then_some(bytes)
}

fn base64_encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk
            .iter()
            .enumerate()
            .fold(0u32, |g, (i, b)| g | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                let index = (group >> (18 - 6 * i) & 0x3F) as usize;
                text.push(char::from(ALPHABET[index]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// The `webhook-signature` header of the Standard Webhooks convention: `v1,` and
/// the base64 HMAC-SHA256 of `id.timestamp.body` under the secret's bytes.
/// `None` for a secret that is not `whsec_` and base64.
pub fn signature(secret: &SigningSecret, id: &str, timestamp: u64, body: &[u8]) -> Option<String> {
    let key = base64_decode(secret.expose().strip_prefix("whsec_")?)?;
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).ok()?;
    mac.update(format!("{id}.{timestamp}.").as_bytes());
    mac.update(body);
    Some(format!(
        "v1,{}",
        base64_encode(&mac.finalize().into_bytes())
    ))
}

/// Derives the signing secrets from the operator's key.
pub struct DerivedSecrets {
    key: Option<Vec<u8>>,
}

impl DerivedSecrets {
    /// `key` is the decoded `webhook_signing_key`, if one is configured.
    pub fn new(key: Option<Vec<u8>>) -> Self {
        Self { key }
    }

    pub fn from_config(config: &Config) -> Self {
        Self::new(
            config
                .webhook_signing_key
                .as_ref()
                .and_then(|secret| base64_decode(secret.expose())),
        )
    }
}

impl SigningSecrets for DerivedSecrets {
    fn secret(&self, tenant: &TenantId, webhook_id: &str) -> Option<SigningSecret> {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.key.as_deref()?).ok()?;
        for part in [PURPOSE, tenant.as_str().as_bytes(), webhook_id.as_bytes()] {
            mac.update(part);
        }
        let derived = mac.finalize().into_bytes();
        Some(SigningSecret::new(format!(
            "whsec_{}",
            base64_encode(&derived)
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
    const GLOBEX: &str = "11111111-2222-4333-8444-555555555555";
    const HOOK: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";

    fn bytes() -> Vec<u8> {
        (0..32).collect()
    }

    #[test]
    fn base64_is_read_strictly() {
        assert_eq!(
            base64_decode("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="),
            Some(bytes())
        );
        for (text, decoded) in [("", ""), ("Zg==", "f"), ("Zm8=", "fo"), ("Zm9v", "foo")] {
            assert_eq!(
                base64_decode(text),
                Some(decoded.as_bytes().to_vec()),
                "{text}"
            );
        }
        for bad in [
            "Zg", "Zg=", "Z===", "Zm9v!", "Zm 9v", "Zg==Zg==", "-_-_", "Zh==",
        ] {
            assert_eq!(base64_decode(bad), None, "{bad}");
        }
    }

    /// REQ-WHK-005: the published example of Standard Webhooks.
    #[test]
    fn req_whk_005_a_signature_follows_standard_webhooks() {
        let secret = SigningSecret::new("whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw".to_owned());
        assert_eq!(
            signature(
                &secret,
                "msg_p5jXN8AQM9LWM0D4loKWxJek",
                1_614_265_330,
                br#"{"test": 2432232314}"#,
            )
            .as_deref(),
            Some("v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=")
        );
    }

    /// REQ-WHK-002. The expected value was computed apart, with Python's `hmac`,
    /// over `tracersaurus-webhook-v1`, the tenant ID and the webhook ID.
    #[test]
    fn req_whk_002_a_secret_is_derived_from_the_key_the_tenant_and_the_webhook() {
        let secrets = DerivedSecrets::new(Some(bytes()));
        let tenant = TenantId::new(ACME).unwrap();
        let secret = secrets.secret(&tenant, HOOK).unwrap();
        assert_eq!(
            secret.expose(),
            "whsec_rfy6802VyLAijTZ1w2D2Bm0zgYoHTWOzGnuMjdrYeHY="
        );
        let other = TenantId::new(GLOBEX).unwrap();
        assert_ne!(secrets.secret(&other, HOOK).unwrap(), secret);
        assert_ne!(secrets.secret(&tenant, GLOBEX).unwrap(), secret);
        let rotated = DerivedSecrets::new(Some(vec![9; 32]));
        assert_ne!(rotated.secret(&tenant, HOOK).unwrap(), secret);
        assert!(DerivedSecrets::new(None).secret(&tenant, HOOK).is_none());
    }
}

//! The shape of an API key (task T4.3, ADR 0007): `trsk_<id>_<secret>`.
//!
//! The `id` is 12 characters of lowercase base32 (60 random bits) and public;
//! the `secret` is 32 random bytes in uppercase base32 without padding (52
//! characters). Secret scanners can match `trsk_[a-z2-7]{12}_[A-Z2-7]{52}`.

pub const KEY_PREFIX: &str = "trsk_";
pub const ID_LEN: usize = 12;
pub const SECRET_LEN: usize = 52;

const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// RFC 4648 base32 without padding, upper case.
pub fn base32(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in bytes {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(ALPHABET[((buffer >> bits) & 31) as usize]));
        }
    }
    if bits > 0 {
        out.push(char::from(ALPHABET[((buffer << (5 - bits)) & 31) as usize]));
    }
    out
}

/// The parts of a key, or `None` if the text has not exactly this shape.
pub fn parse_api_key(text: &str) -> Option<(&str, &str)> {
    let rest = text.strip_prefix(KEY_PREFIX)?;
    let (id, secret) = rest.split_once('_')?;
    let id_ok = id.len() == ID_LEN && id.bytes().all(|b| matches!(b, b'a'..=b'z' | b'2'..=b'7'));
    let secret_ok = secret.len() == SECRET_LEN
        && secret
            .bytes()
            .all(|b| matches!(b, b'A'..=b'Z' | b'2'..=b'7'));
    (id_ok && secret_ok).then_some((id, secret))
}

/// The only part of a key that appears in lists and logs: `trsk_<id>`.
pub fn key_prefix(id: &str) -> String {
    format!("{KEY_PREFIX}{id}")
}

/// The full key shown once at creation.
pub fn format_api_key(id: &str, secret: &str) -> String {
    format!("{KEY_PREFIX}{id}_{secret}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base32_matches_the_rfc_vectors() {
        assert_eq!(base32(b""), "");
        assert_eq!(base32(b"f"), "MY");
        assert_eq!(base32(b"fo"), "MZXQ");
        assert_eq!(base32(b"foo"), "MZXW6");
        assert_eq!(base32(b"foob"), "MZXW6YQ");
        assert_eq!(base32(b"fooba"), "MZXW6YTB");
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
    }

    #[test]
    fn a_secret_of_32_bytes_is_52_characters_and_an_id_of_60_bits_is_12() {
        assert_eq!(base32(&[0xAB; 32]).len(), SECRET_LEN);
        assert_eq!(base32(&[0xAB; 8]).len(), 13);
    }

    fn key() -> String {
        format_api_key("abcdefghijk2", &"A".repeat(SECRET_LEN))
    }

    #[test]
    fn a_well_formed_key_is_split_and_the_prefix_hides_the_secret() {
        let text = key();
        assert_eq!(
            parse_api_key(&text),
            Some(("abcdefghijk2", "A".repeat(SECRET_LEN).as_str()))
        );
        assert_eq!(key_prefix("abcdefghijk2"), "trsk_abcdefghijk2");
    }

    #[test]
    fn anything_else_is_not_a_key() {
        let text = key();
        for bad in [
            String::new(),
            "trsk_".to_owned(),
            text.replacen("trsk_", "trsx_", 1),
            text[..text.len() - 1].to_owned(),
            format!("{text}A"),
            text.replacen('_', "-", 2),
            text.replace("abcdefghijk2", "ABCDEFGHIJK2"),
            text.replace("abcdefghijk2", "abcdefghijk1"),
            format!("{} ", text),
            format!("{}\u{e9}", &text[..text.len() - 1]),
        ] {
            assert!(parse_api_key(&bad).is_none(), "{bad:?}");
        }
    }
}

//! Token verification against a fake key source and a fixed clock (task T1.5,
//! REQ-AUTH-001, 002, 007, 008): every rule of design section 4 that decides
//! whether a token is valid.

use std::{
    future::Future,
    io,
    pin::Pin,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};

use jsonwebtoken::{Algorithm, EncodingKey, Header, jwk::JwkSet};
use serde_json::{Value, json};
use tracersaurus_application::{auth::AuthError, ports::Clock, ports::TokenVerifier};
use tracersaurus_infrastructure::jwt::{JwtSettings, JwtVerifier, KeyFetchError, KeySource};
use tracing::Instrument;
use tracing_subscriber::fmt::MakeWriter;

const NOW: u64 = 1_800_000_000;
const ISS: &str = "https://idp.example.test";
const AUD: &str = "tracersaurus";

// Two P-256 test keys (PKCS#8 DER, base64) and their public coordinates.
const KEY_A: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgbX3Wvp3g1MztLMIW5ulWot2tq1wS+NyzRH+vJhjEhkihRANCAARC1PYL+u89IzHtGlz9vpV8Z6WTP2tGyE0PcHOrl5g7tQHE7joyj6FWNWhmTz3NNwDQdfhLRGOLrN1GCVYSTS+E";
const A_X: &str = "QtT2C_rvPSMx7Rpc_b6VfGelkz9rRshND3Bzq5eYO7U";
const A_Y: &str = "AcTuOjKPoVY1aGZPPc03ANB1-EtEY4us3UYJVhJNL4Q";
const KEY_B: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg7VlluhTAyd2WdIVF1+/YZJ+z3KtI0T9LbdCKWRz94FWhRANCAATohYYCuU7kgpEkAlOkePi6b5uLtAZ66jOvlRIXSj9zSaw5d4v7tLyt2TupcOJL5IcGbeRkPI1q4F4RxFlxWNmq";
const B_X: &str = "6IWGArlO5IKRJAJTpHj4um-bi7QGeuozr5USF0o_c0k";
const B_Y: &str = "rDl3i_u0vK3ZO6lw4kvkhwZt5GQ8jWrgXhHEWXFY2ao";

fn jwk(kid: &str, x: &str, y: &str) -> Value {
    json!({"kty": "EC", "crv": "P-256", "kid": kid, "x": x, "y": y, "use": "sig", "alg": "ES256"})
}

fn der(base64: &str) -> Vec<u8> {
    // A tiny base64 decoder, so the test needs no extra crate.
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in base64.bytes().filter(|c| *c != b'=') {
        let v = table.iter().position(|t| *t == c).unwrap_or(0) as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

fn sign(key: &str, kid: Option<&str>, claims: &Value) -> String {
    let mut header = Header::new(Algorithm::ES256);
    header.kid = kid.map(str::to_owned);
    jsonwebtoken::encode(&header, claims, &EncodingKey::from_ec_der(&der(key))).unwrap_or_default()
}

fn claims(adjust: impl FnOnce(&mut Value)) -> Value {
    let mut claims = json!({
        "iss": ISS, "aud": AUD, "sub": "alice",
        "iat": NOW - 60, "nbf": NOW - 60, "exp": NOW + 600,
        "tenant": "acme", "roles": ["user"],
    });
    adjust(&mut claims);
    claims
}

struct Source {
    keys: Mutex<Value>,
    fetches: AtomicUsize,
    down: AtomicBool,
}

impl Source {
    fn new(keys: Vec<Value>) -> Arc<Self> {
        Arc::new(Self {
            keys: Mutex::new(json!({ "keys": keys })),
            fetches: AtomicUsize::new(0),
            down: AtomicBool::new(false),
        })
    }
    fn fetches(&self) -> usize {
        self.fetches.load(Ordering::SeqCst)
    }
    fn rotate(&self, keys: Vec<Value>) {
        if let Ok(mut current) = self.keys.lock() {
            *current = json!({ "keys": keys });
        }
    }
}

impl KeySource for Source {
    fn fetch(&self) -> Pin<Box<dyn Future<Output = Result<JwkSet, KeyFetchError>> + Send + '_>> {
        Box::pin(async move {
            self.fetches.fetch_add(1, Ordering::SeqCst);
            if self.down.load(Ordering::SeqCst) {
                return Err(KeyFetchError);
            }
            let keys = self.keys.lock().map_err(|_| KeyFetchError)?.clone();
            serde_json::from_value(keys).map_err(|_| KeyFetchError)
        })
    }
}

struct Time(Mutex<u64>);

impl Time {
    fn advance(&self, secs: u64) {
        if let Ok(mut now) = self.0.lock() {
            *now += secs;
        }
    }
}

impl Clock for Time {
    fn now(&self) -> SystemTime {
        let secs = self.0.lock().map(|n| *n).unwrap_or(0);
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
    }
}

struct Rig {
    verifier: JwtVerifier,
    source: Arc<Source>,
    time: Arc<Time>,
}

fn rig() -> Rig {
    rig_with(vec![jwk("a", A_X, A_Y)], Duration::from_secs(3600))
}

fn rig_with(keys: Vec<Value>, max_lifetime: Duration) -> Rig {
    let source = Source::new(keys);
    let time = Arc::new(Time(Mutex::new(NOW)));
    let verifier = JwtVerifier::new(
        JwtSettings {
            issuer: ISS.to_owned(),
            audience: AUD.to_owned(),
            max_lifetime,
        },
        source.clone(),
        time.clone(),
    );
    Rig {
        verifier,
        source,
        time,
    }
}

async fn verify(rig: &Rig, token: &str) -> Result<Value, AuthError> {
    rig.verifier.verify(token).await
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

struct Writer(Captured);

impl io::Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .0
            .lock()
            .map_err(|_| io::ErrorKind::Other)?
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Writer;

    fn make_writer(&'a self) -> Writer {
        Writer(self.clone())
    }
}

fn captured() -> &'static Captured {
    static CAPTURED: OnceLock<Captured> = OnceLock::new();
    CAPTURED.get_or_init(|| {
        let captured = Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(captured.clone())
            .finish();
        assert!(
            tracing::subscriber::set_global_default(subscriber).is_ok(),
            "install test subscriber"
        );
        captured
    })
}

#[tokio::test]
async fn jwt_rejections_report_safe_reasons() -> Result<(), Box<dyn std::error::Error>> {
    let captured = captured();
    let rig = rig();
    let cases = [
        (
            "invalid_audience",
            sign(KEY_A, Some("a"), &claims(|c| c["aud"] = json!("other"))),
        ),
        (
            "invalid_issuer",
            sign(
                KEY_A,
                Some("a"),
                &claims(|c| c["iss"] = json!("https://other")),
            ),
        ),
        (
            "expired_token",
            sign(KEY_A, Some("a"), &claims(|c| c["exp"] = json!(NOW - 120))),
        ),
        (
            "token_lifetime_exceeded",
            sign(KEY_A, Some("a"), &claims(|c| c["exp"] = json!(NOW + 3601))),
        ),
        ("invalid_signature", sign(KEY_B, Some("a"), &claims(|_| {}))),
        (
            "missing_required_claim",
            sign(
                KEY_A,
                Some("a"),
                &claims(|c| {
                    c.as_object_mut().map(|o| o.remove("aud"));
                }),
            ),
        ),
        (
            "missing_or_invalid_token_time",
            sign(
                KEY_A,
                Some("a"),
                &claims(|c| {
                    c.as_object_mut().map(|o| o.remove("iat"));
                }),
            ),
        ),
        (
            "token_not_yet_valid",
            sign(KEY_A, Some("a"), &claims(|c| c["nbf"] = json!(NOW + 120))),
        ),
        (
            "unknown_key_id",
            sign(KEY_A, Some("unknown"), &claims(|_| {})),
        ),
        ("missing_key_id", sign(KEY_A, None, &claims(|_| {}))),
        ("invalid_jwt_header", "private-not-a-jwt".to_owned()),
    ];
    for (reason, token) in cases {
        let span = tracing::info_span!("jwt_diagnostic_test", reason_case = reason);
        assert_eq!(
            verify(&rig, &token).instrument(span).await,
            Err(AuthError::Unauthorized)
        );
        let logs = String::from_utf8(captured.0.lock().map_err(|_| "log lock poisoned")?.clone())?;
        assert!(
            logs.lines().any(|line| {
                line.contains(&format!("\"reason\":\"{reason}\""))
                    && line.contains("jwt_diagnostic_test")
            }),
            "missing {reason}: {logs}"
        );
        assert!(!logs.contains(&token), "token leaked into logs");
        if let Some(payload) = token.split('.').nth(1) {
            assert!(!logs.contains(payload), "claims leaked into logs");
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_valid_token_gives_its_claims() {
    let rig = rig();
    let token = sign(KEY_A, Some("a"), &claims(|_| {}));
    let got = verify(&rig, &token).await.unwrap();
    assert_eq!(got["sub"], "alice");
    assert_eq!(got["tenant"], "acme");
}

#[tokio::test]
async fn invalid_tokens_are_unauthorized() {
    let rig = rig();
    let cases: Vec<(&str, String)> = vec![
        (
            "expired",
            sign(KEY_A, Some("a"), &claims(|c| c["exp"] = json!(NOW - 120))),
        ),
        (
            "wrong audience",
            sign(KEY_A, Some("a"), &claims(|c| c["aud"] = json!("other"))),
        ),
        (
            "wrong issuer",
            sign(
                KEY_A,
                Some("a"),
                &claims(|c| c["iss"] = json!("https://evil")),
            ),
        ),
        (
            "no audience",
            sign(
                KEY_A,
                Some("a"),
                &claims(|c| {
                    c.as_object_mut().map(|o| o.remove("aud"));
                }),
            ),
        ),
        (
            "no exp",
            sign(
                KEY_A,
                Some("a"),
                &claims(|c| {
                    c.as_object_mut().map(|o| o.remove("exp"));
                }),
            ),
        ),
        (
            "not yet valid",
            sign(KEY_A, Some("a"), &claims(|c| c["nbf"] = json!(NOW + 120))),
        ),
        (
            "signed by another key",
            sign(KEY_B, Some("a"), &claims(|_| {})),
        ),
        ("unknown kid", sign(KEY_A, Some("zzz"), &claims(|_| {}))),
        ("no kid", sign(KEY_A, None, &claims(|_| {}))),
        ("garbage", "not.a.jwt".to_owned()),
        ("empty", String::new()),
    ];
    for (name, token) in cases {
        assert_eq!(
            verify(&rig, &token).await,
            Err(AuthError::Unauthorized),
            "{name}"
        );
    }
}

#[tokio::test]
async fn clock_skew_of_60_seconds_is_tolerated() {
    let rig = rig();
    for (name, adjust) in [
        ("expired 30 s ago", json!({"exp": NOW - 30})),
        ("valid in 30 s", json!({"nbf": NOW + 30})),
    ] {
        let token = sign(
            KEY_A,
            Some("a"),
            &claims(|c| {
                for (k, v) in adjust.as_object().into_iter().flatten() {
                    c[k] = v.clone();
                }
            }),
        );
        assert!(verify(&rig, &token).await.is_ok(), "{name}");
    }
}

fn b64url(bytes: &[u8]) -> String {
    let table = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |a, (i, b)| a | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            out.push(table[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

#[tokio::test]
async fn alg_none_and_shared_secret_tokens_are_rejected() {
    let rig = rig();
    let payload = b64url(claims(|_| {}).to_string().as_bytes());
    let none = format!(
        "{}.{payload}.",
        b64url(br#"{"alg":"none","typ":"JWT","kid":"a"}"#)
    );
    assert_eq!(verify(&rig, &none).await, Err(AuthError::Unauthorized));
    // HS256 signed with the public coordinate as the "secret".
    let secret = EncodingKey::from_secret(A_X.as_bytes()).unwrap();
    let hs = jsonwebtoken::encode(
        &{
            let mut h = Header::new(Algorithm::HS256);
            h.kid = Some("a".into());
            h
        },
        &claims(|_| {}),
        &secret,
    )
    .unwrap_or_default();
    assert_eq!(verify(&rig, &hs).await, Err(AuthError::Unauthorized));
}

#[tokio::test]
async fn the_token_lifetime_is_bounded_and_iat_is_required() {
    let rig = rig(); // limit: 1 hour
    for (name, iat, exp, ok) in [
        ("exactly 1 hour", NOW, NOW + 3600, true),
        ("2 hours", NOW, NOW + 7200, false),
        ("1 hour and 1 second", NOW, NOW + 3601, false),
    ] {
        let token = sign(
            KEY_A,
            Some("a"),
            &claims(|c| {
                c["iat"] = json!(iat);
                c["nbf"] = json!(iat);
                c["exp"] = json!(exp);
            }),
        );
        assert_eq!(verify(&rig, &token).await.is_ok(), ok, "{name}");
    }
    let no_iat = sign(
        KEY_A,
        Some("a"),
        &claims(|c| {
            c.as_object_mut().map(|o| o.remove("iat"));
        }),
    );
    assert_eq!(verify(&rig, &no_iat).await, Err(AuthError::Unauthorized));
}

#[tokio::test]
async fn keys_are_fetched_once_and_cached() {
    let rig = rig();
    let token = sign(KEY_A, Some("a"), &claims(|_| {}));
    for _ in 0..5 {
        assert!(verify(&rig, &token).await.is_ok());
    }
    assert_eq!(rig.source.fetches(), 1);
}

#[tokio::test]
async fn an_unknown_kid_refreshes_at_most_once_a_minute() {
    let rig = rig();
    let known = sign(KEY_A, Some("a"), &claims(|_| {}));
    assert!(verify(&rig, &known).await.is_ok());
    assert_eq!(rig.source.fetches(), 1);

    // The provider rotates; the first token with the new kid forces a refresh.
    rig.time.advance(120);
    rig.source
        .rotate(vec![jwk("a", A_X, A_Y), jwk("b", B_X, B_Y)]);
    let fresh = sign(
        KEY_B,
        Some("b"),
        &claims(|c| {
            c["iat"] = json!(NOW + 60);
            c["exp"] = json!(NOW + 700);
            c["nbf"] = json!(NOW + 60);
        }),
    );
    assert!(verify(&rig, &fresh).await.is_ok());
    assert_eq!(rig.source.fetches(), 2);

    // Many tokens with an unknown kid within a minute: no further fetch.
    let junk = sign(
        KEY_A,
        Some("nope"),
        &claims(|c| {
            c["iat"] = json!(NOW + 60);
            c["exp"] = json!(NOW + 700);
            c["nbf"] = json!(NOW + 60);
        }),
    );
    for _ in 0..10 {
        assert_eq!(verify(&rig, &junk).await, Err(AuthError::Unauthorized));
    }
    assert_eq!(rig.source.fetches(), 2, "the refresh is rate limited");

    // After a minute one more refresh is allowed.
    rig.time.advance(61);
    assert_eq!(verify(&rig, &junk).await, Err(AuthError::Unauthorized));
    assert_eq!(rig.source.fetches(), 3);
}

#[tokio::test]
async fn cached_keys_serve_for_an_hour_when_the_endpoint_is_down() {
    let rig = rig();
    let token = |at: u64| {
        sign(
            KEY_A,
            Some("a"),
            &claims(|c| {
                c["iat"] = json!(at);
                c["nbf"] = json!(at);
                c["exp"] = json!(at + 600);
            }),
        )
    };
    assert!(verify(&rig, &token(NOW)).await.is_ok());
    rig.source.down.store(true, Ordering::SeqCst);

    rig.time.advance(30 * 60);
    assert!(
        verify(&rig, &token(NOW + 1800)).await.is_ok(),
        "30 minutes: cache"
    );

    rig.time.advance(31 * 60); // 61 minutes after the fetch
    let late = token(NOW + 3660);
    assert_eq!(
        verify(&rig, &late).await,
        Err(AuthError::Unavailable),
        "fail closed"
    );
}

#[tokio::test]
async fn without_any_keys_the_answer_is_unavailable_not_unauthorized() {
    let rig = rig();
    rig.source.down.store(true, Ordering::SeqCst);
    let token = sign(KEY_A, Some("a"), &claims(|_| {}));
    assert_eq!(verify(&rig, &token).await, Err(AuthError::Unavailable));
}

#[tokio::test]
async fn a_recovered_endpoint_is_used_again() {
    let rig = rig();
    rig.source.down.store(true, Ordering::SeqCst);
    let token = sign(KEY_A, Some("a"), &claims(|_| {}));
    assert_eq!(verify(&rig, &token).await, Err(AuthError::Unavailable));
    rig.source.down.store(false, Ordering::SeqCst);
    rig.time.advance(61);
    assert!(verify(&rig, &token.clone()).await.is_ok());
}

#[tokio::test]
async fn a_configured_shorter_lifetime_applies() {
    let rig = rig_with(vec![jwk("a", A_X, A_Y)], Duration::from_secs(300));
    let long = sign(KEY_A, Some("a"), &claims(|c| c["exp"] = json!(NOW + 600)));
    let short = sign(
        KEY_A,
        Some("a"),
        &claims(|c| {
            c["iat"] = json!(NOW);
            c["exp"] = json!(NOW + 300);
        }),
    );
    assert_eq!(verify(&rig, &long).await, Err(AuthError::Unauthorized));
    assert!(verify(&rig, &short).await.is_ok());
}

#[tokio::test]
async fn a_key_is_only_used_with_the_algorithm_it_declares() {
    // The key set says this key is for ES384; the token claims ES256.
    let mut declared = jwk("a", A_X, A_Y);
    declared["alg"] = json!("ES384");
    let rig = rig_with(vec![declared], Duration::from_secs(3600));
    let token = sign(KEY_A, Some("a"), &claims(|_| {}));
    assert_eq!(verify(&rig, &token).await, Err(AuthError::Unauthorized));
}

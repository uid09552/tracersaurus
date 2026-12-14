//! Purl normalization and package identity (REQ-PURL-001, REQ-PURL-002).
//!
//! The rules are those of glossary section 4. The `packageurl` crate parses the
//! type, namespace, name and version and checks the type's own rules (a
//! namespace the type prohibits or requires). The project's rules sit around
//! it: the reject list is checked on the raw text first, because the crate
//! drops empty segments and `..` quietly; the case rules (rule 2) and the
//! encoding (rule 7) are applied here, and the canonical text is built here.

use std::collections::BTreeMap;
use std::str::FromStr;

use packageurl::PackageUrl;

/// The longest purl after normalization.
const MAX_PURL: usize = 1000;
/// Types the glossary requires a namespace for (rule: rejected, not repaired).
const NAMESPACE_REQUIRED: [&str; 4] = ["golang", "github", "maven", "deb"];
/// The longest raw input we parse. Longer text is rejected before any parsing,
/// so the work is bounded by a constant.
const MAX_INPUT: usize = 4000;

/// Why a purl was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurlError(pub String);

impl std::fmt::Display for PurlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "not a usable purl: {}", self.0)
    }
}

impl std::error::Error for PurlError {}

fn reject<T>(why: impl Into<String>) -> Result<T, PurlError> {
    Err(PurlError(why.into()))
}

/// A purl in its normalized form, with its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Purl {
    text: String,
    key: String,
    kind: String,
    namespace: Option<String>,
    name: String,
    version: Option<String>,
}

impl Purl {
    /// Normalizes a purl as the glossary describes (section 4).
    pub fn normalize(input: &str) -> Result<Self, PurlError> {
        if input.len() > MAX_INPUT {
            return reject("too long");
        }
        check_escapes(input)?;
        check_decoded(input)?;
        let Some(head) = input.get(..4).filter(|h| h.eq_ignore_ascii_case("pkg:")) else {
            return reject("the scheme must be pkg:");
        };
        let rest = input[head.len()..].trim_start_matches('/');
        let (rest, subpath) = match rest.rsplit_once('#') {
            Some((before, sub)) => (before, Some(sub)),
            None => (rest, None),
        };
        let (path, qualifiers) = match rest.rsplit_once('?') {
            Some((before, q)) => (before, Some(q)),
            None => (rest, None),
        };
        let path = path.trim_matches('/');
        check_segments(path, "the purl has an empty segment")?;

        // The crate checks the type's own rules (a namespace it prohibits or
        // requires). It also changes the case of some names, so its parts are
        // not used: the path is split here.
        PackageUrl::from_str(&format!("pkg:{path}")).map_err(|e| PurlError(e.to_string()))?;
        let (kind, namespace, name, version) = split_path(path)?;
        if NAMESPACE_REQUIRED.contains(&kind.as_str()) && namespace.is_none() {
            return reject(format!("the type {kind} needs a namespace"));
        }

        let (namespace, name) = apply_case_rules(&kind, namespace, name);
        let subpath = subpath_segments(subpath)?;
        let qualifiers = qualifier_pairs(qualifiers)?;

        let mut key = format!("pkg:{kind}/");
        if let Some(ns) = &namespace {
            let encoded: Vec<String> = ns.split('/').map(encode).collect();
            key.push_str(&encoded.join("/"));
            key.push('/');
        }
        key.push_str(&encode(&name));
        if let Some(v) = &version {
            key.push('@');
            key.push_str(&encode(v));
        }
        if !subpath.is_empty() {
            key.push('#');
            let encoded: Vec<String> = subpath.iter().map(|s| encode(s)).collect();
            key.push_str(&encoded.join("/"));
        }
        let mut text = key.clone();
        if !qualifiers.is_empty() {
            // The qualifiers go before the subpath: `?` comes before `#`.
            let query: Vec<String> = qualifiers
                .iter()
                .map(|(k, v)| format!("{k}={}", encode(v)))
                .collect();
            let query = format!("?{}", query.join("&"));
            match text.find('#') {
                Some(at) => text.insert_str(at, &query),
                None => text.push_str(&query),
            }
        }
        if text.chars().count() > MAX_PURL {
            return reject("more than 1000 characters");
        }
        Ok(Self {
            text,
            key,
            kind,
            namespace,
            name,
            version,
        })
    }

    /// The normalized purl, with qualifiers.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The package key: the normalized purl without its qualifiers.
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }

    pub fn namespace(&self) -> Option<&str> {
        self.namespace.as_deref()
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }
}

/// The key of a package without a usable purl: each part encoded as in rule 7,
/// so `/` and `@` inside a part cannot make two keys equal.
pub fn fallback_key(kind: &str, name: &str, version: &str) -> String {
    format!(
        "nopurl:{}/{}@{}",
        encode(kind),
        encode(name),
        encode(version)
    )
}

/// What identifies a package and what is stored about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageIdentity {
    pub key: String,
    /// The normalized purl without qualifiers; `None` when there is no usable purl.
    pub purl: Option<String>,
    pub purl_missing: bool,
    pub kind: String,
    pub namespace: Option<String>,
    pub name: String,
    pub version: String,
}

/// The identity of an SBOM component or a manual package. A purl that is
/// missing or rejected gives the fallback key (REQ-PURL-002); the rest of the
/// SBOM is still read.
pub fn package_identity(
    purl: Option<&str>,
    kind: &str,
    name: &str,
    version: &str,
) -> PackageIdentity {
    if let Some(Ok(p)) = purl.map(Purl::normalize) {
        return PackageIdentity {
            key: p.key().to_owned(),
            purl: Some(p.key().to_owned()),
            purl_missing: false,
            kind: p.kind().to_owned(),
            namespace: p.namespace().map(str::to_owned),
            name: p.name().to_owned(),
            version: p.version().unwrap_or_default().to_owned(),
        };
    }
    PackageIdentity {
        key: fallback_key(kind, name, version),
        purl: None,
        purl_missing: true,
        kind: kind.to_owned(),
        namespace: None,
        name: name.to_owned(),
        version: version.to_owned(),
    }
}

/// Type, namespace, name and version of a path such as `maven/org.apache/commons@3.1`.
/// The type is lowercase; the other parts are decoded and keep their case.
fn split_path(path: &str) -> Result<(String, Option<String>, String, Option<String>), PurlError> {
    let Some((kind, rest)) = path.split_once('/') else {
        return reject("the purl has no type");
    };
    // An `@` followed by a `/` belongs to a namespace such as the npm scope `@babel`.
    let (rest, version) = match rest.rfind('@') {
        Some(at) if !rest[at + 1..].contains('/') => (&rest[..at], Some(decode(&rest[at + 1..])?)),
        _ => (rest, None),
    };
    let mut segments = rest.split('/').map(decode).collect::<Result<Vec<_>, _>>()?;
    let Some(name) = segments.pop() else {
        return reject("the purl has no name");
    };
    let namespace = (!segments.is_empty()).then(|| segments.join("/"));
    Ok((kind.to_ascii_lowercase(), namespace, name, version))
}

fn is_hex(b: u8) -> bool {
    b.is_ascii_hexdigit()
}

/// A `%` must be followed by two hex digits.
fn check_escapes(input: &str) -> Result<(), PurlError> {
    let bytes = input.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b == b'%'
            && !(bytes.get(i + 1).is_some_and(|c| is_hex(*c))
                && bytes.get(i + 2).is_some_and(|c| is_hex(*c)))
        {
            return reject("malformed percent escape");
        }
    }
    Ok(())
}

fn decode(text: &str) -> Result<String, PurlError> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let pair = text
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok());
            let Some(byte) = pair else {
                return reject("malformed percent escape");
            };
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).or_else(|_| reject("not valid UTF-8"))
}

/// No control character, before or after decoding; the bytes are valid UTF-8.
fn check_decoded(input: &str) -> Result<(), PurlError> {
    if decode(input)?.chars().any(char::is_control) || input.chars().any(char::is_control) {
        return reject("control character");
    }
    Ok(())
}

/// No empty segment and no `.` or `..` (also when written as an escape).
fn check_segments(path: &str, empty: &str) -> Result<(), PurlError> {
    for segment in path.split('/') {
        if segment.is_empty() {
            return reject(empty);
        }
        let decoded = decode(segment)?;
        if decoded == "." || decoded == ".." {
            return reject("a segment is . or ..");
        }
    }
    Ok(())
}

fn subpath_segments(subpath: Option<&str>) -> Result<Vec<String>, PurlError> {
    let trimmed = subpath.unwrap_or_default().trim_matches('/');
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    check_segments(trimmed, "the subpath has an empty segment")?;
    trimmed.split('/').map(decode).collect()
}

/// Lowercase keys, empty values removed, sorted by key; two keys equal once
/// lowercased are rejected.
fn qualifier_pairs(query: Option<&str>) -> Result<BTreeMap<String, String>, PurlError> {
    let mut seen = BTreeMap::new();
    let mut pairs = BTreeMap::new();
    for pair in query
        .unwrap_or_default()
        .split('&')
        .filter(|p| !p.is_empty())
    {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = key.to_ascii_lowercase();
        let valid = key.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && key.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_')
            });
        if !valid {
            return reject("invalid qualifier key");
        }
        if seen.insert(key.clone(), ()).is_some() {
            return reject("duplicate qualifier key");
        }
        let value = decode(value)?;
        if !value.is_empty() {
            pairs.insert(key, value);
        }
    }
    Ok(pairs)
}

/// Rule 2: the case rules of the types we know. Everything else is kept as given.
fn apply_case_rules(
    kind: &str,
    namespace: Option<String>,
    name: String,
) -> (Option<String>, String) {
    match kind {
        "github" | "bitbucket" | "deb" => {
            (namespace.map(|n| n.to_lowercase()), name.to_lowercase())
        }
        "oci" => (namespace, name.to_lowercase()),
        "pypi" => (namespace, normalize_pypi(&name)),
        // The host is case-insensitive; the rest of a Go module path is not.
        "golang" => (namespace.map(|n| lowercase_first_segment(&n)), name),
        _ => (namespace, name),
    }
}

fn lowercase_first_segment(namespace: &str) -> String {
    match namespace.split_once('/') {
        Some((host, rest)) => format!("{}/{rest}", host.to_lowercase()),
        None => namespace.to_lowercase(),
    }
}

/// Lowercase, each run of `-`, `_` and `.` replaced by one `-`.
fn normalize_pypi(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut in_run = false;
    for c in name.to_lowercase().chars() {
        if matches!(c, '-' | '_' | '.') {
            if !in_run {
                out.push('-');
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    out
}

/// Rule 7: every byte outside ASCII letters, digits and `. - _ ~` becomes
/// `%XX` with uppercase hex, except `:`, which is never encoded.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'~' | b':') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

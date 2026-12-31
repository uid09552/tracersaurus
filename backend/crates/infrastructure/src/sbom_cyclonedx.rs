//! The CycloneDX JSON parser (task T7.3, ADR 0005, option B): own minimal
//! `serde` models over `serde_json`. Only components, their licenses, the
//! dependency graph and the spec version are read; vulnerability, VEX,
//! annotation and signature sections are skipped. Limits are checked before and
//! while reading (T7.5 widens them).

use std::collections::HashMap;

use serde::Deserialize;

/// What the worker needs from a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSbom {
    pub spec_version: String,
    pub components: Vec<ParsedComponent>,
    /// Indices of the components the described software depends on directly.
    pub direct: Vec<usize>,
    /// `(parent, child)` indices of the package-to-package edges.
    pub edges: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedComponent {
    pub bom_ref: Option<String>,
    pub kind: String,
    pub name: String,
    pub version: String,
    pub purl: Option<String>,
    pub licenses: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("the document is not valid CycloneDX JSON: {0}")]
    Invalid(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("the document exceeds a limit: {0}")]
    Limit(String),
}

pub(crate) const MAX_DEPTH: usize = 64;
pub(crate) const MAX_COMPONENTS: usize = 100_000;
pub(crate) const MAX_STRING: usize = 4096;

#[derive(Deserialize)]
struct Document {
    #[serde(rename = "bomFormat")]
    bom_format: Option<String>,
    #[serde(rename = "specVersion")]
    spec_version: Option<String>,
    metadata: Option<Metadata>,
    #[serde(default)]
    components: Vec<Component>,
    #[serde(default)]
    dependencies: Vec<DependencyEntry>,
}

#[derive(Deserialize)]
struct Metadata {
    component: Option<MetaComponent>,
}

#[derive(Deserialize)]
struct MetaComponent {
    #[serde(rename = "bom-ref")]
    bom_ref: Option<String>,
}

#[derive(Deserialize)]
struct Component {
    #[serde(rename = "bom-ref")]
    bom_ref: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    name: Option<String>,
    version: Option<String>,
    purl: Option<String>,
    #[serde(default)]
    licenses: Vec<LicenseChoice>,
    #[serde(default)]
    components: Vec<Component>,
}

#[derive(Deserialize)]
struct LicenseChoice {
    license: Option<License>,
    expression: Option<String>,
}

#[derive(Deserialize)]
struct License {
    id: Option<String>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct DependencyEntry {
    #[serde(rename = "ref")]
    reference: String,
    #[serde(rename = "dependsOn", default)]
    depends_on: Vec<String>,
}

/// The deepest nesting of arrays and objects, ignoring brackets inside strings.
pub(crate) fn nesting_depth(bytes: &[u8]) -> usize {
    let (mut depth, mut deepest, mut in_string, mut escaped) = (0_usize, 0_usize, false, false);
    for &b in bytes {
        if in_string {
            match (escaped, b) {
                (true, _) => escaped = false,
                (false, b'\\') => escaped = true,
                (false, b'"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'[' | b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

/// Refuses a document with U+0000 in any text: it cannot be stored (#254).
/// Call it after the nesting check.
pub(crate) fn refuse_nul(bytes: &[u8]) -> Result<(), ParseError> {
    fn has(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::String(text) => text.contains('\0'),
            serde_json::Value::Array(items) => items.iter().any(has),
            serde_json::Value::Object(map) => map.iter().any(|(k, v)| k.contains('\0') || has(v)),
            _ => false,
        }
    }
    // In valid JSON a NUL can only be written as this escape.
    if bytes.windows(6).any(|window| window == br"\u0000")
        && serde_json::from_slice(bytes).is_ok_and(|document| has(&document))
    {
        return Err(ParseError::Invalid(
            "a text contains the NUL character (U+0000)".to_owned(),
        ));
    }
    Ok(())
}

pub(crate) fn limited(value: &str, what: &str) -> Result<String, ParseError> {
    if value.chars().count() > MAX_STRING {
        return Err(ParseError::Limit(format!(
            "{what} is longer than {MAX_STRING} characters"
        )));
    }
    Ok(value.to_owned())
}

fn flatten(
    list: Vec<Component>,
    out: &mut Vec<ParsedComponent>,
    top_level: bool,
    top: &mut Vec<usize>,
) -> Result<(), ParseError> {
    for component in list {
        if out.len() >= MAX_COMPONENTS {
            return Err(ParseError::Limit(format!(
                "more than {MAX_COMPONENTS} components"
            )));
        }
        let name = component
            .name
            .filter(|n| !n.is_empty())
            .ok_or_else(|| ParseError::Invalid("a component has no name".to_owned()))?;
        let mut licenses = Vec::new();
        for choice in component.licenses {
            if let Some(expression) = choice.expression {
                licenses.push(limited(&expression, "a license expression")?);
            } else if let Some(text) = choice.license.and_then(|l| l.id.or(l.name)) {
                licenses.push(limited(&text, "a license")?);
            }
        }
        out.push(ParsedComponent {
            bom_ref: component
                .bom_ref
                .map(|r| limited(&r, "a bom-ref"))
                .transpose()?,
            kind: limited(component.kind.as_deref().unwrap_or("library"), "a type")?,
            name: limited(&name, "a component name")?,
            version: limited(component.version.as_deref().unwrap_or(""), "a version")?,
            purl: component.purl.map(|p| limited(&p, "a purl")).transpose()?,
            licenses,
        });
        if top_level {
            top.push(out.len() - 1);
        }
        flatten(component.components, out, false, top)?;
    }
    Ok(())
}

/// Parses a CycloneDX 1.4 to 1.7 JSON document.
pub fn parse_cyclonedx(bytes: &[u8]) -> Result<ParsedSbom, ParseError> {
    if nesting_depth(bytes) > MAX_DEPTH {
        return Err(ParseError::Limit(format!(
            "nesting deeper than {MAX_DEPTH}"
        )));
    }
    refuse_nul(bytes)?;
    let document: Document =
        serde_json::from_slice(bytes).map_err(|e| ParseError::Invalid(e.to_string()))?;
    if document.bom_format.as_deref() != Some("CycloneDX") {
        return Err(ParseError::Invalid("bomFormat is not CycloneDX".to_owned()));
    }
    let spec_version = document
        .spec_version
        .ok_or_else(|| ParseError::Invalid("specVersion is missing".to_owned()))?;
    if !["1.4", "1.5", "1.6", "1.7"].contains(&spec_version.as_str()) {
        return Err(ParseError::Unsupported(format!(
            "CycloneDX specVersion {spec_version} is not supported (1.4 to 1.7)"
        )));
    }

    let mut components = Vec::new();
    let mut top = Vec::new();
    flatten(document.components, &mut components, true, &mut top)?;

    let mut index: HashMap<&str, usize> = HashMap::new();
    for (i, c) in components.iter().enumerate() {
        if let Some(reference) = &c.bom_ref
            && index.insert(reference.as_str(), i).is_some()
        {
            return Err(ParseError::Invalid(format!(
                "the reference {reference} is used twice"
            )));
        }
    }

    let root = document
        .metadata
        .and_then(|m| m.component)
        .and_then(|c| c.bom_ref);
    let mut direct: Option<Vec<usize>> = None;
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for entry in &document.dependencies {
        let children = entry
            .depends_on
            .iter()
            .filter_map(|r| index.get(r.as_str()).copied());
        if root.as_deref() == Some(entry.reference.as_str()) {
            direct = Some(children.collect());
        } else if let Some(&parent) = index.get(entry.reference.as_str()) {
            for child in children {
                if child != parent && !edges.contains(&(parent, child)) {
                    edges.push((parent, child));
                }
            }
        }
    }
    // Without a root entry, the top-level components are the direct dependencies.
    Ok(ParsedSbom {
        spec_version,
        components,
        direct: direct.unwrap_or(top),
        edges,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const SMALL: &str = r#"{
      "bomFormat": "CycloneDX", "specVersion": "1.5",
      "metadata": { "component": { "bom-ref": "app", "type": "application", "name": "orders", "version": "2.16.0" } },
      "components": [
        { "bom-ref": "a", "type": "library", "name": "lodash", "version": "4.17.21",
          "purl": "pkg:npm/lodash@4.17.21", "licenses": [ { "license": { "id": "MIT" } } ] },
        { "bom-ref": "b", "type": "library", "name": "left-pad", "version": "1.3.0",
          "purl": "pkg:npm/left-pad@1.3.0", "licenses": [ { "expression": "MIT OR Apache-2.0" } ] },
        { "bom-ref": "c", "type": "library", "name": "nopurl", "version": "1" }
      ],
      "dependencies": [
        { "ref": "app", "dependsOn": ["a", "c"] },
        { "ref": "a", "dependsOn": ["b"] },
        { "ref": "b", "dependsOn": [] }
      ],
      "vulnerabilities": [ { "id": "CVE-1", "affects": [] } ]
    }"#;

    #[test]
    fn reads_components_licenses_direct_dependencies_and_edges() -> TestResult {
        let sbom = parse_cyclonedx(SMALL.as_bytes())?;
        assert_eq!(sbom.spec_version, "1.5");
        assert_eq!(sbom.components.len(), 3);
        assert_eq!(sbom.components[0].name, "lodash");
        assert_eq!(
            sbom.components[0].purl.as_deref(),
            Some("pkg:npm/lodash@4.17.21")
        );
        assert_eq!(sbom.components[0].licenses, vec!["MIT"]);
        assert_eq!(sbom.components[1].licenses, vec!["MIT OR Apache-2.0"]);
        assert_eq!(sbom.components[2].purl, None);
        assert_eq!(sbom.direct, vec![0, 2]);
        assert_eq!(sbom.edges, vec![(0, 1)]);
        Ok(())
    }

    /// #254: a NUL cannot be stored, so the file is refused when it is read.
    #[test]
    fn refuses_a_nul_character_but_not_the_text_of_its_escape() {
        let document = |name: &str| {
            format!(
                r#"{{"bomFormat": "CycloneDX", "specVersion": "1.5",
                   "components": [{{"type": "library", "name": "{name}"}}]}}"#
            )
        };
        let refused = parse_cyclonedx(document(r"n\u0000ul").as_bytes());
        assert!(
            matches!(&refused, Err(ParseError::Invalid(detail)) if detail.contains("NUL")),
            "{refused:?}"
        );
        assert!(parse_cyclonedx(document(r"n\\u0000ul").as_bytes()).is_ok());
    }

    #[test]
    fn without_a_dependency_graph_every_component_is_direct() -> TestResult {
        let doc = r#"{ "bomFormat": "CycloneDX", "specVersion": "1.4",
          "components": [ { "type": "library", "name": "x", "version": "1" },
                          { "type": "library", "name": "y", "version": "2" } ] }"#;
        let sbom = parse_cyclonedx(doc.as_bytes())?;
        assert_eq!(sbom.direct, vec![0, 1]);
        assert!(sbom.edges.is_empty());
        Ok(())
    }

    #[test]
    fn nested_components_are_flattened_and_a_cycle_is_kept_as_edges() -> TestResult {
        let doc = r#"{ "bomFormat": "CycloneDX", "specVersion": "1.6",
          "components": [ { "bom-ref": "p", "type": "library", "name": "p", "version": "1",
                            "components": [ { "bom-ref": "q", "type": "library", "name": "q", "version": "1" } ] } ],
          "dependencies": [ { "ref": "p", "dependsOn": ["q"] }, { "ref": "q", "dependsOn": ["p"] } ] }"#;
        let sbom = parse_cyclonedx(doc.as_bytes())?;
        assert_eq!(sbom.components.len(), 2);
        assert_eq!(sbom.edges, vec![(0, 1), (1, 0)]);
        Ok(())
    }

    #[test]
    fn a_duplicate_reference_is_invalid() {
        let doc = r#"{ "bomFormat": "CycloneDX", "specVersion": "1.5",
          "components": [ { "bom-ref": "a", "type": "library", "name": "x", "version": "1" },
                          { "bom-ref": "a", "type": "library", "name": "y", "version": "1" } ] }"#;
        assert!(matches!(
            parse_cyclonedx(doc.as_bytes()),
            Err(ParseError::Invalid(_))
        ));
    }

    #[test]
    fn version_1_7_is_read_and_its_new_parts_are_ignored() -> Result<(), ParseError> {
        let doc = br#"{ "bomFormat": "CycloneDX", "specVersion": "1.7",
          "citations": [ { "pointers": ["/components/0"], "timestamp": "2027-01-01T00:00:00Z" } ],
          "metadata": { "component": { "bom-ref": "app", "type": "application", "name": "orders" },
            "distributionConstraints": { "tlp": "CLEAR" } },
          "components": [
            { "bom-ref": "a", "type": "library", "name": "serde", "version": "1.0.0",
              "purl": "pkg:cargo/serde@1.0.0", "patentAssertions": [],
              "licenses": [ { "expression": "MIT OR Apache-2.0",
                "expressionDetails": [ { "licenseIdentifier": "MIT" } ] } ] },
            { "bom-ref": "b", "type": "library", "name": "ext", "isExternal": true,
              "versionRange": "vers:npm/>=1.0.0|<2.0.0" }
          ],
          "dependencies": [ { "ref": "app", "dependsOn": ["a", "b"] } ] }"#;
        let sbom = parse_cyclonedx(doc)?;
        assert_eq!(sbom.spec_version, "1.7");
        assert_eq!(sbom.components.len(), 2);
        Ok(())
    }

    #[test]
    fn rejects_other_formats_versions_and_broken_json() {
        assert!(matches!(
            parse_cyclonedx(b"not json"),
            Err(ParseError::Invalid(_))
        ));
        let spdx = br#"{ "spdxVersion": "SPDX-2.3" }"#;
        assert!(matches!(parse_cyclonedx(spdx), Err(ParseError::Invalid(_))));
        let old = br#"{ "bomFormat": "CycloneDX", "specVersion": "1.3", "components": [] }"#;
        assert!(matches!(
            parse_cyclonedx(old),
            Err(ParseError::Unsupported(_))
        ));
        let future = br#"{ "bomFormat": "CycloneDX", "specVersion": "1.8", "components": [] }"#;
        assert!(matches!(
            parse_cyclonedx(future),
            Err(ParseError::Unsupported(_))
        ));
    }

    #[test]
    fn a_component_without_a_name_is_invalid() {
        let doc = br#"{ "bomFormat": "CycloneDX", "specVersion": "1.5", "components": [ { "type": "library" } ] }"#;
        assert!(matches!(parse_cyclonedx(doc), Err(ParseError::Invalid(_))));
    }

    #[test]
    fn limits_depth_components_and_string_length() {
        let deep = format!("{}{}", "[".repeat(100), "]".repeat(100));
        assert!(matches!(
            parse_cyclonedx(deep.as_bytes()),
            Err(ParseError::Limit(_))
        ));
        let long = format!(
            r#"{{ "bomFormat": "CycloneDX", "specVersion": "1.5", "components": [ {{ "type": "library", "name": "{}", "version": "1" }} ] }}"#,
            "n".repeat(5000)
        );
        assert!(matches!(
            parse_cyclonedx(long.as_bytes()),
            Err(ParseError::Limit(_))
        ));
        let many = format!(
            r#"{{ "bomFormat": "CycloneDX", "specVersion": "1.5", "components": [ {} ] }}"#,
            vec![r#"{ "type": "library", "name": "x", "version": "1" }"#; 100_001].join(",")
        );
        assert!(matches!(
            parse_cyclonedx(many.as_bytes()),
            Err(ParseError::Limit(_))
        ));
    }

    #[test]
    fn a_large_document_parses() -> TestResult {
        let items = (0..2000)
            .map(|i| format!(r#"{{ "bom-ref": "r{i}", "type": "library", "name": "pkg{i}", "version": "1.0.{i}", "purl": "pkg:npm/pkg{i}@1.0.{i}" }}"#))
            .collect::<Vec<_>>()
            .join(",");
        let doc = format!(
            r#"{{ "bomFormat": "CycloneDX", "specVersion": "1.5", "components": [ {items} ] }}"#
        );
        let sbom = parse_cyclonedx(doc.as_bytes())?;
        assert_eq!(sbom.components.len(), 2000);
        assert_eq!(sbom.direct.len(), 2000);
        Ok(())
    }
}

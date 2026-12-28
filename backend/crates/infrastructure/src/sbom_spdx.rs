//! The SPDX JSON parser, versions 2.2 and 2.3 (task T7.4, ADR 0005): own
//! minimal `serde` models, the same limits as the CycloneDX parser and the
//! same format-neutral result.
//!
//! Relationship mapping (accepted by the owner's standing approval in the session of
//! 2026-12-15; `A` is `spdxElementId`, `B` is `relatedSpdxElement`). An edge `X -> Y` means
//! "X depends on Y":
//!
//! | Relationship | Edge |
//! | --- | --- |
//! | `DEPENDS_ON`, `CONTAINS`, `STATIC_LINK`, `DYNAMIC_LINK` | `A -> B` |
//! | `DEPENDENCY_OF`, `BUILD_DEPENDENCY_OF`, `DEV_DEPENDENCY_OF`, `RUNTIME_DEPENDENCY_OF`, `OPTIONAL_DEPENDENCY_OF`, `TEST_DEPENDENCY_OF`, `PROVIDED_DEPENDENCY_OF`, `CONTAINED_BY` | `B -> A` |
//! | `DESCRIBES` (the document describes `B`), `DESCRIBED_BY` (`A` is described by `B`) | names the root package |
//!
//! Every other relationship type is ignored. The root package is not a
//! component: its dependencies are the direct dependencies. Without a described
//! package, every package is a direct dependency.

use std::collections::HashMap;

use serde::Deserialize;

use crate::sbom_cyclonedx::{
    MAX_COMPONENTS, MAX_DEPTH, ParseError, ParsedComponent, ParsedSbom, limited, nesting_depth,
    refuse_nul,
};

#[derive(Deserialize)]
struct Document {
    #[serde(rename = "spdxVersion")]
    spdx_version: Option<String>,
    #[serde(default)]
    packages: Vec<Package>,
    #[serde(default)]
    relationships: Vec<Relationship>,
}

#[derive(Deserialize)]
struct Package {
    #[serde(rename = "SPDXID")]
    id: Option<String>,
    name: Option<String>,
    #[serde(rename = "versionInfo")]
    version: Option<String>,
    #[serde(rename = "licenseDeclared")]
    license: Option<String>,
    #[serde(rename = "externalRefs", default)]
    external_refs: Vec<ExternalRef>,
}

#[derive(Deserialize)]
struct ExternalRef {
    #[serde(rename = "referenceType")]
    kind: Option<String>,
    #[serde(rename = "referenceLocator")]
    locator: Option<String>,
}

#[derive(Deserialize)]
struct Relationship {
    #[serde(rename = "spdxElementId")]
    from: String,
    #[serde(rename = "relationshipType")]
    kind: String,
    #[serde(rename = "relatedSpdxElement")]
    to: String,
}

/// Parses an SPDX 2.2 or 2.3 JSON document.
pub fn parse_spdx(bytes: &[u8]) -> Result<ParsedSbom, ParseError> {
    if nesting_depth(bytes) > MAX_DEPTH {
        return Err(ParseError::Limit(format!(
            "nesting deeper than {MAX_DEPTH}"
        )));
    }
    refuse_nul(bytes)?;
    let document: Document =
        serde_json::from_slice(bytes).map_err(|e| ParseError::Invalid(e.to_string()))?;
    let version = document
        .spdx_version
        .ok_or_else(|| ParseError::Invalid("spdxVersion is missing".to_owned()))?;
    let spec_version = match version.as_str() {
        "SPDX-2.2" => "SPDX-2.2",
        "SPDX-2.3" => "SPDX-2.3",
        other => {
            return Err(ParseError::Unsupported(format!(
                "{other} is not supported (SPDX-2.2 and SPDX-2.3)"
            )));
        }
    };
    if document.packages.len() > MAX_COMPONENTS {
        return Err(ParseError::Limit(format!(
            "more than {MAX_COMPONENTS} packages"
        )));
    }

    // The root is the package the document describes.
    let mut root: Option<&str> = None;
    for r in &document.relationships {
        match r.kind.as_str() {
            "DESCRIBES" if r.from.ends_with("DOCUMENT") => root = root.or(Some(r.to.as_str())),
            "DESCRIBED_BY" if r.to.ends_with("DOCUMENT") => root = root.or(Some(r.from.as_str())),
            _ => {}
        }
    }

    let mut components = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut root_seen = false;
    for package in document.packages {
        let id = limited(
            package
                .id
                .as_deref()
                .ok_or_else(|| ParseError::Invalid("a package has no SPDXID".to_owned()))?,
            "an SPDXID",
        )?;
        let name = package
            .name
            .filter(|n| !n.is_empty())
            .ok_or_else(|| ParseError::Invalid("a package has no name".to_owned()))?;
        if root == Some(id.as_str()) {
            root_seen = true;
            continue;
        }
        if index.insert(id.clone(), components.len()).is_some() {
            return Err(ParseError::Invalid(format!(
                "the SPDXID {id} is used twice"
            )));
        }
        let purl = package
            .external_refs
            .into_iter()
            .find(|r| r.kind.as_deref() == Some("purl"))
            .and_then(|r| r.locator)
            .map(|p| limited(&p, "a purl"))
            .transpose()?;
        let licenses = match package.license.as_deref() {
            None | Some("NOASSERTION" | "NONE" | "") => Vec::new(),
            Some(text) => vec![limited(text, "a license")?],
        };
        components.push(ParsedComponent {
            bom_ref: Some(id),
            kind: "library".to_owned(),
            name: limited(&name, "a package name")?,
            version: limited(package.version.as_deref().unwrap_or(""), "a version")?,
            purl,
            licenses,
        });
    }

    let mut direct: Vec<usize> = Vec::new();
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for r in &document.relationships {
        // `X -> Y`: X depends on Y.
        let (from, to) = match r.kind.as_str() {
            "DEPENDS_ON" | "CONTAINS" | "STATIC_LINK" | "DYNAMIC_LINK" => (&r.from, &r.to),
            "DEPENDENCY_OF"
            | "BUILD_DEPENDENCY_OF"
            | "DEV_DEPENDENCY_OF"
            | "RUNTIME_DEPENDENCY_OF"
            | "OPTIONAL_DEPENDENCY_OF"
            | "TEST_DEPENDENCY_OF"
            | "PROVIDED_DEPENDENCY_OF"
            | "CONTAINED_BY" => (&r.to, &r.from),
            _ => continue,
        };
        let Some(&child) = index.get(to.as_str()) else {
            continue;
        };
        if root.is_some_and(|id| id == from.as_str()) {
            if !direct.contains(&child) {
                direct.push(child);
            }
        } else if let Some(&parent) = index.get(from.as_str())
            && parent != child
            && !edges.contains(&(parent, child))
        {
            edges.push((parent, child));
        }
    }
    if !root_seen {
        direct = (0..components.len()).collect();
    }
    direct.sort_unstable();
    Ok(ParsedSbom {
        spec_version: spec_version.to_owned(),
        components,
        direct,
        edges,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sbom_cyclonedx::parse_cyclonedx;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const SPDX: &str = r#"{
      "spdxVersion": "SPDX-2.3", "SPDXID": "SPDXRef-DOCUMENT", "name": "orders",
      "packages": [
        { "SPDXID": "SPDXRef-app", "name": "orders", "versionInfo": "2.16.0" },
        { "SPDXID": "SPDXRef-a", "name": "lodash", "versionInfo": "4.17.21", "licenseDeclared": "MIT",
          "externalRefs": [ { "referenceCategory": "PACKAGE-MANAGER", "referenceType": "purl", "referenceLocator": "pkg:npm/lodash@4.17.21" } ] },
        { "SPDXID": "SPDXRef-b", "name": "left-pad", "versionInfo": "1.3.0", "licenseDeclared": "NOASSERTION",
          "externalRefs": [ { "referenceCategory": "PACKAGE-MANAGER", "referenceType": "purl", "referenceLocator": "pkg:npm/left-pad@1.3.0" } ] },
        { "SPDXID": "SPDXRef-c", "name": "nopurl", "versionInfo": "1" }
      ],
      "relationships": [
        { "spdxElementId": "SPDXRef-DOCUMENT", "relationshipType": "DESCRIBES", "relatedSpdxElement": "SPDXRef-app" },
        { "spdxElementId": "SPDXRef-app", "relationshipType": "DEPENDS_ON", "relatedSpdxElement": "SPDXRef-a" },
        { "spdxElementId": "SPDXRef-c", "relationshipType": "DEPENDENCY_OF", "relatedSpdxElement": "SPDXRef-app" },
        { "spdxElementId": "SPDXRef-b", "relationshipType": "RUNTIME_DEPENDENCY_OF", "relatedSpdxElement": "SPDXRef-a" },
        { "spdxElementId": "SPDXRef-a", "relationshipType": "OTHER", "relatedSpdxElement": "SPDXRef-c" }
      ]
    }"#;

    /// #254
    #[test]
    fn refuses_a_nul_character() {
        let refused = parse_spdx(SPDX.replace("left-pad", r"left\u0000pad").as_bytes());
        assert!(
            matches!(&refused, Err(ParseError::Invalid(detail)) if detail.contains("NUL")),
            "{refused:?}"
        );
    }

    #[test]
    fn maps_packages_relationships_and_licenses() -> TestResult {
        let sbom = parse_spdx(SPDX.as_bytes())?;
        assert_eq!(sbom.spec_version, "SPDX-2.3");
        let names: Vec<_> = sbom.components.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["lodash", "left-pad", "nopurl"],
            "the root is not a component"
        );
        assert_eq!(
            sbom.components[0].purl.as_deref(),
            Some("pkg:npm/lodash@4.17.21")
        );
        assert_eq!(sbom.components[0].licenses, vec!["MIT"]);
        assert!(
            sbom.components[1].licenses.is_empty(),
            "NOASSERTION is no license"
        );
        assert_eq!(sbom.direct, vec![0, 2]);
        assert_eq!(sbom.edges, vec![(0, 1)]);
        Ok(())
    }

    #[test]
    fn version_2_2_is_read_and_other_versions_are_not() -> TestResult {
        let doc = br#"{ "spdxVersion": "SPDX-2.2", "packages": [ { "SPDXID": "SPDXRef-x", "name": "x" } ] }"#;
        let sbom = parse_spdx(doc)?;
        assert_eq!(sbom.spec_version, "SPDX-2.2");
        assert_eq!(
            sbom.direct,
            vec![0],
            "no described package: every package is direct"
        );
        let old = br#"{ "spdxVersion": "SPDX-2.1", "packages": [] }"#;
        assert!(matches!(parse_spdx(old), Err(ParseError::Unsupported(_))));
        let other = br#"{ "bomFormat": "CycloneDX" }"#;
        assert!(matches!(parse_spdx(other), Err(ParseError::Invalid(_))));
        assert!(matches!(parse_spdx(b"nope"), Err(ParseError::Invalid(_))));
        Ok(())
    }

    #[test]
    fn a_duplicate_id_or_a_package_without_a_name_is_invalid() {
        let twice = br#"{ "spdxVersion": "SPDX-2.3", "packages": [
          { "SPDXID": "SPDXRef-x", "name": "a" }, { "SPDXID": "SPDXRef-x", "name": "b" } ] }"#;
        assert!(matches!(parse_spdx(twice), Err(ParseError::Invalid(_))));
        let nameless =
            br#"{ "spdxVersion": "SPDX-2.3", "packages": [ { "SPDXID": "SPDXRef-x" } ] }"#;
        assert!(matches!(parse_spdx(nameless), Err(ParseError::Invalid(_))));
    }

    #[test]
    fn hostile_input_is_rejected_with_typed_errors() {
        let deep = format!("{}{}", "[".repeat(100), "]".repeat(100));
        assert!(matches!(
            parse_spdx(deep.as_bytes()),
            Err(ParseError::Limit(_))
        ));
        let long = format!(
            r#"{{ "spdxVersion": "SPDX-2.3", "packages": [ {{ "SPDXID": "SPDXRef-x", "name": "{}" }} ] }}"#,
            "n".repeat(5000)
        );
        assert!(matches!(
            parse_spdx(long.as_bytes()),
            Err(ParseError::Limit(_))
        ));
        let many = format!(
            r#"{{ "spdxVersion": "SPDX-2.3", "packages": [ {} ] }}"#,
            (0..100_001)
                .map(|i| format!(r#"{{ "SPDXID": "SPDXRef-{i}", "name": "p" }}"#))
                .collect::<Vec<_>>()
                .join(",")
        );
        assert!(matches!(
            parse_spdx(many.as_bytes()),
            Err(ParseError::Limit(_))
        ));
    }

    /// The same software in both formats gives the same graph (T7.4).
    #[test]
    fn the_same_software_in_both_formats_gives_the_same_graph() -> TestResult {
        let cyclonedx = r#"{ "bomFormat": "CycloneDX", "specVersion": "1.5",
          "metadata": { "component": { "bom-ref": "app", "type": "application", "name": "orders", "version": "2.16.0" } },
          "components": [
            { "bom-ref": "a", "type": "library", "name": "lodash", "version": "4.17.21", "purl": "pkg:npm/lodash@4.17.21" },
            { "bom-ref": "b", "type": "library", "name": "left-pad", "version": "1.3.0", "purl": "pkg:npm/left-pad@1.3.0" },
            { "bom-ref": "c", "type": "library", "name": "nopurl", "version": "1" } ],
          "dependencies": [ { "ref": "app", "dependsOn": ["a", "c"] }, { "ref": "a", "dependsOn": ["b"] } ] }"#;
        let graph = |s: &ParsedSbom| {
            let label = |c: &ParsedComponent| format!("{}@{}", c.name, c.version);
            let mut direct: Vec<_> = s.direct.iter().map(|&i| label(&s.components[i])).collect();
            let mut edges: Vec<_> = s
                .edges
                .iter()
                .map(|&(p, c)| (label(&s.components[p]), label(&s.components[c])))
                .collect();
            direct.sort();
            edges.sort();
            (direct, edges)
        };
        assert_eq!(
            graph(&parse_cyclonedx(cyclonedx.as_bytes())?),
            graph(&parse_spdx(SPDX.as_bytes())?)
        );
        Ok(())
    }
}

//! A corpus of hostile documents for both SBOM parsers (task T7.5): each is
//! answered with a typed error or a parsed result, never a panic or a hang.

use crate::{sbom_cyclonedx::parse_cyclonedx, sbom_spdx::parse_spdx};

fn cyclonedx(components: &str) -> String {
    format!(r#"{{"bomFormat":"CycloneDX","specVersion":"1.5","components":[{components}]}}"#)
}

fn spdx(packages: &str) -> String {
    format!(r#"{{"spdxVersion":"SPDX-2.3","SPDXID":"SPDXRef-DOCUMENT","packages":[{packages}]}}"#)
}

/// Inputs that are not an SBOM at all or break a limit: both parsers refuse them.
fn refused() -> Vec<(&'static str, Vec<u8>)> {
    let nested_objects = format!("{}1{}", r#"{"a":"#.repeat(200), "}".repeat(200));
    let nested_components = format!(
        r#"{{"bomFormat":"CycloneDX","specVersion":"1.5","components":[{}{}]}}"#,
        r#"{"type":"library","name":"x","components":["#.repeat(80),
        "]}".repeat(80)
    );
    vec![
        ("empty", Vec::new()),
        ("whitespace", b"   \n\t".to_vec()),
        ("null", b"null".to_vec()),
        ("array", b"[]".to_vec()),
        ("string", br#""CycloneDX""#.to_vec()),
        ("number", b"1".to_vec()),
        (
            "truncated",
            br#"{"bomFormat":"CycloneDX","specVersion":"1.5","compo"#.to_vec(),
        ),
        (
            "trailing garbage",
            br#"{"bomFormat":"CycloneDX"} {"#.to_vec(),
        ),
        ("invalid utf-8", vec![0xff, 0xfe, 0x7b, 0x7d]),
        ("nul bytes", vec![0; 4096]),
        ("not json", b"<bom/>".to_vec()),
        ("a million brackets", vec![b'['; 1_000_000]),
        ("a million closing brackets", vec![b']'; 1_000_000]),
        ("deeply nested objects", nested_objects.into_bytes()),
        ("deeply nested components", nested_components.into_bytes()),
        (
            "huge number",
            br#"{"bomFormat":1e999999,"specVersion":"1.5"}"#.to_vec(),
        ),
        (
            "more components than the limit",
            cyclonedx(&vec![r#"{"type":"library","name":"x","version":"1"}"#; 100_001].join(","))
                .into_bytes(),
        ),
        (
            "more packages than the limit",
            spdx(
                &vec![r#"{"SPDXID":"SPDXRef-p","name":"x","versionInfo":"1"}"#; 100_001].join(","),
            )
            .into_bytes(),
        ),
        (
            "a very long name",
            cyclonedx(&format!(
                r#"{{"type":"library","name":"{}","version":"1"}}"#,
                "n".repeat(100_000)
            ))
            .into_bytes(),
        ),
    ]
}

#[test]
fn every_refused_input_is_a_typed_error_for_both_parsers() {
    for (name, bytes) in refused() {
        assert!(
            parse_cyclonedx(&bytes).is_err(),
            "cyclonedx accepted {name}"
        );
        assert!(parse_spdx(&bytes).is_err(), "spdx accepted {name}");
    }
}

/// Odd but well-formed documents: any answer is fine, a panic or a hang is not.
#[test]
fn odd_documents_never_panic() {
    let cyclone = [
        cyclonedx(r#"{"type":"library","name":"a","version":"1","bom-ref":"a"},{"type":"library","name":"a","version":"1","bom-ref":"a"}"#),
        cyclonedx(r#"{"type":"library","name":"x","version":"1","purl":"pkg:npm/%00%ff@1"}"#),
        cyclonedx(&format!(
            r#"{{"type":"library","name":"x","version":"1","purl":"pkg:npm/{}@1"}}"#,
            "a".repeat(10_000)
        )),
        cyclonedx(r#"{"type":"library","name":"\u0000\u202e\u200b","version":"1"}"#),
        cyclonedx(r#""not an object",1,null,[]"#),
        cyclonedx(r#"{"name":["list"],"version":{"a":1},"type":7}"#),
        r#"{"bomFormat":"CycloneDX","specVersion":"1.5","bomFormat":"CycloneDX","components":[]}"#
            .to_owned(),
        r#"{"bomFormat":"CycloneDX","specVersion":"1.5","components":[{"type":"library","name":"a","version":"1","bom-ref":"a"}],"dependencies":[{"ref":"a","dependsOn":["a","a","missing"]}]}"#
            .to_owned(),
        r#"{"bomFormat":"CycloneDX","specVersion":"1.5","components":"none"}"#.to_owned(),
        r#"{"bomFormat":"CycloneDX","specVersion":"9.9","components":[]}"#.to_owned(),
    ];
    for document in &cyclone {
        let _ = parse_cyclonedx(document.as_bytes());
    }
    let spdx_documents = [
        spdx(r#"{"SPDXID":"SPDXRef-a","name":"a","versionInfo":"1"},{"SPDXID":"SPDXRef-a","name":"a","versionInfo":"1"}"#),
        spdx(r#"{"name":"x"}"#),
        spdx(r#"1,null,"x",[]"#),
        spdx(r#"{"SPDXID":"SPDXRef-a","name":"\u0000\u202e","versionInfo":"1","externalRefs":[{"referenceType":"purl","referenceLocator":"pkg:npm/%00"}]}"#),
        r#"{"spdxVersion":"SPDX-2.3","packages":[],"relationships":[{"spdxElementId":"SPDXRef-a","relationshipType":"DEPENDS_ON","relatedSpdxElement":"SPDXRef-a"}]}"#
            .to_owned(),
        r#"{"spdxVersion":"SPDX-2.3","packages":"none"}"#.to_owned(),
        r#"{"spdxVersion":"SPDX-9.9","packages":[]}"#.to_owned(),
    ];
    for document in &spdx_documents {
        let _ = parse_spdx(document.as_bytes());
    }
}

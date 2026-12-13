//! Drift check between the code and `api/openapi.yaml` (task T1.7).
//!
//! The code documents its operations with `utoipa` (`tracersaurus_api::openapi`).
//! For every operation the code documents, this test requires the same
//! `operationId`, method, path, response status codes and body shape as the
//! contract. Operations the code does not document yet are listed in
//! `NOT_DOCUMENTED_YET`: the list must match the contract exactly, so a new
//! contract operation, or a handler that gets documented, forces an edit here.
//! It only shrinks.
//!
//! Compared: structure (type, properties, required, items, nullability).
//! Not compared: descriptions, examples, formats, limits and enum values, which
//! live in the contract only. `$ref`s are resolved on both sides first.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SPEC: &str = include_str!("../../../../api/openapi.yaml");

/// Operations of the contract that no handler documents yet. Remove an entry in
/// the same change that documents the handler.
const NOT_DOCUMENTED_YET: &[&str] = &[
    "addDependency",
    "createApiKey",
    "createProject",
    "createService",
    "createStage",
    "downloadSbom",
    "getDependencyGraph",
    "getPackage",
    "getProject",
    "getSbom",
    "getSchedule",
    "getService",
    "getServiceVersion",
    "getStageRules",
    "getStagingBoard",
    "listApiKeys",
    "listDependencies",
    "listLabels",
    "listPackageDependents",
    "listProjects",
    "listSboms",
    "listServiceVersionDependents",
    "listServiceVersions",
    "listServices",
    "listStageEvents",
    "listStages",
    "listTagKeys",
    "putServiceVersion",
    "recordStageEvent",
    "removeDependency",
    "reorderStages",
    "revokeApiKey",
    "searchPackages",
    "setStageRules",
    "updatePackageTags",
    "updateProject",
    "updateService",
    "updateServiceVersion",
    "updateStage",
    "uploadSbom",
];

const METHODS: [&str; 5] = ["get", "put", "post", "patch", "delete"];

/// Follows `$ref`s inside the same document, so a shape compares equal whether
/// it is inline or a named schema.
fn resolve(doc: &Value, value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            if let Some(reference) = map.get("$ref").and_then(Value::as_str) {
                let target = reference
                    .strip_prefix('#')
                    .and_then(|pointer| doc.pointer(pointer))
                    .unwrap_or(&Value::Null);
                return resolve(doc, target);
            }
            Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), resolve(doc, v)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| resolve(doc, v)).collect()),
        other => other.clone(),
    }
}

/// The part of a schema both sides state: its type, object properties, the
/// required names and the item shape.
fn shape(doc: &Value, schema: &Value) -> Value {
    let schema = resolve(doc, schema);
    let mut out = serde_json::Map::new();
    if let Some(kind) = schema.get("type") {
        out.insert("type".into(), kind.clone());
    }
    if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
        let shaped: BTreeMap<_, _> = properties
            .iter()
            .map(|(k, v)| (k.clone(), shape(doc, v)))
            .collect();
        out.insert(
            "properties".into(),
            serde_json::to_value(shaped).unwrap_or(Value::Null),
        );
    }
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        let names: BTreeSet<_> = required.iter().filter_map(Value::as_str).collect();
        out.insert(
            "required".into(),
            serde_json::to_value(names).unwrap_or(Value::Null),
        );
    }
    if let Some(items) = schema.get("items") {
        out.insert("items".into(), shape(doc, items));
    }
    Value::Object(out)
}

#[derive(Debug, PartialEq)]
struct Operation {
    method: String,
    path: String,
    id: String,
    /// Status code to the shape of its `application/json` body (or null).
    responses: BTreeMap<String, Value>,
}

fn operations(doc: &Value) -> BTreeMap<String, Operation> {
    let mut found = BTreeMap::new();
    let Some(paths) = doc["paths"].as_object() else {
        return found;
    };
    for (path, item) in paths {
        for method in METHODS {
            let Some(operation) = item.get(method) else {
                continue;
            };
            let Some(id) = operation["operationId"].as_str() else {
                continue;
            };
            let mut responses = BTreeMap::new();
            if let Some(map) = operation["responses"].as_object() {
                for (code, response) in map {
                    let response = resolve(doc, response);
                    let body = response
                        .pointer("/content/application~1json/schema")
                        .map_or(Value::Null, |schema| shape(doc, schema));
                    responses.insert(code.clone(), body);
                }
            }
            found.insert(
                id.to_owned(),
                Operation {
                    method: method.to_uppercase(),
                    path: path.clone(),
                    id: id.to_owned(),
                    responses,
                },
            );
        }
    }
    found
}

/// What differs, one line per difference; empty when the code matches the contract.
fn drift(code: &BTreeMap<String, Operation>, spec: &BTreeMap<String, Operation>) -> Vec<String> {
    let mut problems = Vec::new();
    for (id, documented) in code {
        let Some(contract) = spec.get(id) else {
            problems.push(format!("{id}: documented in code, not in the contract"));
            continue;
        };
        if documented.method != contract.method || documented.path != contract.path {
            problems.push(format!(
                "{id}: code says {} {}, contract says {} {}",
                documented.method, documented.path, contract.method, contract.path
            ));
        }
        for (code_status, body) in &documented.responses {
            match contract.responses.get(code_status) {
                None => problems.push(format!(
                    "{id}: response {code_status} is not in the contract"
                )),
                Some(expected) if expected != body => {
                    problems.push(format!("{id}: response {code_status} body differs:\n  code:     {body}\n  contract: {expected}"));
                }
                Some(_) => {}
            }
        }
        for status in contract.responses.keys() {
            if !documented.responses.contains_key(status) {
                problems.push(format!(
                    "{id}: response {status} is in the contract, not documented in code"
                ));
            }
        }
    }
    problems
}

fn spec() -> Result<Value, Box<dyn std::error::Error>> {
    Ok(serde_norway::from_str(SPEC)?)
}

fn generated() -> Result<Value, Box<dyn std::error::Error>> {
    Ok(serde_json::to_value(tracersaurus_api::openapi::document())?)
}

#[test]
fn the_code_matches_the_contract() -> TestResult {
    let problems = drift(&operations(&generated()?), &operations(&spec()?));
    assert!(
        problems.is_empty(),
        "code and contract differ:\n{}",
        problems.join("\n")
    );
    Ok(())
}

#[test]
fn every_contract_operation_is_documented_or_listed() -> TestResult {
    let documented: BTreeSet<String> = operations(&generated()?).into_keys().collect();
    let listed: BTreeSet<String> = NOT_DOCUMENTED_YET.iter().map(|s| (*s).to_owned()).collect();
    let all: BTreeSet<String> = operations(&spec()?).into_keys().collect();

    let both: Vec<_> = documented.intersection(&listed).collect();
    assert!(
        both.is_empty(),
        "documented now, remove from NOT_DOCUMENTED_YET: {both:?}"
    );
    let covered: BTreeSet<String> = documented.union(&listed).cloned().collect();
    let missing: Vec<_> = all.difference(&covered).collect();
    assert!(
        missing.is_empty(),
        "contract operations neither documented nor listed: {missing:?}"
    );
    let stale: Vec<_> = covered.difference(&all).collect();
    assert!(stale.is_empty(), "not in the contract any more: {stale:?}");
    Ok(())
}

// The check must catch drift: change the contract on one side and it fails.

fn drifted(edit: impl Fn(&mut Value)) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let mut changed = spec()?;
    edit(&mut changed);
    Ok(drift(&operations(&generated()?), &operations(&changed)))
}

#[test]
fn a_renamed_property_is_drift() -> TestResult {
    let problems = drifted(|doc| {
        let properties = doc
            .pointer_mut("/components/schemas/Me/properties")
            .and_then(Value::as_object_mut);
        if let Some(properties) = properties
            && let Some(v) = properties.remove("displayName")
        {
            properties.insert("name".into(), v);
        }
    })?;
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("getMe: response 200 body differs")),
        "{problems:?}"
    );
    Ok(())
}

#[test]
fn a_changed_type_is_drift() -> TestResult {
    let problems = drifted(|doc| {
        if let Some(v) = doc.pointer_mut("/components/schemas/Me/properties/devMode/type") {
            *v = Value::String("string".into());
        }
    })?;
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("getMe: response 200 body differs")),
        "{problems:?}"
    );
    Ok(())
}

#[test]
fn a_removed_response_is_drift() -> TestResult {
    let problems = drifted(|doc| {
        if let Some(responses) = doc
            .pointer_mut("/paths/~1me/get/responses")
            .and_then(Value::as_object_mut)
        {
            responses.remove("401");
        }
    })?;
    assert!(
        problems
            .iter()
            .any(|p| p.contains("response 401 is not in the contract")),
        "{problems:?}"
    );
    Ok(())
}

#[test]
fn a_moved_path_is_drift() -> TestResult {
    let problems = drifted(|doc| {
        let paths = doc.get_mut("paths").and_then(Value::as_object_mut);
        if let Some((paths, v)) = paths.and_then(|p| p.remove("/me").map(|v| (p, v))) {
            paths.insert("/whoami".into(), v);
        }
    })?;
    assert!(
        problems.iter().any(|p| p.contains("code says GET /me")),
        "{problems:?}"
    );
    Ok(())
}

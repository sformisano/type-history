//! Pure `record-nested` candidate: record the nested history version that each
//! frozen field already holds, and change nothing else.
use super::check::compare_ledgers;
use crate::check_report::{Diagnostic, DiagnosticCode};
use crate::contract::ToolContract;
use crate::options::NestedChoice;
use crate::Result;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::collections::btree_map::{BTreeMap, Entry};
use type_history_codegen::diagnostics::{
    compare_shapes, readable_path, shape_at_mut, DifferenceCode,
};
use type_history_codegen::json_schema::JsonSchemaDocument;
use type_history_codegen::ledger::HistoryLedger;
use type_history_core::resolved::SchemaShape;

#[cfg(test)]
mod tests;

const KEYWORD: &str = "x-type-history-version";

/// Result of one all-or-nothing `record-nested` decision.
#[derive(Debug)]
pub(crate) enum Recording<M> {
    /// No frozen field lacks a recorded nested version.
    Nothing,
    /// One line for each field the run cannot decide; nothing may be written.
    Refused(Vec<String>),
    /// The complete candidate and one line for each recorded version.
    Recorded(HistoryLedger<M>, Vec<String>),
}

/// Decide every unrecorded field of one package, or refuse the whole run.
pub(crate) fn record_candidate<M: Clone + Eq + Serialize + DeserializeOwned>(
    saved: &HistoryLedger<M>,
    observed: &HistoryLedger<M>,
    choices: &[NestedChoice],
    contract: &ToolContract,
    package: &str,
) -> Result<Recording<M>> {
    let check = format!("cargo {} check --package {package}", contract.command);
    let unrecorded = DiagnosticCode::Shape(DifferenceCode::NestedVersionUnrecorded);
    let findings = compare_ledgers(saved, observed, false, None, None)?
        .into_iter()
        .filter(|finding| finding.code == unrecorded)
        .map(|finding| Ok((field_name(&finding)?, finding)))
        .collect::<Result<Vec<_>>>()?;
    let mut refusals = Vec::new();
    // A mistyped field must never be ignored silently.
    for choice in choices {
        if !findings.iter().any(|(field, _)| *field == choice.field) {
            refusals.push(format!(
                "{package}: refused {}: {} does not need a recorded nested version; `{check}` lists the fields that do",
                choose_argument(&choice.field, &choice.nested, choice.version),
                choice.field
            ));
        }
    }
    if findings.is_empty() && refusals.is_empty() {
        return Ok(Recording::Nothing);
    }
    let mut shapes = BTreeMap::new();
    let mut lines = Vec::new();
    for (field, finding) in &findings {
        let (name, version) = (
            finding.stable_name.clone().unwrap_or_default(),
            finding.version.unwrap_or_default(),
        );
        let frozen = node(saved, &name, version, finding)?;
        let actual = node(observed, &name, version, finding)?;
        let SchemaShape::Version {
            stable_name: nested,
            ..
        } = &actual
        else {
            return Err(format!("{field} does not hold a nested history in the source").into());
        };
        let choice = choices.iter().find(|choice| choice.field == *field);
        let chosen = match decide(&frozen, &actual, field, saved, observed, choice, &check) {
            Ok(chosen) => chosen,
            Err(reason) => {
                refusals.push(format!("{package}: refused {field}: {reason}"));
                continue;
            }
        };
        let shape = match shapes.entry((name.clone(), version)) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(document(saved, &name, version)?.shape()),
        };
        let target = shape_at_mut(shape, &finding.path).ok_or("unresolved nested path")?;
        let value = std::mem::replace(target, SchemaShape::Bool);
        *target = SchemaShape::Version {
            stable_name: nested.clone(),
            version: chosen,
            value: Box::new(value),
        };
        // A version of another package is frozen there, not here.
        let unfrozen = observed.entries().contains_key(nested)
            && saved
                .snapshot(nested, chosen)
                .is_none_or(|entry| entry.reset_draft);
        lines.push(format!(
            "recorded {nested} V{chosen} in {field}{}",
            if unfrozen { " (not yet frozen)" } else { "" }
        ));
    }
    if !refusals.is_empty() {
        return Ok(Recording::Refused(refusals));
    }
    let mut entries = saved.entries().clone();
    for ((name, version), shape) in shapes {
        let entry = entries
            .get_mut(&name)
            .and_then(|versions| versions.get_mut(&version))
            .ok_or("recorded entry missing from the ledger")?;
        let rewritten =
            JsonSchemaDocument::from_shape(&shape.normalized(), entry.schema.identity());
        if !only_keyword_changed(entry.schema.as_value(), rewritten.as_value()) {
            return Ok(Recording::Refused(vec![format!(
                "{package}: refused {name} V{version}: recording its nested versions would change more than `{KEYWORD}`; nothing was written; please report this as a Type History bug"
            )]));
        }
        entry.schema = rewritten;
    }
    let candidate = HistoryLedger::from_entries(entries, saved.schema_identity().clone())?;
    // The recorded versions must be the ones the source names, and nothing else may differ.
    let remaining = compare_ledgers(&candidate, observed, false, None, None)?;
    if let Some(first) = remaining.first() {
        return Ok(Recording::Refused(vec![format!(
            "{package}: refused: the source also differs from the frozen ledger in ways record-nested does not record (first: {} {}); run `{check}`, fix what it reports, then run record-nested again",
            first.code,
            field_name(first)?
        )]));
    }
    Ok(Recording::Recorded(candidate, lines))
}

/// The rule for one field. The source names the nested history and its current
/// version; only that version can pass the final comparison with the source.
fn decide<M: Clone + Eq + Serialize + DeserializeOwned>(
    frozen: &SchemaShape,
    actual: &SchemaShape,
    field: &str,
    saved: &HistoryLedger<M>,
    observed: &HistoryLedger<M>,
    choice: Option<&NestedChoice>,
    check: &str,
) -> std::result::Result<u32, String> {
    let SchemaShape::Version {
        stable_name: nested,
        version: current,
        ..
    } = actual
    else {
        unreachable!("the caller passes the nested version node");
    };
    let current = *current;
    let named = format!("{nested} V{current}");
    // Versions of a history of this package whose structure is the frozen field's.
    // A frozen version counts as frozen; the unfrozen newest version counts as observed.
    let matching = observed.entries().get(nested).map(|versions| {
        versions
            .iter()
            .filter(|(version, draft)| {
                let entry = saved
                    .snapshot(nested, **version)
                    .filter(|entry| !entry.reset_draft)
                    .unwrap_or(draft);
                same_structure(frozen, &entry.schema.shape())
            })
            .map(|(version, _)| *version)
            .collect::<Vec<_>>()
    });
    let list = |versions: &[u32], separator: &str| {
        versions
            .iter()
            .map(|version| format!("{nested} V{version}"))
            .collect::<Vec<_>>()
            .join(separator)
    };
    let argument = |version| choose_argument(field, nested, version);
    if !same_structure(frozen, actual) {
        return Err(match matching.as_deref() {
            Some([]) | None => format!(
                "its frozen structure also differs from {named}, which the source names here; run `{check}`, restore the frozen structure, then run record-nested again"
            ),
            Some(versions) => format!(
                "its frozen structure differs from {named}, which the source names here, and matches {}; name the version that wrote the stored records at this field in the source, then run record-nested again",
                list(versions, " and ")
            ),
        });
    }
    let Some(choice) = choice else {
        return match matching.as_deref() {
            Some([only]) if *only == current => Ok(current),
            None => Err(format!(
                "{nested} belongs to another package, so record-nested cannot compare its versions; if the stored records were written with {named}, which the source names here, add {}",
                argument(current)
            )),
            Some([]) => Err(format!(
                "no version of {nested} has this field's frozen structure; run `{check}`, fix what it reports, then run record-nested again"
            )),
            Some(versions) if versions.contains(&current) => Err(format!(
                "{} have this field's frozen structure, and only you know which one wrote the stored records; make the source name that version at this field (it now names {named}), then add {}",
                list(versions, " and "),
                versions
                    .iter()
                    .map(|version| argument(*version))
                    .collect::<Vec<_>>()
                    .join(" or ")
            )),
            Some(versions) => Err(format!(
                "the source names {named} here, but only {} has this field's frozen structure; name that version at this field in the source, then run record-nested again",
                list(versions, " and ")
            )),
        };
    };
    if choice.nested != *nested {
        return Err(format!(
            "--choose names {}, but the source holds {nested} at this field; use {}",
            choice.nested,
            argument(current)
        ));
    }
    if let Some(versions) = matching
        .as_deref()
        .filter(|versions| !versions.contains(&choice.version))
    {
        return Err(format!(
            "{nested} V{} does not have this field's frozen structure; {}",
            choice.version,
            if versions.is_empty() {
                format!("no version of {nested} has it; run `{check}` and fix what it reports")
            } else {
                format!("choose {}", list(versions, " or "))
            }
        ));
    }
    if choice.version != current {
        return Err(format!(
            "the source names {named} here, not the chosen {nested} V{}; name {nested} V{} at this field in the source first, then run record-nested again with the same --choose",
            choice.version, choice.version
        ));
    }
    Ok(current)
}

/// Same structure: only nested version identities differ, at any depth.
fn same_structure(frozen: &SchemaShape, other: &SchemaShape) -> bool {
    compare_shapes(frozen, other).iter().all(|difference| {
        matches!(
            difference.code,
            DifferenceCode::NestedVersionChanged | DifferenceCode::NestedVersionUnrecorded
        )
    })
}

/// The field exactly as `check` prints it, which `--choose` repeats.
fn field_name(finding: &Diagnostic) -> Result<String> {
    Ok(format!(
        "{} V{} {}",
        finding
            .stable_name
            .as_deref()
            .ok_or("finding without history")?,
        finding.version.ok_or("finding without version")?,
        readable_path(&finding.path)
    ))
}

/// The argument to add, quoted for a POSIX shell because paths hold `"`.
fn choose_argument(field: &str, nested: &str, version: u32) -> String {
    format!(
        "--choose '{}'",
        format!("{field}={nested} V{version}").replace('\'', r"'\''")
    )
}

fn document<'a, M: Clone + Eq + Serialize + DeserializeOwned>(
    ledger: &'a HistoryLedger<M>,
    name: &str,
    version: u32,
) -> Result<&'a JsonSchemaDocument> {
    Ok(&ledger
        .snapshot(name, version)
        .ok_or("finding names an entry outside the ledger")?
        .schema)
}

/// The node a finding names; navigation may rewrite a copy, never the ledger.
fn node<M: Clone + Eq + Serialize + DeserializeOwned>(
    ledger: &HistoryLedger<M>,
    name: &str,
    version: u32,
    finding: &Diagnostic,
) -> Result<SchemaShape> {
    let mut shape = document(ledger, name, version)?.shape();
    Ok(shape_at_mut(&mut shape, &finding.path)
        .ok_or("unresolved nested path")?
        .clone())
}

/// The rewrite guard: with every recorded version removed, both documents are equal.
pub(super) fn only_keyword_changed(old: &Value, new: &Value) -> bool {
    fn strip(value: &Value) -> Value {
        match value {
            Value::Object(object) => Value::Object(
                object
                    .iter()
                    .filter(|(key, _)| *key != KEYWORD)
                    .map(|(key, value)| (key.clone(), strip(value)))
                    .collect(),
            ),
            Value::Array(items) => Value::Array(items.iter().map(strip).collect()),
            other => other.clone(),
        }
    }
    strip(old) == strip(new)
}

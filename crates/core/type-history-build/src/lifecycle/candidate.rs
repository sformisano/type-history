//! Pure candidate algorithms preserve frozen shapes, metadata, and reservations.
use super::check::{compare_ledgers, explain_unrecorded, record_nested_hint};
use super::record::without_recorded_versions;
use crate::check_report::{CheckCode, DiagnosticCode};
use crate::contract::ToolContract;
use crate::options::LifecycleOptions;
use crate::Result;
use serde::{de::DeserializeOwned, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use type_history_codegen::diagnostics::{compare_shapes, readable_path, shape_at, DifferenceCode};
use type_history_codegen::json_schema::JsonSchemaDocument;
use type_history_codegen::ledger::HistoryLedger;
use type_history_core::resolved::{SchemaShape, NESTED_VERSION_KEY};

/// Refuse the first difference between the frozen ledger and the source, with
/// the same hint as `check`.
pub(crate) fn compare_frozen<M: Clone + Eq + Serialize + DeserializeOwned>(
    saved: &HistoryLedger<M>,
    observed: &HistoryLedger<M>,
    contract: &ToolContract,
    package: &str,
) -> Result<()> {
    let mut findings = compare_ledgers(saved, observed, false, None, None)?;
    explain_unrecorded(&mut findings, &record_nested_hint(contract, package));
    if let Some(finding) = findings.first() {
        let stable_name = finding.stable_name.as_deref().unwrap_or("<unknown>");
        let version = finding.version.unwrap_or_default();
        let description = match finding.code {
            DiagnosticCode::Check(CheckCode::MetadataChanged) => "history metadata changed",
            DiagnosticCode::Check(CheckCode::HistoryMissing | CheckCode::VersionMissing) => {
                "retained history missing from source/export"
            }
            _ => "frozen history shape changed",
        };
        return Err(format!("{description}: {stable_name} V{version}; {}", finding.hint).into());
    }
    Ok(())
}

pub(crate) fn freeze_candidate<M: Clone + Eq + Serialize + DeserializeOwned>(
    saved: &HistoryLedger<M>,
    observed: &HistoryLedger<M>,
    options: &LifecycleOptions,
    contract: &ToolContract,
    package: &str,
) -> Result<HistoryLedger<M>> {
    compare_frozen(saved, observed, contract, package)?;
    if options.selected.is_none()
        && saved
            .entries()
            .values()
            .flat_map(|versions| versions.values())
            .any(|entry| entry.reset_draft)
    {
        return Err(format!(
            "package freeze refuses reset reservations; select exact --{} and --version",
            contract.selector
        )
        .into());
    }
    if let Some((stable_name, version)) = &options.selected {
        if observed.snapshot(stable_name, *version).is_none() {
            return Err(
                format!("selected history is not declared: {stable_name} V{version}").into(),
            );
        }
    }
    let mut candidate = saved.entries().clone();
    for (stable_name, versions) in observed.entries() {
        for (version, actual) in versions {
            if options
                .selected
                .as_ref()
                .is_some_and(|(selected, selected_version)| {
                    selected != stable_name || selected_version != version
                })
            {
                continue;
            }
            let versions = candidate.entry(stable_name.clone()).or_default();
            if versions.get(version).is_none_or(|entry| entry.reset_draft) {
                versions.insert(*version, actual.clone());
            }
        }
    }
    HistoryLedger::from_entries(candidate, saved.schema_identity().clone()).map_err(Into::into)
}
pub(crate) fn reset_candidate<M: Clone + Eq + Serialize + DeserializeOwned>(
    saved: &HistoryLedger<M>,
    options: &LifecycleOptions,
) -> Result<HistoryLedger<M>> {
    let (stable_name, version) = options
        .selected
        .as_ref()
        .ok_or("reset requires an exact stable name/version")?;
    let mut candidate = saved.entries().clone();
    let versions = candidate
        .get_mut(stable_name)
        .ok_or("reset requires an existing frozen stable name")?;
    if versions.last_key_value().map(|(head, _)| head) != Some(version) {
        return Err("reset only permits the highest retained frozen version".into());
    }
    let entry = versions
        .get_mut(version)
        .ok_or("reset requires a frozen version")?;
    if options.undo && !entry.reset_draft {
        return Err("undo requires an existing reset reservation".into());
    }
    if !options.undo && entry.reset_draft {
        return Err("selected version already has a reset reservation".into());
    }
    entry.reset_draft = !options.undo;
    HistoryLedger::from_entries(candidate, saved.schema_identity().clone()).map_err(Into::into)
}
pub(crate) fn import_candidate<M: Clone + Eq + Serialize + DeserializeOwned>(
    saved: &HistoryLedger<M>,
    checked_path: &Path,
    contract: &ToolContract,
    package: &str,
) -> Result<HistoryLedger<M>> {
    let imported = HistoryLedger::read_file(checked_path, saved.schema_identity().clone())?;
    for versions in imported.entries().values() {
        if versions.values().any(|snapshot| snapshot.reset_draft) {
            return Err("import cannot create or clear reset reservations".into());
        }
    }
    for (stable_name, versions) in saved.entries() {
        for (version, existing) in versions {
            let Some(entry) = imported.snapshot(stable_name, *version) else {
                return Err(format!(
                    "import changes or deletes existing authority: {stable_name} V{version}"
                )
                .into());
            };
            // The existing entry with its recorded versions removed: an older file.
            if entry.metadata == existing.metadata
                && entry.reset_draft == existing.reset_draft
                && entry.schema != existing.schema
                && *entry.schema.as_value() == without_recorded_versions(existing.schema.as_value())
            {
                return Err(unrecorded_import(contract, package).into());
            }
            if entry != existing {
                return Err(format!(
                    "import changes or deletes existing authority: {stable_name} V{version}"
                )
                .into());
            }
        }
    }
    Ok(imported)
}
/// An imported file must equal the source. A file written before nested versions
/// were recorded never does, so say how to bring it forward.
pub(crate) fn import_matches_source<M: Clone + Eq + Serialize + DeserializeOwned>(
    imported: &HistoryLedger<M>,
    observed: &HistoryLedger<M>,
    contract: &ToolContract,
    package: &str,
) -> Result<()> {
    if imported.entries() == observed.entries() {
        return Ok(());
    }
    let unrecorded = DiagnosticCode::Shape(DifferenceCode::NestedVersionUnrecorded);
    if compare_ledgers(imported, observed, false, None, None)?
        .iter()
        .any(|finding| finding.code == unrecorded)
    {
        return Err(unrecorded_import(contract, package).into());
    }
    Err("import must contain the complete compiler-resolved retained inventory and shapes".into())
}

fn unrecorded_import(contract: &ToolContract, package: &str) -> String {
    format!(
        "this file records no version (`{NESTED_VERSION_KEY}`) for a nested history that the source holds; import it with the Type History release and the source that wrote it, then upgrade and run `cargo {} record-nested --package {package}`",
        contract.command
    )
}

/// Each link from a frozen entry to a version of a history of this package
/// that the same ledger has not frozen, as (entry, path, nested version).
fn unfrozen_links<M: Clone + Eq + Serialize + DeserializeOwned>(
    ledger: &HistoryLedger<M>,
    observed: &HistoryLedger<M>,
) -> Result<BTreeSet<(String, String, String)>> {
    let mut links = BTreeSet::new();
    for (stable_name, versions) in ledger.entries() {
        for (version, entry) in versions.iter().filter(|(_, entry)| !entry.reset_draft) {
            let shape = entry.schema.shape();
            // Each recorded version differs from the same document without it.
            let plain = JsonSchemaDocument::from_normalized(without_recorded_versions(
                entry.schema.as_value(),
            ))?
            .shape();
            for difference in compare_shapes(&shape, &plain) {
                let Some(SchemaShape::Version {
                    stable_name: nested,
                    version: number,
                    ..
                }) = shape_at(&shape, &difference.path)
                else {
                    continue;
                };
                let frozen = ledger
                    .snapshot(&nested, number)
                    .is_some_and(|nested| !nested.reset_draft);
                if observed.entries().contains_key(&nested) && !frozen {
                    links.insert((
                        format!("{stable_name} V{version}"),
                        readable_path(&difference.path),
                        format!("{nested} V{number}"),
                    ));
                }
            }
        }
    }
    Ok(links)
}

/// A frozen entry must not newly record an unfrozen version of a history of
/// this package: a draft can change meaning without changing structure. Links
/// that the ledger held before the command stay allowed.
pub(crate) fn new_unfrozen_links<M: Clone + Eq + Serialize + DeserializeOwned>(
    before: &HistoryLedger<M>,
    candidate: &HistoryLedger<M>,
    observed: &HistoryLedger<M>,
    reset: bool,
) -> Result<Vec<String>> {
    let existing = unfrozen_links(before, observed)?;
    Ok(unfrozen_links(candidate, observed)?
        .difference(&existing)
        .map(|(entry, path, nested)| {
            if reset {
                format!("{entry} {path} records {nested}; reset {entry} first")
            } else {
                format!("{entry} {path} holds {nested}, which is not frozen; freeze {nested} first")
            }
        })
        .collect())
}

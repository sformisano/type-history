//! Pure candidate algorithms preserve frozen shapes, metadata, and reservations.
use super::check::{compare_ledgers, explain_unrecorded, record_nested_hint};
use super::record::{without_recorded_versions, OtherLedgers};
use crate::check_report::{CheckCode, DiagnosticCode};
use crate::contract::ToolContract;
use crate::options::LifecycleOptions;
use crate::Result;
use serde::{de::DeserializeOwned, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use type_history_codegen::diagnostics::{nested_versions, readable_path, DifferenceCode};
use type_history_codegen::ledger::HistoryLedger;
use type_history_core::resolved::NESTED_VERSION_KEY;

/// Refuse the first difference between the frozen ledger and the source, with
/// the same hint as `check`. `undone` is the reservation that `reset --undo`
/// closes: when it records no nested version, only an exact `freeze` closes it.
pub(crate) fn compare_frozen<M: Clone + Eq + Serialize + DeserializeOwned>(
    saved: &HistoryLedger<M>,
    observed: &HistoryLedger<M>,
    contract: &ToolContract,
    package: &str,
    undone: Option<&(String, u32)>,
) -> Result<()> {
    let mut findings = compare_ledgers(saved, observed, false, None, None)?;
    explain_unrecorded(&mut findings, &record_nested_hint(contract, package));
    if let Some((stable_name, version)) = undone {
        let unrecorded = DiagnosticCode::Shape(DifferenceCode::NestedVersionUnrecorded);
        for finding in findings.iter_mut().filter(|finding| {
            finding.code == unrecorded
                && finding.stable_name.as_ref() == Some(stable_name)
                && finding.version == Some(*version)
        }) {
            finding.hint = format!(
                "the reset reservation records no version for the nested history at this field, so undo cannot restore it; close the reservation with `cargo {} freeze --package {package} --{} {stable_name} --version {version}`",
                contract.command, contract.selector
            );
        }
    }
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
    compare_frozen(saved, observed, contract, package, None)?;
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

/// One nested version that a frozen entry records: the entry, the path as
/// `check` prints it, and the nested history's stable name and version.
#[derive(Clone, PartialEq, Eq)]
struct Link {
    entry: String,
    path: String,
    nested: String,
    version: u32,
}

impl Link {
    fn named(&self) -> String {
        format!("{} V{}", self.nested, self.version)
    }
}

/// Every link from a frozen entry of `ledger`.
fn links<M: Clone + Eq + Serialize + DeserializeOwned>(ledger: &HistoryLedger<M>) -> Vec<Link> {
    let mut links = Vec::new();
    for (stable_name, versions) in ledger.entries() {
        for (version, entry) in versions.iter().filter(|(_, entry)| !entry.reset_draft) {
            links.extend(
                nested_versions(&entry.schema.shape())
                    .into_iter()
                    .map(|found| Link {
                        entry: format!("{stable_name} V{version}"),
                        path: readable_path(&found.path),
                        nested: found.stable_name,
                        version: found.version,
                    }),
            );
        }
    }
    links
}

fn frozen_in<M: Clone + Eq + Serialize + DeserializeOwned>(
    ledger: &HistoryLedger<M>,
    stable_name: &str,
    version: u32,
) -> bool {
    ledger
        .snapshot(stable_name, version)
        .is_some_and(|entry| !entry.reset_draft)
}

/// Whether the version that a link names is frozen in the package that owns it.
#[derive(Clone, PartialEq, Eq)]
enum Status {
    Frozen,
    /// Not frozen in this package.
    Local,
    /// Not frozen in the one other package that defines or declares the history.
    Other(String),
    /// Several other packages define or declare the history, and not every
    /// ledger holds the version frozen; each package, with its ledger if any.
    Several(Vec<String>),
    /// No readable ledger and no local package defines the history.
    Unknown,
}

/// The lines of the freeze-order rule for one command: refusals, then notes.
pub(crate) struct FreezeOrder {
    pub(crate) refusals: Vec<String>,
    pub(crate) notes: Vec<String>,
}

/// A frozen entry must not newly record a nested version that is not frozen:
/// a draft can change meaning without changing structure. A history of this
/// package is decided by this ledger; a history of other packages must be frozen
/// in every ledger that defines it. `declared` maps a stable name to the other
/// local packages that declare it, for histories that no ledger defines yet.
/// Links that the ledgers held before the command stay allowed.
pub(crate) fn freeze_order<M: Clone + Eq + Serialize + DeserializeOwned>(
    before: &HistoryLedger<M>,
    candidate: &HistoryLedger<M>,
    observed: &HistoryLedger<M>,
    others: &OtherLedgers<M>,
    declared: &BTreeMap<String, Vec<String>>,
    reset: bool,
) -> FreezeOrder {
    let status = |ledger: &HistoryLedger<M>, link: &Link| {
        let (nested, version) = (link.nested.as_str(), link.version);
        if observed.entries().contains_key(nested) || ledger.entries().contains_key(nested) {
            return if frozen_in(ledger, nested, version) {
                Status::Frozen
            } else {
                Status::Local
            };
        }
        let defining = others.defining(nested).collect::<Vec<_>>();
        let mut packages = match defining.as_slice() {
            [] => declared.get(nested).cloned().unwrap_or_default(),
            _ if defining
                .iter()
                .all(|other| frozen_in(&other.ledger, nested, version)) =>
            {
                return Status::Frozen
            }
            [one] => vec![one.package.clone()],
            _ => defining
                .iter()
                .map(|other| format!("{} ({})", other.package, other.path.display()))
                .collect(),
        };
        match packages.len() {
            0 => Status::Unknown,
            1 => Status::Other(packages.remove(0)),
            _ => Status::Several(packages),
        }
    };
    let existing = links(before)
        .into_iter()
        .map(|link| {
            let status = status(before, &link);
            (link, status)
        })
        .collect::<Vec<_>>();
    let mut order = FreezeOrder {
        refusals: Vec::new(),
        notes: Vec::new(),
    };
    for link in links(candidate) {
        let status = status(candidate, &link);
        if status == Status::Frozen || existing.contains(&(link.clone(), status.clone())) {
            continue;
        }
        let (entry, path, named) = (&link.entry, &link.path, link.named());
        match status {
            Status::Frozen => {}
            Status::Local if reset => order
                .refusals
                .push(format!("{entry} {path} records {named}; reset {entry} first")),
            Status::Local => order.refusals.push(format!(
                "{entry} {path} holds {named}, which is not frozen; freeze {named} first"
            )),
            Status::Other(package) => order.refusals.push(format!(
                "{entry} {path} holds {named}, which is not frozen in package {package}; freeze {named} there first"
            )),
            Status::Several(packages) => order.refusals.push(format!(
                "{entry} {path} holds {named}, but more than one package defines {}: {}; not all of them hold {named} frozen, and this command cannot tell which one the field holds",
                link.nested,
                packages.join(" and ")
            )),
            Status::Unknown => order.notes.push(format!(
                "note: {entry} {path} holds {named}; no readable ledger and no local package defines {}{}, so this command cannot check that {named} is frozen",
                link.nested,
                others
                    .unreadable
                    .iter()
                    .map(|file| format!(" ({file})"))
                    .collect::<String>()
            )),
        }
    }
    // A frozen entry of another package must not lose the version it records.
    for other in &others.ledgers {
        for link in links(&other.ledger) {
            if observed.entries().contains_key(&link.nested)
                && frozen_in(before, &link.nested, link.version)
                && !frozen_in(candidate, &link.nested, link.version)
            {
                let (package, entry) = (&other.package, &link.entry);
                order.refusals.push(format!(
                    "package {package}: {entry} {} records {}; reset {entry} in {package} first",
                    link.path,
                    link.named()
                ));
            }
        }
    }
    order
}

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
use std::path::PathBuf;
use type_history_codegen::diagnostics::{
    compare_shapes, readable_path, record_version_at, shape_at, DifferenceCode,
};
use type_history_codegen::json_schema::JsonSchemaDocument;
use type_history_codegen::ledger::HistoryLedger;
use type_history_core::resolved::{SchemaShape, NESTED_VERSION_KEY};

#[cfg(test)]
mod tests;

/// Result of one all-or-nothing `record-nested` decision.
#[derive(Debug)]
pub(crate) enum Recording<M> {
    /// One line for each field the run cannot decide; nothing may be written.
    Refused(Vec<String>),
    /// The complete candidate and one line for each recorded version. With no
    /// line, the candidate is the saved ledger.
    Recorded(HistoryLedger<M>, Vec<String>),
}

/// The ledgers of the other packages in the Cargo graph, which define the
/// nested histories that this package does not.
pub(crate) struct OtherLedgers<M> {
    /// This package's own ledger file, named in messages.
    pub(crate) local: PathBuf,
    /// Each readable ledger of another package.
    pub(crate) ledgers: Vec<OtherLedger<M>>,
    /// Each ledger file that exists but cannot be read, as `PATH cannot be read: ERROR`.
    pub(crate) unreadable: Vec<String>,
}

#[cfg(test)]
impl<M: Clone> OtherLedgers<M> {
    /// This package's ledger at `/shop/type-history/schemas.json`, and each
    /// other ledger at `/PACKAGE/type-history/schemas.json`.
    pub(crate) fn for_tests(ledgers: &[(&str, &HistoryLedger<M>)]) -> Self {
        let path = |package: &str| PathBuf::from(format!("/{package}/type-history/schemas.json"));
        Self {
            local: path("shop"),
            ledgers: ledgers
                .iter()
                .map(|(package, ledger)| OtherLedger {
                    package: (*package).to_owned(),
                    path: path(package),
                    ledger: (*ledger).clone(),
                })
                .collect(),
            unreadable: Vec::new(),
        }
    }
}

/// One readable ledger of another package.
pub(crate) struct OtherLedger<M> {
    /// The package's name.
    pub(crate) package: String,
    /// The ledger file, as the package's source holds it.
    pub(crate) path: PathBuf,
    /// The ledger's entries.
    pub(crate) ledger: HistoryLedger<M>,
}

impl<M: Clone + Eq + Serialize + DeserializeOwned> OtherLedgers<M> {
    /// The other ledgers that define `stable_name`.
    pub(crate) fn defining<'a>(
        &'a self,
        stable_name: &'a str,
    ) -> impl Iterator<Item = &'a OtherLedger<M>> + 'a {
        self.ledgers
            .iter()
            .filter(move |other| other.ledger.entries().contains_key(stable_name))
    }
}

/// Decide every unrecorded field of one package, or refuse the whole run.
pub(crate) fn record_candidate<M: Clone + Eq + Serialize + DeserializeOwned>(
    saved: &HistoryLedger<M>,
    observed: &HistoryLedger<M>,
    others: &OtherLedgers<M>,
    choices: &[NestedChoice],
    contract: &ToolContract,
    package: &str,
    dependency_has_draft: impl Fn(&str) -> bool,
) -> Result<Recording<M>> {
    let check = format!("cargo {} check --package {package}", contract.command);
    let unrecorded = DiagnosticCode::Shape(DifferenceCode::NestedVersionUnrecorded);
    let findings = compare_ledgers(saved, observed, false, None, None)?
        .into_iter()
        .filter(|finding| finding.code == unrecorded)
        .map(|finding| Ok((Field::of(&finding)?, finding)))
        .collect::<Result<Vec<_>>>()?;
    let mut refusals = Vec::new();
    // A mistyped field must never be ignored silently.
    for choice in choices {
        if !findings.iter().any(|(field, _)| field.name == choice.field) {
            refusals.push(format!(
                "{package}: refused {}: {} does not need a recorded nested version; `{check}` lists the fields that do",
                choose_argument(&choice.field, &choice.nested, &choice.version.to_string()),
                choice.field
            ));
        }
    }
    if findings.is_empty() && refusals.is_empty() {
        return Ok(Recording::Recorded(saved.clone(), Vec::new()));
    }
    let mut shapes = BTreeMap::new();
    let mut lines = Vec::new();
    for (field, finding) in &findings {
        let (name, version) = (&field.stable_name, field.version);
        let frozen = node(saved, name, version, finding)?;
        let actual = node(observed, name, version, finding)?;
        let SchemaShape::Version {
            stable_name: nested,
            version: current,
            ..
        } = &actual
        else {
            return Err(format!(
                "{} does not hold a nested history in the source",
                field.name
            )
            .into());
        };
        let field = &field.name;
        let source = Source {
            frozen: &frozen,
            actual: &actual,
            nested,
            current: *current,
        };
        let owner = Owner::find(&source, saved, observed, others, package);
        let choice = choices.iter().find(|choice| choice.field == *field);
        let chosen = match decide(&source, field, owner.as_ref(), choice, &check) {
            Ok(chosen) => chosen,
            Err(reason) => {
                refusals.push(format!("{package}: refused {field}: {reason}"));
                continue;
            }
        };
        let shape = match shapes.entry((name.clone(), version)) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(document(saved, name, version)?.shape()),
        };
        if !record_version_at(shape, &finding.path, nested, chosen) {
            return Err("unresolved nested path".into());
        }
        let unfrozen = match owner {
            Ok(owner) => owner
                .versions
                .get(&chosen)
                .is_some_and(|(_, frozen)| !frozen),
            // An explicit choice can decide a field whose local dependency
            // declares a history that no ledger has frozen yet.
            Err(_) => {
                !observed.entries().contains_key(nested)
                    && others.defining(nested).next().is_none()
                    && dependency_has_draft(nested)
            }
        };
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
                "{package}: refused {name} V{version}: recording its nested versions would change more than `{NESTED_VERSION_KEY}`; nothing was written; please report this as a Type History bug"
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
            Field::of(first)?.name
        )]));
    }
    Ok(Recording::Recorded(candidate, lines))
}

/// What the frozen ledger and the source hold at one unrecorded field.
struct Source<'a> {
    /// The frozen record, without a recorded version.
    frozen: &'a SchemaShape,
    /// The nested version the source holds there.
    actual: &'a SchemaShape,
    /// Stable name of that nested history.
    nested: &'a str,
    /// The version the source names.
    current: u32,
}

/// The one ledger that defines a nested history: this package's or another's.
struct Owner {
    /// The package that owns the history; `None` for this package.
    package: Option<String>,
    /// Each version that could have written a field's stored records: its
    /// structure, and whether the owner's ledger froze it.
    versions: BTreeMap<u32, (SchemaShape, bool)>,
}

impl Owner {
    /// Find the ledger that defines `nested`, or say why the versions cannot be compared.
    fn find<M: Clone + Eq + Serialize + DeserializeOwned>(
        source: &Source<'_>,
        saved: &HistoryLedger<M>,
        observed: &HistoryLedger<M>,
        others: &OtherLedgers<M>,
        package: &str,
    ) -> std::result::Result<Self, String> {
        let nested = source.nested;
        let owners = others.defining(nested).collect::<Vec<_>>();
        let local = observed.entries().get(nested);
        match (local, owners.as_slice()) {
            // A frozen version counts as frozen; an unfrozen one counts as observed.
            (Some(versions), []) => Ok(Self {
                package: None,
                versions: versions
                    .iter()
                    .map(|(version, draft)| {
                        let frozen = saved
                            .snapshot(nested, *version)
                            .filter(|entry| !entry.reset_draft);
                        let entry = frozen.unwrap_or(draft);
                        (*version, (entry.schema.shape(), frozen.is_some()))
                    })
                    .collect(),
            }),
            // The version the source names counts as observed when the owner has not frozen it.
            (None, [owner]) => {
                let mut versions = owner.ledger.entries()[nested]
                    .iter()
                    .filter(|(_, entry)| !entry.reset_draft)
                    .map(|(version, entry)| (*version, (entry.schema.shape(), true)))
                    .collect::<BTreeMap<_, _>>();
                versions
                    .entry(source.current)
                    .or_insert_with(|| (source.actual.clone(), false));
                Ok(Self {
                    package: Some(owner.package.clone()),
                    versions,
                })
            }
            (None, []) => {
                let unreadable = others
                    .unreadable
                    .iter()
                    .map(|file| format!(" ({file})"))
                    .collect::<String>();
                Err(format!(
                    "no readable ledger of this or another package defines {nested}{unreadable}"
                ))
            }
            // Two packages, or two versions of one package, define the name.
            (local, _) => {
                let mut ledgers = owners
                    .iter()
                    .map(|owner| format!("{} ({})", owner.package, owner.path.display()))
                    .collect::<Vec<_>>();
                if local.is_some() {
                    ledgers.insert(0, format!("{package} ({})", others.local.display()));
                }
                Err(format!(
                    "more than one ledger defines {nested}: {}; record-nested cannot tell which one the field holds",
                    ledgers.join(" and ")
                ))
            }
        }
    }
}

/// The rule for one field. The source names the nested history and its current
/// version; only that version can pass the final comparison with the source.
fn decide(
    source: &Source<'_>,
    field: &str,
    owner: std::result::Result<&Owner, &String>,
    choice: Option<&NestedChoice>,
    check: &str,
) -> std::result::Result<u32, String> {
    let Source {
        frozen,
        actual,
        nested,
        current,
    } = *source;
    let named = format!("{nested} V{current}");
    // The versions whose structure is the frozen field's.
    let matching = owner.ok().map(|owner| {
        owner
            .versions
            .iter()
            .filter(|(_, (shape, _))| same_structure(frozen, shape))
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
    let argument = |version: u32| choose_argument(field, nested, &version.to_string());
    let arguments = |versions: &[u32]| {
        versions
            .iter()
            .map(|version| argument(*version))
            .collect::<Vec<_>>()
            .join(" or ")
    };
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
            // Without a ledger, only a first version has no earlier one to rule out.
            None if current == 1 => Err(format!(
                "{}; if the stored records were written with {named}, which the source names here, add {}",
                owner.err().map_or("", String::as_str),
                argument(current)
            )),
            None => Err(format!(
                "{}, so record-nested cannot compare the versions before {named}; find the version of {nested} that wrote the stored records at this field, name that numbered version at this field in the source first if it is earlier, then add {}",
                owner.err().map_or("", String::as_str),
                choose_argument(field, nested, "<n>")
            )),
            Some([]) => Err(format!(
                "no version of {nested} has this field's frozen structure; run `{check}`, fix what it reports, then run record-nested again"
            )),
            Some(versions) if versions.contains(&current) => Err(format!(
                "{} have this field's frozen structure, and only you know which one wrote the stored records; the source names {named} here; if that version wrote them, add {}; if another one did, name it at this field in the source first, then run record-nested again with its --choose",
                list(versions, " and "),
                argument(current)
            )),
            Some(versions) => Err(format!(
                "the source names {named} here, but only {} has this field's frozen structure; name that version at this field in the source, then run record-nested again",
                list(versions, " and ")
            )),
        };
    };
    if choice.nested != nested {
        // Suggest every version that could have written the stored records.
        let candidates = match matching.as_deref() {
            Some(versions) if !versions.is_empty() => versions.to_vec(),
            _ => vec![current],
        };
        return Err(format!(
            "--choose names {}, but the source holds {nested} at this field; use {}",
            choice.nested,
            arguments(&candidates)
        ));
    }
    if let Some(owner) = owner
        .ok()
        .filter(|owner| !owner.versions.contains_key(&choice.version))
    {
        let existing = owner.versions.keys().copied().collect::<Vec<_>>();
        return Err(match &owner.package {
            None => format!(
                "{nested} V{} does not exist; the versions of {nested} are {}",
                choice.version,
                list(&existing, " and ")
            ),
            Some(package) => format!(
                "{nested} V{} is not frozen in the ledger of {package}, and the source does not name it here; the versions that can apply are {}",
                choice.version,
                list(&existing, " and ")
            ),
        });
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

/// The entry a finding belongs to, and the field exactly as `check` prints it,
/// which `--choose` repeats.
struct Field {
    stable_name: String,
    version: u32,
    name: String,
}

impl Field {
    fn of(finding: &Diagnostic) -> Result<Self> {
        let stable_name = finding
            .stable_name
            .clone()
            .ok_or("finding without history")?;
        let version = finding.version.ok_or("finding without version")?;
        let name = format!("{stable_name} V{version} {}", readable_path(&finding.path));
        Ok(Self {
            stable_name,
            version,
            name,
        })
    }
}

/// The argument to add, quoted for a POSIX shell because paths hold `"`.
fn choose_argument(field: &str, nested: &str, version: &str) -> String {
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

/// The node a finding names.
fn node<M: Clone + Eq + Serialize + DeserializeOwned>(
    ledger: &HistoryLedger<M>,
    name: &str,
    version: u32,
    finding: &Diagnostic,
) -> Result<SchemaShape> {
    let shape = document(ledger, name, version)?.shape();
    Ok(shape_at(&shape, &finding.path).ok_or("unresolved nested path")?)
}

/// A document with every recorded nested version removed.
pub(super) fn without_recorded_versions(value: &Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .iter()
                .filter(|(key, _)| *key != NESTED_VERSION_KEY)
                .map(|(key, value)| (key.clone(), without_recorded_versions(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(without_recorded_versions).collect()),
        other => other.clone(),
    }
}

/// The rewrite guard: with every recorded version removed, both documents are equal.
pub(super) fn only_keyword_changed(old: &Value, new: &Value) -> bool {
    without_recorded_versions(old) == without_recorded_versions(new)
}

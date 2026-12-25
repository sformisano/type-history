//! Shared package lifecycle with one captured candidate and one commit point.
use crate::check_report::CheckReport;
use crate::contract::ToolContract;
use crate::export;
use crate::inventory::{Admission, PackageInventory};
use crate::options::{Action, CheckOptions, LifecycleOptions};
use crate::snapshot::Snapshot;
use crate::transaction::{encoded, Transaction};
use crate::workspace::{CargoMetadata, Package};
use crate::Result;
use serde::{de::DeserializeOwned, Serialize};
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use type_history_codegen::ledger::{HistoryLedger, SchemaIdentity};

mod candidate;
mod check;
mod record;
use candidate::{
    compare_frozen, freeze_candidate, freeze_order, import_candidate, import_matches_source,
    reset_candidate,
};
pub use check::{execute_check, run_with_check};
#[cfg(test)]
mod tests;

/// Frontend-owned source selection and compiler export decoding.
pub struct LifecycleOps<M> {
    /// Read the complete captured package inventory under the selected admission.
    pub discover: fn(&Path, Admission) -> Result<PackageInventory<M>>,
    /// Validate compiler rows against that captured inventory and metadata.
    pub decode_export: fn(&PackageInventory<M>, &[u8]) -> Result<HistoryLedger<M>>,
}

/// Run the shared CLI parsing, package selection, and lifecycle sequence.
pub fn run<M: Clone + Eq + Serialize + DeserializeOwned>(
    arguments: impl IntoIterator<Item = OsString>,
    contract: &ToolContract,
    ops: &LifecycleOps<M>,
) -> Result<()> {
    run_with_check(arguments, contract, ops)
}

/// Execute one package operation with shared source capture and commit ordering.
pub fn execute<M: Clone + Eq + Serialize + DeserializeOwned>(
    metadata: &CargoMetadata,
    package: &Package,
    options: &LifecycleOptions,
    contract: &ToolContract,
    ops: &LifecycleOps<M>,
) -> Result<()> {
    if options.action == Action::Check {
        return check(metadata, package, options, contract, ops);
    }
    let transaction = Transaction::acquire(package.root(), &package.name, contract)?;
    let before = match options.action {
        Action::Init => {
            if transaction.original().is_some() {
                return Err("init refuses to overwrite an existing ledger".into());
            }
            HistoryLedger::empty(SchemaIdentity::new(contract.schema_id_prefix))
        }
        Action::Import if transaction.original().is_none() => {
            HistoryLedger::empty(SchemaIdentity::new(contract.schema_id_prefix))
        }
        _ => transaction.baseline(SchemaIdentity::new(contract.schema_id_prefix))?,
    };
    let mut extra = vec![transaction.path.clone()];
    let import_path = options
        .from
        .as_ref()
        .map(|path| path.canonicalize())
        .transpose()?;
    if let Some(path) = &import_path {
        extra.push(path.clone());
    }
    let snapshot = Snapshot::create_reusable(metadata, &extra, contract)?;
    transaction.verify_capture(&snapshot)?;
    snapshot.verify_graph(metadata, options)?;
    let copied_root = snapshot.mapped(package.root())?;
    // Admission and compilation must inspect the same captured source.
    if options.action == Action::Init
        && (ops.discover)(&copied_root, Admission::ExplicitSetup)?.declaration_count != 0
    {
        return Err("init requires a package without history declarations; restore the committed ledger or use explicit import".into());
    }
    let copied_ledger = copied_root.join(contract.ledger_path);
    let preliminary = match options.action {
        Action::Reset => reset_candidate(&before, options)?,
        Action::Import => {
            let copied_import =
                snapshot.mapped(import_path.as_deref().ok_or("import requires --from")?)?;
            import_candidate(&before, &copied_import, contract, &package.name)?
        }
        _ => before.clone(),
    };
    // Candidate files exist only in this owned copy and use ordinary compiler authority.
    fs::create_dir_all(copied_ledger.parent().ok_or("snapshot ledger parent")?)?;
    fs::write(&copied_ledger, encoded(&preliminary)?)?;
    if options.action == Action::Init {
        export::validate(&snapshot, &package.name, &copied_root, options, contract)?;
        transaction.commit(&preliminary, &snapshot)?;
        println!(
            "{}: initialized empty history ledger; author declarations after initialization",
            package.name
        );
        return Ok(());
    }
    let observed = export::export(
        &snapshot,
        &copied_root,
        &package.name,
        options,
        contract,
        ops,
    )?
    .ledger;
    let mut recorded = Vec::new();
    // Nested histories of other packages are frozen in their own ledgers.
    let others = match options.action {
        Action::Freeze | Action::Reset | Action::RecordNested => {
            other_ledgers(metadata, package, &snapshot, contract)?
        }
        _ => record::OtherLedgers {
            local: PathBuf::new(),
            ledgers: Vec::new(),
            unreadable: Vec::new(),
        },
    };
    let candidate = match options.action {
        Action::Freeze => freeze_candidate(&before, &observed, options, contract, &package.name)?,
        Action::RecordNested => {
            let declarations = OnceCell::new();
            let dependency_has_draft = |name: &str| {
                let declarations = declarations.get_or_init(|| {
                    declared_histories(
                        metadata
                            .packages
                            .iter()
                            .filter(|other| other.id != package.id),
                        |root| snapshot.mapped(root),
                        |root| (ops.discover)(root, Admission::ExplicitSetup),
                        |other| other.root().join(contract.ledger_path),
                    )
                });
                // Match the declaring package's ledger by path, since package
                // names can repeat in the dependency graph.
                matches!(declarations.get(name).map(Vec::as_slice), Some([path])
                    if others.ledgers.iter().any(|ledger| ledger.path == *path)
                        && snapshot.mapped(path).is_ok_and(|captured| captured.is_file()))
            };
            match record::record_candidate(
                &before,
                &observed,
                &others,
                &options.choose,
                contract,
                &package.name,
                dependency_has_draft,
            )? {
                record::Recording::Refused(lines) => {
                    for line in &lines {
                        eprintln!("{line}");
                    }
                    return Err(
                        "record-nested wrote nothing; follow the refusal lines above, then run it again"
                            .into(),
                    );
                }
                record::Recording::Recorded(candidate, lines) => {
                    recorded = lines;
                    candidate
                }
            }
        }
        Action::Reset => {
            let undone = options.selected.as_ref().filter(|_| options.undo);
            compare_frozen(&preliminary, &observed, contract, &package.name, undone)?;
            preliminary
        }
        Action::Import => {
            import_matches_source(&preliminary, &observed, contract, &package.name)?;
            preliminary
        }
        Action::Check => unreachable!("read-only check handled before acquiring a mutation lock"),
        Action::Init => unreachable!("init handled above"),
    };
    if matches!(options.action, Action::Freeze | Action::Reset) {
        let reset = options.action == Action::Reset && !options.undo;
        let mut order = freeze_order(
            &before,
            &candidate,
            &observed,
            &others,
            &BTreeMap::new(),
            reset,
        );
        // A note means no ledger defines a history; a local package may declare it.
        if !order.notes.is_empty() {
            let declared = declared_histories(
                metadata
                    .packages
                    .iter()
                    .filter(|other| other.id != package.id),
                |root| snapshot.mapped(root),
                |root| (ops.discover)(root, Admission::ExplicitSetup),
                |other| other.name.clone(),
            );
            order = freeze_order(&before, &candidate, &observed, &others, &declared, reset);
        }
        for line in order.notes.iter().chain(&order.refusals) {
            eprintln!("{}: {line}", package.name);
        }
        if !order.refusals.is_empty() {
            let command = if options.action == Action::Reset {
                "reset"
            } else {
                "freeze"
            };
            return Err(format!(
                "{command} wrote nothing; a frozen entry must not record a nested version that is not frozen; follow the lines above, then run it again"
            )
            .into());
        }
    }
    if transaction.original().is_some() && candidate == before {
        export::validate(&snapshot, &package.name, &copied_root, options, contract)?;
        snapshot.ensure_fresh()?;
        transaction.ensure_original()?;
        if options.action == Action::RecordNested {
            println!(
                "{}: no field needs a recorded nested version; no-op",
                package.name
            );
        } else {
            println!(
                "{}: selected authority is already frozen and unchanged; no-op",
                package.name
            );
        }
        return Ok(());
    }
    fs::write(&copied_ledger, encoded(&candidate)?)?;
    (ops.discover)(&copied_root, Admission::Ordinary)?;
    export::validate(&snapshot, &package.name, &copied_root, options, contract)?;
    transaction.commit(&candidate, &snapshot)?;
    if options.action == Action::RecordNested {
        for line in &recorded {
            println!("{}: {line}", package.name);
        }
        println!("{}: nested versions committed and read back", package.name);
        return Ok(());
    }
    println!(
        "{}: {:?} committed and read back",
        package.name, options.action
    );
    Ok(())
}

/// The ledgers of the other packages in the Cargo graph, as their macros read
/// them: from the captured copy when the package is local, otherwise in place.
fn other_ledgers<M: Clone + Eq + Serialize + DeserializeOwned>(
    metadata: &CargoMetadata,
    package: &Package,
    snapshot: &Snapshot,
    contract: &ToolContract,
) -> Result<record::OtherLedgers<M>> {
    read_other_ledgers(
        metadata
            .packages
            .iter()
            .filter(|other| other.id != package.id),
        |path| snapshot.mapped(path),
        package.root().join(contract.ledger_path),
        contract,
    )
}

/// Read each package's ledger; `mapped` gives a local package's captured copy.
fn read_other_ledgers<'a, M: Clone + Eq + Serialize + DeserializeOwned>(
    packages: impl IntoIterator<Item = &'a Package>,
    mapped: impl Fn(&Path) -> Result<PathBuf>,
    local: PathBuf,
    contract: &ToolContract,
) -> Result<record::OtherLedgers<M>> {
    let mut others = record::OtherLedgers {
        local,
        ledgers: Vec::new(),
        unreadable: Vec::new(),
    };
    for other in packages {
        let path = other.root().join(contract.ledger_path);
        let captured = match other.source {
            None => mapped(&other.root().canonicalize()?.join(contract.ledger_path))?,
            Some(_) => path.clone(),
        };
        let read = if captured.exists() { &captured } else { &path };
        let bytes = match fs::read(read) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                others
                    .unreadable
                    .push(format!("{} cannot be read: {error}", path.display()));
                continue;
            }
        };
        match HistoryLedger::parse(&bytes, SchemaIdentity::new(contract.schema_id_prefix)) {
            Ok(ledger) => others.ledgers.push(record::OtherLedger {
                package: other.name.clone(),
                path,
                ledger,
            }),
            Err(error) => others
                .unreadable
                .push(format!("{} cannot be read: {error}", path.display())),
        }
    }
    Ok(others)
}

/// The other local packages that declare each stable name, read from their
/// captured source. A package whose source cannot be discovered declares none.
fn declared_histories<'a, M, Owner>(
    packages: impl IntoIterator<Item = &'a Package>,
    mapped: impl Fn(&Path) -> Result<PathBuf>,
    discover: impl Fn(&Path) -> Result<PackageInventory<M>>,
    identify: impl Fn(&Package) -> Owner,
) -> BTreeMap<String, Vec<Owner>> {
    let mut declared = BTreeMap::<String, Vec<Owner>>::new();
    for other in packages.into_iter().filter(|other| other.source.is_none()) {
        let inventory = other
            .root()
            .canonicalize()
            .map_err(Into::into)
            .and_then(|root| mapped(&root))
            .and_then(|root| discover(&root));
        for declaration in inventory.map_or_else(|_| Vec::new(), |inventory| inventory.declarations)
        {
            declared
                .entry(declaration.stable_name)
                .or_default()
                .push(identify(other));
        }
    }
    declared
}

fn check<M: Clone + Eq + Serialize + DeserializeOwned>(
    metadata: &CargoMetadata,
    package: &Package,
    options: &LifecycleOptions,
    contract: &ToolContract,
    ops: &LifecycleOps<M>,
) -> Result<()> {
    let package_report = execute_check(
        metadata,
        package,
        options,
        &CheckOptions::default(),
        contract,
        ops,
    );
    let mut report = CheckReport {
        packages: vec![package_report],
        ..Default::default()
    };
    report.finish();
    report.render(false)?;
    if report.ok {
        Ok(())
    } else {
        Err("history check failed; see diagnostics".into())
    }
}

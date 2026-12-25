# Changelog

## 0.4.1

- Preserve record-level lint allowances on generated schema items without duplicating them on current-version aliases or applying them to generated imports.
- Let deprecated supporting types derive `Schema` under `deny(deprecated)` while preserving warnings on authored uses of deprecated types.
- Report `(not yet frozen)` when an explicit `record-nested` choice records a draft from a local dependency whose ledger has no entry for that history.

Upgrading from 0.4.0 needs no ledger changes. Update the CLI and the library crates together.

## 0.4.0

- Reject type attributes that the `Schema` derive cannot check. An attribute macro below `#[derive(Schema)]`, such as `#[serde_as]`, could change the Serde format after the schema was recorded, while builds and `check` passed. Place attribute macros above the derive. A supporting type now accepts only `#[serde(deny_unknown_fields)]`, documentation, lints, derives, `deprecated`, `must_use`, `non_exhaustive`, `repr`, `rustfmt` and `clippy` tool attributes, and Redactable helpers. Another derive's helper attribute is accepted on fields and variants, and rejected on the type.
- Record which version of a nested history each frozen entry holds. A field that holds another history stores its stable name and version as `x-type-history-version` on the nested object. Builds and `check` compare it with the version that the source names at the field, so a frozen field that comes to hold another version of the nested history fails. Some changes are outside this check; see [limits of recorded nested versions](book/src/integration.md#limits-of-recorded-nested-versions). The current alias, such as `Money`, stays legal in a field; the build fails as soon as the alias selects another version. Naming the numbered version, such as `MoneyV1`, avoids that failure. See [histories inside other histories](book/src/integration.md#histories-inside-other-histories).
- `check` reports two new codes, `nested_version_changed` and `nested_version_unrecorded`, each with its own hint. `freeze` and `reset` give the same hint as `check`. The build error for a frozen field lists the nested versions that the field records and points to the check. When the field holds a record without a recorded version, the error also names `record-nested`.
- A generated version's own root outputs carry no identity at the root. For a history that holds no other history, `resolved_wire_schema()`, `export_json_schema()`, the top-level document, and `schemars::schema_for!` are unchanged. The outputs of a type that holds a history change; see the breaking changes below. A ledger with no nested history stays byte-for-byte identical.
- Each history implements `TryFrom` from every version to the next, such as `MoneyV2::try_from(money_v1)`. It runs the same conversion as a historical read and returns `DecodeError`. An outer history's callback can reuse the nested history's conversion. See [adopt a newer nested version](book/src/integration.md#adopt-a-newer-nested-version).
- Add `cargo type-history record-nested --package NAME [--choose 'STABLE_NAME V<n> PATH=NESTED_NAME V<n>']`, such as `--choose 'shop.order V1 $["total"]=shop.money V1'`. It records the nested version once in fields frozen before this change, and it writes all or nothing. A refused run writes nothing and exits with status 2. For a nested history of another package, it reads that package's ledger and applies the same rule. It refuses a stable name that more than one ledger defines, and names each of these ledgers with its package and path. See [record nested history versions](book/src/lifecycle.md#record-nested-history-versions).
- `import` stays strict. It rejects a ledger file in which a field that holds another history has no recorded version, also when the package already has a ledger with recorded versions. Its message gives the order of steps.
- `freeze`, `reset`, and `reset --undo` refuse to make a frozen entry record a nested version that is not frozen. A history of this package must be frozen in this package's ledger. A history of another package must be frozen in every readable ledger that defines it; when no ledger defines it yet, a local package that declares it has frozen nothing, and the command refuses. `reset` also refuses to reopen a version that a frozen entry of another package in the Cargo graph of the command records; a package outside that graph is not checked. Freeze the nested version first, or reset the outer entry first. A link that the ledgers already hold stays allowed. When no readable ledger and no local package defines the nested history, the command prints a note line, which names each ledger it could not read, and continues. `reset --undo` of a reservation saved before this release gives the exact `freeze` command that closes it.
- Stable names must be unique across all crates: a recorded nested version is identified only by its stable name and version.
- The released-baseline comparison has no new rule. After recording, a released ledger from an earlier release reports `nested_version_unrecorded`. Record, review the ledger change, then use the recorded ledger as the baseline. See [released baselines and recorded nested versions](book/src/lifecycle.md#released-baselines-and-recorded-nested-versions).
- A generated history version cannot be a set element, because it does not implement `SetMembership`. The book now says so.
- Breaking changes:
  - `ConstantShape`, `SchemaShape`, `DifferenceCode`, and `JsonSchemaErrorReason` each gain a variant. An exhaustive `match` in another crate stops compiling.
  - `Action` gains the `RecordNested` variant. `LifecycleOptions` gains the public field `choose`, a list of the new type `NestedChoice`, so a `LifecycleOptions` struct literal must set it.
  - A handwritten `impl From<MoneyV1> for MoneyV2` or `impl TryFrom<MoneyV1> for MoneyV2` now conflicts with the generated `TryFrom` (E0119). Remove it.
  - A ledger with a field that holds another history and has no recorded version fails the build. Run `record-nested` once for each such package.
  - Earlier releases cannot read a ledger that contains `x-type-history-version`. Upgrade the crates and the CLI together.
  - The resolved shape, the descriptive export, and the frozen document of a type that holds a history now carry the nested identity below the root.
  - The serialized `SchemaShape` gains `"kind": "version"`.
  - The schema export row marker is now `TYPE_HISTORY_SCHEMA_EXPORT_V3`. The CLI refuses rows of another release with a message that the crates and the CLI must be the same release.
- Upgrade steps: see [upgrade a ledger with unrecorded fields](book/src/lifecycle.md#upgrade-a-ledger-with-unrecorded-fields).
- Document the `serde_json` features that Type History turns on for the whole application, and how they change ordinary types. See [shared JSON library features](book/src/integration.md#shared-json-library-features).
- Prepare all six crates at 0.4.0 with matching installation instructions.

## 0.3.4

- Historical reads distinguish JSON numbers from maps, preserve the sign of JSON `-0` in finite floats, reject unknown fields in supporting records and named enum variants, and require unit enum variants to use their string form. The minimum `serde_json` version is 1.0.154.
- Lifecycle commands detect changes to empty directories, create a missing ledger on empty import, and apply workspace feature selections to the relevant members. JSON checks identify each removed history and retained version.
- Descriptive schemas include documentation from supporting records, fields and enum variants. The book covers MessagePack framing, external numeric validation and compiler recursion limits for wide records.
- Prepare all six crates at 0.3.4 with matching installation instructions.

## 0.3.3

- Require exactly matching versions between the six crates, so pinning `type-history` and `type-history-build` also selects the matching macros, generator, and core crates.
- Copy record documentation to historical versions only when the declaration has additional derives. Doc examples on records without derives no longer repeat for each historical version.
- Document Redactable field helpers in the evolution matrix and the derive and helper contract in the system specification. Fix the agent skills link on crates.io.
- Prepare all six crates at 0.3.3 with matching installation instructions.

## 0.3.2

- Forward additional derives to retained payload structs and support Redactable helpers directly. Raw storage codecs and frozen schema checks retain their contracts. See [Redactable integration](book/src/integration.md#redactable-integration) for derive choices and historical policy limits.
- Document Linux and macOS as the supported platforms. Windows is not supported.
- Correct documentation that disagreed with the code, including the package-root location of `build.rs`, lifecycle recovery steps, and accepted declaration attributes.
- Add agent decision skills for evolution, compatibility evidence, and release boundaries, with catalog validation in CI.
- Separate snapshot file and input helpers, and reorganize lifecycle tests by responsibility.
- Prepare all six crates at 0.3.2 with matching installation instructions.

## 0.3.1

- Reuse compiled dependencies between lifecycle commands through a locked `type-history-snapshot` directory in Cargo's target directory. Every command still copies and rebuilds local packages; a busy directory, a missing target directory, or `TYPE_HISTORY_PRIVATE_SNAPSHOT=1` selects a private temporary snapshot.
- Prepare all six crates at 0.3.1 with matching installation instructions.

## 0.3.0

- Share historical payload generation and adjacent upgrades across frontends. Frameworks can own payload traits through `GenerationOptions` and inspect typed declarations through `GeneratedVersion::contract`.
- Build frozen schema documents from resolved structural shapes. Dedicated observation builds report drift at authored source locations while ordinary, strict, release, and final candidate checks retain their validation.
- Reject malformed frontend-provided shapes, including duplicate record field names, before writing schema documents.
- Breaking framework API changes: remove `SameSchema` and compiler-marker diagnostics; add fields to `GeneratedVersion` and `Declaration`, and add `JsonSchemaErrorReason::DuplicateField`. Update custom frontends for the V2 shape export. See [framework integration](book/src/crates.md#framework-integration) for the supported APIs. Frozen ledgers and stored payload formats remain unchanged.
- Reuse standalone test setup across overlapping fixtures while preserving private consumers, executable copies, and independent source installation checks.
- Prepare all six crates at 0.3.0 with matching installation instructions.

## 0.2.0

- Add stable field contracts for string-keyed maps, declared-membership sets, tuples through arity 16, supporting tuple structs, and owned wrappers.
- Add optional finite-float, UUID, exact-decimal, Chrono, Time, `Rc`, and `Arc` integrations with checked conversions and owned encodings.
- Add per-history `derive_debug` and `derive_partial_eq` options. Both default to enabled and can be disabled for long tuple fields.
- Compare field presence, profiles, tuple structure, and set membership during frozen compatibility checks. Incompatible changes require explicit migrations.
- Point unsupported persisted field errors at the field type and explain the missing schema support without suggesting private trait implementations.
- Allow public supporting tuple structs to contain private field types without exposing them through generated schema types. Preserve nullable-newtype and nested-option checks.
- Capture lifecycle inputs by package, including declared extra inputs and symlink routes, and release inherited file locks when commands exit.
- Preserve lifecycle operations for explicit workspace members outside the workspace directory.
- Publish all six crates together at 0.2.0 and document matching registry dependencies.
- Breaking API changes for framework and macro integrations: `RecordInput` requires `derives`, `json_schema::record` accepts `Vec<SchemaField>` with explicit presence, and public schema enums and constant fields carry the extended storage contracts.

## 0.1.0

- Enable crates.io publication for the six Type History crates and include both license texts in each package.
- Add crates.io installation instructions while retaining the source checkout setup.
- Add the missing dependency entry in the fuzz workspace lockfile so locked checks can run.
- Document fixed-array support as lengths 0–32 for the current codecs.
- Document local API-reference generation.

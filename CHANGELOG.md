# Changelog

## Unreleased

- Reject type attributes that the `Schema` derive cannot check. An attribute macro below `#[derive(Schema)]`, such as `#[serde_as]`, could change the Serde format after the schema was recorded, while builds and `check` passed. Place attribute macros above the derive. A supporting type now accepts only `#[serde(deny_unknown_fields)]`, documentation, lints, derives, `deprecated`, `must_use`, `non_exhaustive`, `repr`, `rustfmt` and `clippy` tool attributes, and Redactable helpers. Another derive's helper attribute is accepted on fields and variants, and rejected on the type.
- Document that a field holding another history must name the numbered version, such as `MoneyV1`. The current alias can skip the nested history's conversion. See [histories inside other histories](book/src/integration.md#histories-inside-other-histories).
- Document the `serde_json` features that Type History turns on for the whole application, and how they change ordinary types. See [shared JSON library features](book/src/integration.md#shared-json-library-features).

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

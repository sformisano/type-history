# System Specification

## Domain Overview

- Type History generates retained Rust record versions from one named-field struct declaration.
- A stable name identifies one history across Rust type and module renames.
- A frozen ledger records each retained version's storage contract.
- Explicit adjacent conversions upgrade retained values to the current record.

## Current Observable Behaviors

- Histories use concrete named-field structs. Supporting records, enums, and nonempty tuple structs can be fields.
- Supported containers include vectors, fixed arrays, options, string-keyed maps, declared-membership sets, and bare tuples with 1–16 items.
- `Box` persists its inner value. `Rc` and `Arc` do the same when the `rc` feature is enabled.
- Optional adapters provide finite floats, UUID text, exact decimal text, and five shared temporal profiles.
- The UUID, decimal, and temporal adapters expose `TryFrom`, `as_inner`, and `into_inner`. They expose no mutable native access.
- Reading the original JSON or named-field MessagePack written at the declared float width preserves admitted float bits, decimal scale, temporal nanoseconds, and offsets. External MessagePack binary64 values read into finite binary32 fields round to that width. Overflow fails the read.
- A historical struct or named enum variant decoded through Serde's struct interface rejects unknown fields at any nesting depth. String-keyed maps accept arbitrary keys. Unit enum variants use the variant name as a string.
- On direct JSON reads, arbitrary-precision numbers and objects remain distinct, including objects with a literal `$serde_json::private::Number` key.
- `derive_debug` and `derive_partial_eq` control those generated traits for every retained version. Both default to `true`.
- Additional derives placed below `#[versioned]` apply to every retained version. The build hook rejects a derive placed above `#[versioned]`.
- Each retained version that contains a field receives that field's Redactable `sensitive`, `not_sensitive`, and `redactable` helpers. Record-level Redactable helpers and `error` apply to every retained version. Every version uses the current policies; the ledger does not record them.
- With additional derives, every retained version carries the record documentation. Otherwise only the current version does.
- The six published crates require each other at exactly the same release.
- Lifecycle commands capture local package roots, workspace manifests, lockfiles, effective Cargo configuration, and declared snapshot inputs.
- Captured directory entries include empty directories. A directory added or removed between capture and final verification invalidates the snapshot.
- Each lifecycle command copies every local input again. Under an exclusive lock, it builds in `type-history-snapshot` inside Cargo's existing target directory. It first removes Cargo's state for local packages, so they always rebuild from the new copy. Only dependency output is reused. Contention, a missing target directory, or an unusable `type-history-snapshot` directory selects a private temporary snapshot. `TYPE_HISTORY_PRIVATE_SNAPSHOT=1` also selects one. Any other value fails the command.
- Frozen schema documents derive from compiler-resolved structural shapes. Descriptive schema exports retain container, field, and variant documentation.
- A generated history version held inside another type carries its stable name and version. The frozen document stores them as `x-type-history-version` on the nested object. This applies through options, sequences, arrays, maps, tuples, `Box`, supporting records, enum variants, and histories from other crates.
- Builds and `check` compare a recorded nested version strictly. A frozen field must keep the same stable name, version, and structure. A field may name the current alias of a nested history. The build fails when the alias selects another version than the recorded one.
- No root output carries `x-type-history-version`. `resolved_wire_schema()`, `export_json_schema()`, the top-level document of a history, and `schemars::schema_for!` of a generated version describe the type's own schema without it. A field's `JsonSchemaField` schema carries it. A ledger with no nested history is unchanged.
- `check` reports `nested_version_changed` when a frozen field records one nested version and the source holds another version, another history, or a record that is not a history version. It reports `nested_version_unrecorded` when the frozen field records no version and the source holds a history version, including inside an enum variant. Each code has its own hint.
- The build error for a changed frozen field lists the nested versions that the field records and points to the history check.
- Each history implements `TryFrom` from every retained version to the next version. The impl runs the same conversion as a historical read and returns the frontend's error type. The newest version has no such impl, and no conversion runs backwards.
- A generated history version does not implement `SetMembership`, so it is not a set element.
- Lifecycle commands observe source shapes in the schema export build, a dedicated development test build. They compare those shapes with the ledger. With `--released-baseline`, `check` first compares the released ledger with the package's ledger.
- JSON reports identify observed source differences as `current_ledger` and include discovered source locations when available.
- A removed history declaration produces a `history_missing` finding for each retained version, with the stable name and ledger location.

## Repository Layout

- `crates/core/type-history` is the public facade and macro entry point.
- `crates/core/type-history-core` owns storage contracts, adapters, and versioned decoding.
- `crates/core/type-history-codegen` owns declaration parsing, frozen checks, diagnostics, and generated code.
- `crates/core/type-history-macros` exposes `versioned` and `Schema`.
- `crates/core/type-history-build` owns the build hook, lifecycle operations, snapshot capture and reuse, and JSON check reports.
- `crates/core/cargo-type-history` provides the `cargo type-history` command and standalone consumer coverage.
- `book/src/integration.md` defines supported field contracts and codec limits.
- `book/src/evolution-matrix.md` records supported and rejected evolution cases.

## Constraints and Invariants

- An unchanged version must keep the complete storage contract.
- The contract includes representation, admitted domain, field presence, profile, set membership, tuple order, and tuple arity.
- Only an exact `reset`, and the `freeze` or `reset --undo` that closes it, may change a frozen ledger entry. The one exception is `record-nested`, which may only add `x-type-history-version` to a field that has no recorded version. Other commands and new Type History releases must leave existing entries unchanged. In a ledger written by Type History, they stay byte-for-byte identical.
- A ledger entry frozen before nested versions were recorded fails the build and `check` when a field holds a history. `record-nested` records the version once.
- `freeze`, `reset`, and `reset --undo` must not make a frozen entry newly record a nested version that is not frozen. A history of this package is decided by the candidate ledger alone. A history of another package must be frozen in every readable ledger that defines it; the line names the package, or every package when more than one defines it. When no ledger defines the history, a local package whose captured source declares it has frozen nothing, and the command refuses. `reset` also refuses to reopen a version of this package that a frozen entry in another readable ledger of the command's Cargo graph records. The command writes nothing and prints one line for each such field. A link that the ledgers held before the command stays allowed. When no readable ledger and no local package defines the nested history, the command continues and prints one note line for the field, naming each ledger it could not read. `import` and `record-nested` are outside this rule.
- The ledger is the authority. A hand edit of a recorded version in the ledger passes the build and `check`; version control review and `check --released-baseline` catch it.
- A nested history version is identified by its stable name and version number. Stable names must be unique across every crate of an application.
- Ordinary builds enforce frozen shapes. Release and explicit strict builds reject the schema export build.
- After a clean comparison, `check` also runs `cargo check` on the lifecycle snapshot. Every command that writes the ledger runs that `cargo check` before its atomic write.
- Retained payloads must remain readable. Frozen checks protect their structure. Conversion tests must protect their meaning.
- `HashMap<String, V, S>` and `BTreeMap<String, V>` are equivalent when `V` has the same contract.
- Sets remain distinct from sequences. Custom set elements must declare stable membership.
- Type History trusts membership declarations. It does not prove custom equality or scan collections for duplicates.
- Feature unification must not change adapter schemas, domains, or encodings.
- Incompatible contract changes require a new retained version and explicit conversion.
- Native dependency Serde features must not change adapter encodings.
- Generated files outside local package roots are captured only when a package declares them in `package.metadata.type-history.snapshot-inputs`.

## External Interfaces

- `#[versioned(stable_name = "...")]` declares a history.
- `derive_debug` and `derive_partial_eq` are optional boolean `versioned` arguments.
- A `versioned` record accepts additional `#[derive(...)]` attributes and Redactable helpers.
- `Schema` declares supporting field structure.
- A `Schema` type accepts `#[serde(deny_unknown_fields)]`, documentation, lints, derives, inert built-in and tool attributes, and Redactable helpers. `Schema` rejects every other type attribute, including an attribute macro below the derive.
- `SetMembership` and `ConstantMembership::custom` declare custom set membership.
- `type_history::adapters` exposes checked UUID, decimal, Chrono, and Time adapters behind features.
- `typed-floats` adds direct support for `NonNaNFinite<f32>` and `NonNaNFinite<f64>`.
- `Versioned` wraps each stored payload with its stable name and version.
- `cargo type-history` initializes, checks, freezes, imports, resets, and undoes ledger changes, and records nested history versions.
- Importing an empty ledger into a declaration-free package creates the missing ledger. Repeating the import reports `no-op`.
- `import` stays strict. It rejects a file whose field holds a nested history without a recorded version. It gives the same message for a file that differs from the package's existing ledger only by missing recorded versions. The message gives the order of steps: import with the release that wrote the file, upgrade, then run `record-nested`.
- `cargo type-history record-nested --package NAME [--choose 'STABLE_NAME V<n> PATH=NESTED_NAME V<n>']...` adds `x-type-history-version` to every unrecorded field of one package. The nested history and its current version come from the compiled source at the field.
- `record-nested` records a version without `--choose` only when exactly one candidate version of the nested history has the frozen field's structure and the source names that version. For a history of the package, the candidates are its versions in the source; a frozen version counts with its frozen structure. For a history of another package, `record-nested` reads that package's ledger, through the lifecycle snapshot when the package is local. The candidates are the versions frozen there, plus the version that the source names when it is not frozen there. A recorded version that its owner's ledger has not frozen gets an output line that ends with `(not yet frozen)`. Several matching versions need `--choose`. A field whose structure differs from the version that the source names is refused, also with `--choose`.
- A nested stable name that more than one ledger defines, or that no readable ledger defines, needs `--choose`. The refusal names each defining ledger with its package and path, or each ledger file that cannot be read. It does not say which ledger the field holds; the tool cannot tell. It gives a ready `--choose` argument only when the source names V1; for a later version it gives a template with `V<n>`.
- The source must name the version that `record-nested` records. A `--choose` value is accepted only when it names the nested history and the version that the source names at the field. The left side of `--choose` is the field as `check` prints it. After the last `=` come the nested history's stable name and version, such as `shop.money V1`. A `--choose` for a field that needs no recorded version is refused.
- `record-nested` writes all or nothing. It writes only when every field is decided, the candidate ledger agrees with the source, and the candidate passes the same validation as `freeze`. A refusal writes nothing, prints one `refused` line for each refused field and a final line, and exits with status 2. A `refused` line gives the `--choose` argument when one can decide the field. Each changed entry, with every `x-type-history-version` removed, must equal the old entry.
- When no field needs a recorded version and no `--choose` is given, `record-nested` validates the package as `freeze` does and reports `no-op`.
- `check --released-baseline` has no rule for a released ledger without recorded nested versions. It reports `nested_version_unrecorded` until the recorded ledger becomes the baseline.
- Releases before recorded nested versions cannot read a ledger that contains `x-type-history-version`.
- Workspace checks resolve feature selectors for the workspace and apply them to the relevant members.
- Frameworks can supply payload traits and optional source locations through the shared generator and build interfaces.
- `package.metadata.type-history.snapshot-inputs` declares relative files or directories that a package needs from outside its root.
- Declared input snapshots bind every path-resolution component and the resolved contents; adding, removing, or retargeting a symlink invalidates the snapshot even when the resolved bytes are unchanged.
- A relative source symlink is rejected when its unchanged target would escape the lifecycle snapshot.

## Known Gaps / Deferred

- History roots cannot be enums, tuple structs, unit structs, generic, or recursive.
- Non-string map keys, unit values, empty tuple structs, raw floats, and non-finite floats are unsupported.
- Borrowed fields, recursive graphs, cycles, weak pointers, locks, and atomics are unsupported.
- `Rc` and `Arc` allocation identity and sharing are not preserved.
- Arbitrary-precision decimals, named timezones, epoch-unit profiles, and arbitrary Serde overrides are unsupported.
- Codec guarantees cover original JSON and named-field MessagePack using the default binary deserializer. Map byte order is unspecified.
- Type History does not convert a nested history value automatically. The outer history converts it in a callback.
- Type History cannot tell which of several same-structure versions wrote stored records, and does not check a version chosen with `--choose` against the stored records. It cannot repair records written under the rules of more than one version.

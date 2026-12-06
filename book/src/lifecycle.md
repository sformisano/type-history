# Freeze and manage histories

The shop freezes V1 before adding `currency` in V2. That saves V1's schema in `type-history/schemas.json`, the **ledger**. Later builds check that the declaration still produces the same V1 structure.

V2 remains a **draft** until its schema is frozen. You can edit that latest draft during development while earlier versions stay protected. Each history allows only one draft at a time. See [package setup](setup.md) for the build hook that enables these checks.

## What freezing protects

Freezing protects the serialized structure of earlier records. For example, a frozen receipt must keep its original field names and amount type. The check uses the types selected by the compiler, including nested types. Changing a type alias or updating a dependency therefore cannot bypass the check by leaving the field's spelling unchanged.

### What builds reject

- **Changed stable name:** Changing a frozen history's `stable_name` fails the
  build, even when its Rust name or module changes.
- **Changed historical fields:** A frozen version must keep its serialized field
  names, types, and nested structure.
- **Deleted history:** A frozen history or retained version cannot disappear from
  the declaration during ordinary development.
- **Changed nested history version:** A frozen field that holds another history
  must keep the stable name and version recorded in the ledger. See
  [histories inside other histories](integration.md#histories-inside-other-histories).
- **Invalid ledger:** A missing or malformed ledger fails the build. Duplicate
  JSON keys, version gaps, and inconsistent metadata are rejected too.

If a nested record or enum needs a new structure, keep its earlier definition. Add a
field update that converts the old value to the new type.

### What conversion tests must check

In the [quick start's shop example](quick-start.md), V1 `ReceiptCreated` events
need `"USD"` because the shop accepted only US dollars then.
Both of these values pass the same type check:

<!-- reference:business-values.rs -->
```rust
let usd: String = "USD".to_owned();
let eur: String = "EUR".to_owned();
assert_ne!(usd, eur);
```

Only `"USD"` matches the currency used by those V1 events. The compiler checks types;
the [conversion assertions](quick-start.md#6-read-and-write-through-the-current-type) check that business rule.
A conversion can return the wrong value while preserving the expected type.

Schemas describe serialized structure, so some source edits leave them unchanged:

- Replacing a Rust type with another that has an equivalent serialized structure.
- Reordering fields, which can change the order in which callbacks run.
- Removing a conversion that preserves the schema, if other field boundaries
  still describe every retained version.

Test conversions with representative historical records. Make each conversion
depend on its input: avoid I/O, clocks, randomness, and externally visible side effects.

The [payment fixtures](https://github.com/sformisano/type-history/blob/main/crates/examples/invoice-history/tests/payment.rs)
read fixed historical JSON and MessagePack and assert the exact current amount
and currency. Returning EUR for an old USD payment fails those tests even though
the schemas still match.

The generated conversions let newer code read older records. They do not let an unchanged old service read a new version. Follow the [distributed rollout example](quick-start.md#using-type-history-in-a-distributed-system) when services upgrade separately.

Application code also needs to match the current type. For example, code accessing a [removed field](field-history.md#rename-merge-or-split-fields) fails compilation.

## Lifecycle commands

The CLI creates and updates the ledger used by Cargo builds. Run its commands
from your application's workspace.

- **Choose a package:** Every command that writes a ledger requires `--package NAME`.
- **Choose a version:** Supply `--type EXACT_NAME` and `--version N` together when
  selecting one version. Wildcards are rejected.
- **Choose build settings:** Use `--features LIST`, `--no-default-features`, or `--target TRIPLE` when needed.
  Custom target files are unsupported.

`--features LIST` adds features to the package defaults. Use `--no-default-features`
to disable those defaults. Both selections apply to Cargo metadata and to every build
of the lifecycle snapshot.
For a package with an alternative `backend-alt` feature:

```sh
cargo type-history check --package my-shop-demo-project --no-default-features --features backend-alt
```

Selected features must still preserve every frozen schema.
For a workspace check, use `--features billing/foreign-currency` to select
a member’s feature. Each initialized library builds separately with its applicable
feature requests, defaults, and target settings. When multiple libraries pass
with selected features, a joint Cargo check also catches frozen field types
that change when those libraries share a dependency feature. Requests that
apply only to unrelated, uninitialized members have no effect on these checks.

If you call the build library directly, `LifecycleOptions::no_default_features` controls the same choice. Set it to `false` to keep package defaults or `true` to disable them. `workspace::metadata(features)` keeps package defaults; `options::parse` reads the command-line selection.

The [setup guide](setup.md#3-initialize-the-schema-file) explains `init`, and the
[quick start](quick-start.md#2-generate-and-freeze-v1s-schema) shows `freeze`.
Use `check` to validate existing histories.
The command examples below use the [invoice package](guide.md).
The remaining commands handle experimental resets, imported histories, and
nested history versions in older ledgers.

| Command | Effect |
| --- | --- |
| `cargo type-history init --package invoice-history` | Create the ledger before any history declaration exists |
| `cargo type-history check` | Check initialized workspace libraries without writing package files |
| `cargo type-history check --package invoice-history` | Check one selected library |
| `cargo type-history check --package invoice-history --released-baseline released-schemas.json` | Also preserve every history frozen in a separately supplied [released ledger](#compare-with-a-released-ledger) |
| `cargo type-history check --format json` | Report workspace checks as one JSON document |
| `cargo type-history freeze --package invoice-history` | Freeze all [ordinary drafts](#iterate-and-discard-an-ordinary-draft) after validating the complete package |
| `cargo type-history freeze --package invoice-history --type billing.invoice.issued --version 3` | Freeze exactly one ordinary draft or [reset reservation](#reset-and-undo) |
| `cargo type-history record-nested --package invoice-history` | Record the nested history version in each frozen field that has none; see [record nested history versions](#record-nested-history-versions) |

**Freeze nested histories first.** A frozen entry must not record a version of
another history that is not frozen, because a draft can change its meaning
without changing its structure. This holds for histories of the same package and
of other packages. `freeze` refuses to freeze
such an entry, and `reset` and `reset --undo` refuse to leave one behind. Each
command writes nothing, prints one line for each such field, and exits with
status 2:

```text
shop: shop.order V2 $["total"] holds shop.money V2, which is not frozen; freeze shop.money V2 first
cargo-type-history: freeze wrote nothing; a frozen entry must not record a nested version that is not frozen; follow the lines above, then run it again
```

Freeze the nested version first, or freeze the whole package. To reset a nested
version, reset the entries that record it first:

```text
shop: shop.order V2 $["total"] records shop.money V2; reset shop.order V2 first
```

When the nested history belongs to another package of the workspace or of its
dependencies, the command reads that package's ledger. The version must be frozen
there, and the line names the package. A local package that declares the history
but has not frozen it yet counts as well:

```text
orders: shop.order V2 $["total"] holds shop.money V2, which is not frozen in package money; freeze shop.money V2 there first
```

If more than one other ledger defines the stable name, every one of them must
hold the version frozen; otherwise the command refuses and names them.

A `reset` of a version that a frozen entry of another package records is refused
in the same way. The command sees only the packages in its own Cargo graph: the
workspace and its dependencies. A package that depends on this one from outside
that graph is not checked.

```text
money: package orders: shop.order V2 $["total"] records shop.money V2; reset shop.order V2 in orders first
```

When no readable ledger and no local package defines the nested history, the
command cannot check it. It continues and prints one note line for each such
field. The note names each ledger file that the command could not read:

```text
shop: note: shop.order V1 $["total"] holds bank.money V2; no readable ledger and no local package defines bank.money, so this command cannot check that bank.money V2 is frozen
```

A field that already records such a version before the command, such as one that
`record-nested` marked `(not yet frozen)`, stays allowed.

### Iterate and discard an ordinary draft

WARNING: Editing a draft can make records written with it unreadable. Freeze a
version before storing data you must keep.

After freezing V2, you can edit V3 repeatedly while developing its conversion.
Each history allows one new draft at a time. Freeze V3 before adding V4.

To discard an unfrozen version:

1. Restore the complete source for the last frozen version.
2. Update callers to use that version's fields and types.
3. Build again. No ledger command is needed.

For the invoice, restoring V2 makes `Invoice` an alias of `InvoiceV2` again.
Removing only the V3 attribute while keeping `count: String` would change frozen
V2, so the build rejects it. Any remaining V3 boundary keeps the draft present.

A history with no frozen versions can be deleted entirely.

### Reset and undo

WARNING: Replacing a frozen schema can make stored records unreadable. Use reset
only for disposable experimental data. Add a successor version for durable records.

Reset lets you replace the highest frozen version during experiments. It is
allowed only when there is no newer draft. The ledger keeps the original schema
and adds `"reset_draft": true` to that version. This marker is a **reset reservation**.
Build messages call the version a reset draft.

```sh
cargo type-history reset --package invoice-history \
  --type billing.invoice.issued --version 3
```

While the reservation exists:

- Development builds allow edits to that version. Builds requiring frozen
  versions, including release builds, reject the reservation.
- Earlier versions remain protected.
- You cannot add a newer version or clear the reservation by deleting source.

Finish a reset in one of two ways:

**Accept the replacement:** Freeze the exact stable name and version after editing
and testing the declaration. Freezing the whole package rejects pending reservations.

```sh
cargo type-history freeze --package invoice-history \
  --type billing.invoice.issued --version 3
```

**Undo the reset:** Restore source that matches the saved schema, then clear the
reservation. Undo does not edit source; a schema mismatch leaves the reservation open.

```sh
cargo type-history reset --undo --package invoice-history \
  --type billing.invoice.issued --version 3
```

A reservation made before Type History recorded nested versions saved a schema
without them, so undo cannot restore it. For a field that holds another history,
undo refuses and gives the exact `freeze` command that closes the reservation
instead:

```text
cargo-type-history: frozen history shape changed: shop.order V2; the reset reservation records no version for the nested history at this field, so undo cannot restore it; close the reservation with `cargo type-history freeze --package shop --type shop.order --version 2`
```

### Import a complete history

Use import when bringing an existing history and its ledger into a package.
Every imported history must start at V1 and contain every version through its
current version. The source declarations must reconstruct those same versions.

Import requires a complete ledger in the current format. It cannot change or
remove entries already frozen in the destination ledger, and it cannot contain
reset reservations.

In a package without declarations, importing `{}` creates the destination
ledger. Repeating that import reports `no-op`.

The source and imported ledger must agree:

- The ledger contains every declared stable name and version, starting at V1.
- The field boundaries describe the latest version, or V1 when there are none.
- Every generated schema matches its imported entry.

With the declarations and `imported.json` prepared, import them together:

```sh
cargo type-history import --package invoice-history \
  --from imported.json
```

Import also compares [recorded nested versions](#record-nested-history-versions).
A file written before Type History recorded them has no `x-type-history-version`
keyword on a field that holds another history. Neither has a file written when the
field's type was not yet a history. Import rejects such a file and exits with
status 2:

```text
cargo-type-history: this file records no version (`x-type-history-version`) for a nested history that the source holds; import it with the Type History release and the source that wrote it, then upgrade and run `cargo type-history record-nested --package shop`
```

`import` gives the same message when the package already has a ledger with
recorded versions and the file differs from it only by the missing keyword.

To bring such a file forward:

1. Import the file with the Type History release and the source that wrote it.
2. Upgrade the Type History crates and the CLI.
3. Record the nested versions, as the [upgrade steps](#upgrade-a-ledger-with-unrecorded-fields) describe.

### Record nested history versions

A frozen field that holds another history records that history's stable name and
version, as [histories inside other histories](integration.md#histories-inside-other-histories)
explains. A field frozen before Type History recorded these versions has no
`x-type-history-version` keyword. A field whose `Schema` record later became a
history has none either. For each such field, the build fails, and `check` reports
`nested_version_unrecorded`:

```text
shop: nested_version_unrecorded shop.order V1 $["total"]: expected "no recorded version", actual "shop.money V1"; the frozen entry records no version for the nested history at this field; run `cargo type-history record-nested --package shop`
```

`record-nested` adds the keyword to these fields and changes nothing else:

```sh
cargo type-history record-nested --package shop
```

It prints one line for each recorded version, then a final line:

```text
shop: recorded shop.money V1 in shop.order V1 $["total"]
shop: nested versions committed and read back
```

The nested history and its current version come from the compiled source at each
field. The command records only the version that the source names at the field.
It decides each unrecorded field with one rule:

| Situation | Result |
| --- | --- |
| The history is in this package. The version that the source names has the structure of the frozen field, and no other version has it. An unfrozen newest version counts. | The command records that version. If the version is not frozen, its line ends with `(not yet frozen)`. Freeze that version before release. |
| Several versions of the history have that structure. | The command refuses the field, unless `--choose` names the version for this field. |
| The history belongs to another package. | The command reads that package's ledger and applies the rows above. The candidates are the versions frozen there, and the version that the source names when it is not frozen there. |
| More than one ledger defines the stable name, or no readable ledger defines it. | The command refuses the field, unless `--choose` names the version that the source names. When that version is V1, the refusal gives the `--choose` argument. For a later version, the refusal gives a template with `V<n>`, because the command cannot compare the earlier versions. |
| The version that the source names has another structure. | The command refuses the field, also with `--choose`. If another version has the frozen structure, the refusal names it. Name that version in the source, then run the command again. If no version has it, restore the frozen structure that `check` reports. |

A version that is not yet frozen gives a line such as this one:

```text
shop: recorded shop.money V1 in shop.order V1 $["total"] (not yet frozen)
```

**Choose a version:** `--choose` names the version for one field. Its left side
is the field exactly as `check` prints it: stable name, version, and path. After
the last `=`, give the stable name and version of the nested history. Quote the
argument, because the path contains `$` and quotes:

```sh
cargo type-history record-nested --package shop \
  --choose 'shop.order V1 $["total"]=shop.money V1'
```

Repeat `--choose` for each field that needs it. Choose the version whose rules
wrote the stored records of that field. The tool cannot find this out for you.

The source must name the chosen version at the field. If it names another
version, the command refuses the field:

```text
shop: refused shop.order V1 $["total"]: the source names shop.money V2 here, not the chosen shop.money V1; name shop.money V1 at this field in the source first, then run record-nested again with the same --choose
```

Name the chosen version in the source, such as `MoneyV1`, then run the command
again with the same `--choose`. The command also refuses a `--choose` for a field
that does not need a recorded version, so a mistyped field cannot go unnoticed.

WARNING: If the stored records of one field were written under the rules of more
than one version, no recorded version is correct for all of them. Type History
cannot repair those records.

**All or nothing:** One run decides every unrecorded field of the package.
The command writes only when it has decided every field and the result passes the
same validation as `freeze`.

If it refuses a field, it writes nothing. It prints one `refused` line for each
refused field, then a final line, and exits with status 2. Each `refused` line
says what to change: the source, a `--choose` argument, or both. When a
`--choose` argument can decide the field, the line gives that argument exactly.
For example:

```text
shop: refused shop.order V1 $["total"]: shop.money V1 and shop.money V2 have this field's frozen structure, and only you know which one wrote the stored records; the source names shop.money V2 here; if that version wrote them, add --choose 'shop.order V1 $["total"]=shop.money V2'; if another one did, name it at this field in the source first, then run record-nested again with its --choose
cargo-type-history: record-nested wrote nothing; follow the refusal lines above, then run it again
```

The command also refuses the run when the source differs from the frozen ledger
in another way. Run `check`, fix what it reports, then run the command again.

When no field needs a recorded version, the command validates the package as
`freeze` does, writes nothing, and exits with status 0:

```text
shop: no field needs a recorded nested version; no-op
```

The command also refuses a result that changes more than the keyword. Review the
ledger diff before you commit it: each changed entry gains only
`x-type-history-version`.

### Upgrade a ledger with unrecorded fields

Follow these steps once for each package whose frozen entries hold another history.
Record a package's local dependencies before the package itself, because
`record-nested` reads the ledger of the package that owns each nested history.

1. Update the Type History crates and the CLI to the same release. The CLI reads
   the schema export rows that the crates print, and it refuses rows of another
   release. An earlier `cargo-type-history` with the new crates fails with
   `incomplete history export; generated schema tests must run`. The new
   `cargo-type-history` with earlier crates fails with the message that the
   crates and the CLI must be the same release.
2. Run `cargo type-history check --package NAME`. Note each `nested_version_unrecorded` finding.
3. For each of these fields, find the version of the nested history whose rules
   wrote its stored records.
4. Make the source name that version at the field. If the field names the current
   alias, such as `Money`, and the alias now selects a later version, name the
   numbered version instead, such as `MoneyV1`. Until you do, `check` can also
   report other differences under that field, such as `field_added`.
5. Run `cargo type-history record-nested --package NAME`.
6. If the command refuses fields, follow each `refused` line. Change the source
   where a line asks for it. Add a `--choose` argument only for the version that
   you found in step 3. Run the command again until it prints
   `nested versions committed and read back`.
7. If a recorded line ends with `(not yet frozen)`, freeze that version before release.
8. Run `check` again. It reports no finding.
9. Review the ledger diff. Each changed entry gains only `x-type-history-version`.
10. Commit the ledger.

If CI compares the package with a released ledger, also follow the
[order of steps for a released baseline](#released-baselines-and-recorded-nested-versions).

Older releases of Type History cannot read a ledger that contains
`x-type-history-version`. The crates and the CLI must use the same release.

A published library crate with unrecorded fields fails its own build until it
records them. Its maintainers must run `record-nested` and publish a new release
before crates that depend on it can build. A dependent crate cannot repair the
ledger of a dependency.

### Compare with a released ledger

Ordinary builds compare source against the working ledger. A reset followed by a
freeze can change a released version's schema, and those builds still pass. To
protect released history in CI, obtain `type-history/schemas.json` from the release
you trust and save it as a separate file. Supply that file when checking its package:

```sh
cargo type-history check --package invoice-history --released-baseline released-schemas.json
```

The command requires one exact package and a file distinct from its working
ledger. It rejects missing released histories or versions, changed metadata or
schemas, and reset reservations for released versions. The released ledger itself
must contain only frozen versions. New histories and later versions are allowed.

The check copies both ledgers and the source. It compares the released ledger with the working ledger, then the working ledger with the compiled source. A change to a released schema therefore fails the first comparison, even when the source and working ledger are edited together. The check does not rewrite either ledger or the source, on success or failure.

Your CI job chooses the trusted released ledger. Type History does not fetch or
authenticate it. Ordinary builds and running applications need no released ledger.

### Released baselines and recorded nested versions

A released ledger written before Type History recorded nested versions has no
`x-type-history-version` keyword. After you run `record-nested`, the comparison
with that released ledger reports `nested_version_unrecorded` for each recorded
field, with this hint:

```text
the released ledger records no version for the nested history at this field; record, review, then use the recorded ledger as the baseline
```

The comparison has no rule that accepts a recorded version against an unrecorded
released ledger.

Follow this order:

1. Record the versions, as the [upgrade steps](#upgrade-a-ledger-with-unrecorded-fields) describe.
2. Review the ledger diff. Each changed entry gains only `x-type-history-version`.
3. Commit the recorded ledger.
4. Use the recorded ledger as the released ledger for later checks.

### Structured diagnostics

Use `--format json` when another tool needs to read the results. The command writes one JSON document to stdout. A successful check exits with status 0; a failed check exits with status 2. Both `--format` and `--released-baseline` apply only to `check`.

Each diagnostic has a stable `code` and an `origin`. A schema difference identifies its `stable_name`, `version`, and `path`. Paths distinguish fields, enum variants, tuple positions, and container elements. Diagnostics also provide `expected` and `actual` values, a correction `hint`, and a `location` when available. Missing values use JSON null. A compiler error can have a source location without a stable name or version.

Two codes concern a history held inside another history:

- `nested_version_changed`: the frozen field records one nested history version,
  and the source holds another version, another history, or a record that is not
  a history version.
- `nested_version_unrecorded`: the frozen field records no version, and the source
  holds a history version. In the comparison with the working ledger, its hint
  names `record-nested`.

Their `expected` and `actual` values name a version, such as `"shop.money V1"`,
or say `"no recorded version"`.

When source discovery completes and a declaration is missing, each retained version receives a `history_missing` diagnostic with its name, version, and working ledger location. Its path is empty and its actual value is null. The report orders the differences consistently. The top level has `schema_version`, `command`, `ok`, `packages`, and `errors`. Each `packages` entry has `package` and `diagnostics`.

The command runs a dedicated test build, the **schema export build**, that records source shapes. It then compares them with the ledger. The schema export build permits frozen-shape drift so the report can describe each difference. Other compiler or input errors remain failures.

Observed source differences use the `current_ledger` origin, which means the working ledger. A location points to the authored containing field when discovery identifies it, or to the history declaration otherwise. Captured paths map back to the original source. [Custom frontends](crates.md) may omit locations.

Ordinary builds still reject frozen-shape drift. When the comparison finds no differences, `check` also runs `cargo check` on the lifecycle snapshot. Every command that writes the ledger runs that `cargo check` first. Release and explicit strict builds reject the schema export build.

### Copied inputs

Commands track directories, including empty ones, and fingerprint file contents
under local package roots and declared inputs. This includes files in
`node_modules` and `.next`. They skip only:

- The workspace's Cargo target directory.
- A `target` directory created by Cargo at the top of a package or declared input.
- Git metadata in a `.git` entry at the top of a package or declared input.
- Each package's `type-history/.schemas.lock`.

Other `target` and `.git` directories are copied.

Workspace checks select initialized packages from one shared lifecycle snapshot.
The command verifies Cargo's package graph against that snapshot before validation
and checks the original inputs again after all selected packages have been checked.
A changed package graph or input fails the command.

Commands detect changes by comparing fingerprints at specific points. They do not
lock source files against editors, and an edit after the final comparison cannot
be detected. Do not edit inputs while a command runs. If another process could
change them, use an immutable source checkout.

### Failed commands and recovery

Each `init`, `freeze`, `reset`, `import`, or `record-nested` holds a package lock while it runs. Another of these commands for the same package fails at once with `is busy`. `check` does not take the lock. Before `freeze`, `reset`, `import`, or `record-nested` replaces a ledger, it validates the proposed contents against its lifecycle snapshot. It also checks that its inputs have not changed, then reads back the result before releasing the lock.

The lock must be a regular file. A symlink is rejected without opening its target.
The captured ledger must match the ledger read under that lock. Commands that leave
the ledger unchanged also check, before reporting success, that the ledger still
matches what they read under the lock.

Recovery depends on whether the replacement happened:

- **Before replacement:** A busy package lock, changed input, or validation failure leaves
  the ledger unchanged. Resolve the reported cause, then run the command again.
- **After replacement:** The error includes `COMMITTED`. The command has already replaced
  the ledger. Review the ledger's diff before running another command. If it holds the
  intended change, rerunning `freeze`, `import`, or `record-nested` reports `no-op`.

An interrupted command prints no `COMMITTED` error, even when it has already replaced
the ledger. Review the ledger's diff before running another command. An interrupted
command can also leave a `type-history/.history-candidate-*` file, or a
`type-history-schema-*` directory in the system temporary directory. When no command
is running, delete them. The next command that uses `type-history-snapshot` removes
copies left there.

Each command updates one package's ledger. These commands do not modify stored record bytes.

## Build profiles and environment

Development builds let you work on a draft. Release builds require every version
to be frozen. To apply the same requirement during development:

```sh
TYPE_HISTORY_REQUIRE_FROZEN=1 cargo build --locked
```

| Consumer profile or setting | Ordinary draft or reset reservation |
| --- | --- |
| Development | Allowed with warning |
| `TYPE_HISTORY_REQUIRE_FROZEN=1 cargo build` | Rejected |
| Release family | Rejected |
| Custom profile inheriting `dev` | Development rules |
| Custom profile inheriting `release` | Release rules |

`TYPE_HISTORY_REQUIRE_FROZEN` must be unset or exactly `1`.
Empty strings, `0`, and `true` fail. This variable cannot relax release checks.
Custom profiles follow their inherited family, regardless of optimization or `debug_assertions`.

### When checks run

Cargo builds check source and configuration against the ledger.
Changes to the ledger, relevant modules, manifests, or strict settings rerun the
checks. Compiler assertions also check changed nested dependencies when build
output is cached. Builds do not freeze, repair, or rewrite the ledger.

### Package configuration

- A consumer needs a library target, the `build.rs` hook, and an initialized ledger.
  Without the hook, history declarations fail to compile.
- The ledger lives at `type-history/schemas.json`; its location is fixed.
- No `links` value or second declaration file is needed; manifest metadata is needed only for `snapshot-inputs`.
- `check` without `--package` selects workspace libraries containing the ledger.
  Use `check --package NAME` to check a specific library, including a missing-ledger failure.

### Variables used by tooling

The build hook sets `TYPE_HISTORY_LEDGER_PATH`, `TYPE_HISTORY_SCHEMA_ID_PREFIX`,
`TYPE_HISTORY_AUTHORITY_KIND`, and `TYPE_HISTORY_ADMISSION`. Do not set them yourself.

`TYPE_HISTORY_SCHEMA_EXPORT` selects the schema export build.
It must be unset or `1`. Only a non-strict development test build can observe
changed frozen shapes. Non-test builds retain their shape assertions. Release
and explicit strict builds reject the schema export build, including when every
version is frozen.

Lifecycle commands build the lifecycle snapshot with the `dev` profile. Cargo
`[env]` entries still apply. An entry such as
`TYPE_HISTORY_REQUIRE_FROZEN = { value = "1", force = true }` makes the schema
export build fail, so `check`, `freeze`, `reset`, `import`, and `record-nested` fail.

`TYPE_HISTORY_PRIVATE_SNAPSHOT` must be unset or `1`. With `1`, each lifecycle
command builds in a private temporary snapshot instead of reusing
`type-history-snapshot` in Cargo's target directory; see
[package setup](setup.md#3-initialize-the-schema-file). Other values fail the command.

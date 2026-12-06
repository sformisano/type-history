# Integration and supported types

The shop's receipt starts with integers and strings. Other events may need an address, a delivery status, or types declared in another module. This chapter shows how those types participate in the same historical schema checks.

Start with [package setup](setup.md) if the build hook and ledger are not configured yet.

## Modules and dependency names

Put histories in ordinary Rust modules and import the macro explicitly.
Types, callbacks, and backfill expressions resolve where the declaration
appears, including supported `self`, `super`, and `crate` paths.
Each expansion must match the source position, library module, and record type
discovered by the build hook. Copying a discovered declaration through `include!`
or another macro does not authorize a second history. Undiscovered or copied
histories are rejected in every build profile. Each admitted declaration also
receives the current ledger, frozen-shape, and strict checks.

Suppose the application calls its Type History dependency `history_api`. Cargo uses that key as the Rust crate name. With the sibling checkout from [package setup](setup.md), the dependency is:

<!-- integration:Cargo.toml -->
```toml
[dependencies]
history_api = { package = "type-history", path = "../type-history/crates/core/type-history" }
```

Use that name in the module containing the history:

<!-- reference:renamed-dependency.rs -->
```rust
use history_api::versioned;

#[versioned(stable_name = "shop.delivery.requested")]
pub struct Delivery {
    pub postal_code: String,
}
```

If you rename `type-history-build`, use that name in `build.rs` too.
The following rules also apply:

- **Dependency tables:** Runtime dependencies can be target-specific or inherited
  from the workspace. History declarations themselves must be unconditional.
- **Multiple dependency versions:** Use one Type History version, or the same
  dependency name across target tables. The macro's dependency-name resolver can
  choose an inactive alias when different versions use different names, causing
  compilation to fail. See the resolver's [documented edge cases](https://docs.rs/proc-macro-crate/3.5.0/proc_macro_crate/#edge-cases).
- **Generated names:** Avoid collisions with names such as `InvoiceV1` and
  `InvoiceV2`. Raw identifiers keep their Rust spelling; `r#type` is stored as `type`.
  Duplicate serialized field names are rejected.
- **Source directories:** A source directory can be named `target`. Lifecycle
  snapshots exclude Cargo's actual build output directory.
- **Source symlinks:** Package-local source symlinks keep Rust's module lookup
  relative to the authored path. Cargo uses modification times for change
  detection, so retargeting a symlink can require a forced rebuild. After
  retargeting source links, clean the package for the profile you will build,
  for example `cargo clean --package YOUR_PACKAGE --profile release`.

Discovery watches existing source files and directories that can gain a
competing module file. Unchanged file modules reuse Cargo's previous build when
build output stays outside those directories. Changes elsewhere in a watched
directory can also rerun the hook. If source modules sit beside `Cargo.toml`, use
a separate target directory to avoid watching build output. Custom generators
must report their own input files through Cargo's build-script directives.

Lifecycle snapshots preserve Cargo's resolved workspace boundaries, including
standalone packages excluded from an ancestor workspace. A snapshot can live
beneath that ancestor, as it does in Cargo's target directory, without making the
copied package join it. Changes to ancestor workspace manifests during validation
invalidate the snapshot. Workspace lookup ignores unrelated Cargo settings above
the snapshot directory while preserving the caller's selected toolchain.

## Nested records

A delivery event might contain an `Address` struct. Its fields are part of the stored event, so changing `Address` also changes the delivery's schema. Type History needs a schema for the nested struct to catch that change after freezing.

For a supporting struct such as `Address`:

1. Derive `type_history::Schema` to describe its structure for the build checks.
2. Derive Serde's `Serialize` and `Deserialize` for reading and writing its values.
3. Add `#[serde(deny_unknown_fields)]` so direct Serde reads of the supporting type also reject unexpected fields.

`Schema` generates the structure used by the build checks through `ResolvedSchema` and the schema export traits. Serde's derives read and write the values. Your constructors and validation still decide which addresses the application accepts.

Add this module to an initialized library:

<!-- example:nested-example.rs -->
```rust
pub mod addresses {
    use serde::{Deserialize, Serialize};
    use type_history::{versioned, Schema};

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
    #[serde(deny_unknown_fields)]
    pub struct Address {
        pub number: u32,
    }

    #[versioned(stable_name = "billing.address.record")]
    pub struct AddressRecord {
        pub address: Address,
    }

    #[test]
    fn nested_values_keep_their_closed_codec() {
        use serde_json::from_slice;
        use type_history::Versioned;

        let stored = from_slice(
            br#"{"stable_name":"billing.address.record","version":1,"payload":{"address":{"number":7}}}"#,
        ).unwrap();
        assert!(AddressRecord::from_versioned(stored).is_ok());
        assert!(from_slice::<Versioned<AddressRecord>>(
            br#"{"stable_name":"billing.address.record","version":1,"payload":{"address":{"number":7,"unknown":1}}}"#,
        ).is_err());
    }
}
```

Both `Versioned` and the raw JSON `decode` API check the field names when replaying a named struct or a named enum variant.
This also protects derived supporting records inside options, collections, and other records.
String-keyed maps accept application-defined keys. If a handwritten codec reads a record as a map, its visitor must check the keys itself.

The test accepts an address with `number` and rejects one with an unknown field.
Adding this module creates a new V1 draft. Freeze it before a release build.

Nested types follow these additional rules:

- Public supporting records may contain private nested field types.
- Generated history versions and current aliases can also be nested fields,
  including through `Option`. Their schema is the selected version's structure.
  The frozen entry also records which version the field holds, as
  [histories inside other histories](#histories-inside-other-histories) explains.
- The `Schema` derive accepts `#[serde(deny_unknown_fields)]` on the type. It rejects
  every other Serde or Schemars attribute on the type, its fields, and its variants.
- Place attribute macros, such as `#[serde_as]` from `serde_with`, above `#[derive(Schema)]`.
  Rust expands them first, so `Schema` checks the attributes they add. A macro below
  the derive could change the Serde format after `Schema` read the type, so `Schema`
  rejects it.
- The other type attributes that `Schema` accepts are documentation, lints, derives,
  `deprecated`, `must_use`, `non_exhaustive`, `repr`, `rustfmt` and `clippy` tool
  attributes, and [Redactable helpers](#redactable-integration).
- `Schema` rejects every other type attribute, including a helper attribute of another
  derive. A derive cannot tell such a helper from an attribute macro. Helper attributes
  on fields and variants are accepted.
- If a supporting type uses Schemars directly, use `schemars = "=1.2.2"`.

### Histories inside other histories

A history can be a field of another history. For example, an `Order` history can
hold its total as a value of a `Money` history. `Order` is the **outer history**,
and `Money` is the **nested history**.

The field can name a numbered version, such as `MoneyV1`, or the current alias
`Money`. Both are accepted. Name the numbered version. It ties each order version
to the money version that wrote its stored totals:

<!-- example:nested-history/v1.rs -->
```rust
pub mod orders {
    use type_history::versioned;

    #[versioned(stable_name = "shop.money")]
    pub struct Money {
        pub amount: u64,
        pub currency: String,
    }

    #[versioned(stable_name = "shop.order")]
    pub struct Order {
        pub total: MoneyV1,
    }
}
```

When you freeze `Order` V1, its ledger entry records the nested history and its
version on the `total` object, in the `x-type-history-version` keyword:

```json
"total": {
  "additionalProperties": false,
  "properties": {
    "amount": { "format": "uint64", "minimum": 0, "type": "integer" },
    "currency": { "type": "string" }
  },
  "required": ["amount", "currency"],
  "type": "object",
  "x-type-history-version": { "stable_name": "shop.money", "version": 1 }
}
```

The ledger records the version that the field holds, whether the source names
`MoneyV1` or the alias. The keyword also records a nested history inside `Option`,
`Vec`, arrays, maps, tuples, `Box`, supporting records, and enum variants, and a
history from another crate. The top-level document of `Money` has no keyword.
A ledger with no nested history is unchanged.

Builds and `check` compare the recorded version strictly. A frozen field must
keep the same stable name and version, and the same structure:

| Change to a frozen `Order` version | Result |
| --- | --- |
| `Money` gains V2, and the field names `MoneyV1` | Passes. Stored orders keep loading `MoneyV1` values. |
| `Money` gains V2, and the field names the alias `Money` | The build fails at the field. `check` reports `nested_version_changed`. |
| The field changes from `MoneyV1` to `MoneyV2` with no field update | The build fails, even when both versions have the same structure. `check` reports `nested_version_changed`. |
| The field changes from `MoneyV1` to a `Schema` record with the same structure | The build fails. `check` reports `nested_version_changed` with the actual value `"no recorded version"`. |
| A `Schema` record in the field becomes a history | The build fails. `check` reports `nested_version_unrecorded`. See [other changes to a nested history field](#other-changes-to-a-nested-history-field). |

The alias selects the newest `Money` version in every `Order` version that names
it, including frozen versions. Suppose `Money` V2 keeps its field types and
requires uppercase currency codes. If frozen `Order` V1 names the alias, the
build fails with this message:

```text
shop.order V1 field `total` changed its frozen wire shape; restore its type/history boundaries and add the next version. This field records shop.money V1; if it names the current alias, name that numbered version. Run the frontend history check for details
```

`cargo type-history check` reports the same field:

```text
shop: nested_version_changed shop.order V1 $["total"]: expected "shop.money V1", actual "shop.money V2"; Make the field hold the nested version recorded in the frozen entry, by its numbered name and not the current alias; for an intended change, restore the frozen schema and add the next containing-struct version.
```

Without this check, a stored V1 order would load its total as `MoneyV2`. Its
code `"eur"` would stay lowercase, because no `Money` conversion runs. To fix
the field, name `MoneyV1`. The ledger does not change, because the field still
holds `MoneyV1`. A field that names the numbered version from the start never
fails this way.

### Adopt a newer nested version

To adopt `MoneyV2`, add a field update to `Order`. Set `previous_type` to the
version that the earlier `Order` versions hold, and convert the total in the
callback with `MoneyV2::try_from`:

<!-- example:nested-history/v2.rs -->
```rust
pub mod orders {
    use std::convert::Infallible;
    use type_history::{versioned, DecodeError};

    #[versioned(stable_name = "shop.money")]
    pub struct Money {
        pub amount: u64,
        #[history(updated_in = v2, previous_type = String, backfill_fn = uppercase)]
        pub currency: String,
    }

    fn uppercase(previous: &MoneyV1) -> Result<String, Infallible> {
        Ok(previous.currency.to_ascii_uppercase())
    }

    #[versioned(stable_name = "shop.order")]
    pub struct Order {
        #[history(updated_in = v2, previous_type = MoneyV1, backfill_fn = current_total)]
        pub total: MoneyV2,
    }

    fn current_total(previous: &OrderV1) -> Result<MoneyV2, DecodeError> {
        MoneyV2::try_from(previous.total.clone())
    }

    #[test]
    fn stored_orders_convert_their_total() {
        use type_history::Versioned;

        let stored: Versioned<Order> = serde_json::from_str(
            r#"{"stable_name":"shop.order","version":1,"payload":{"total":{"amount":5,"currency":"eur"}}}"#,
        ).unwrap();
        assert_eq!(Order::from_versioned(stored).unwrap().total.currency, "EUR");
    }
}
```

After you freeze `Order` V2, the ledger records `shop.money` V1 in `Order` V1 and
`shop.money` V2 in `Order` V2.

Each history implements `TryFrom` from every version to the next version.
`MoneyV2::try_from` runs the same conversion as a read of a stored `MoneyV1`
record, so the `Order` callback does not copy the `uppercase` rule.
The error type is `DecodeError`. If the `Money` conversion fails, the `Order`
error reports the `Order` step and keeps the `Money` error as its source.
The newest version has no `TryFrom` to a later version, and no conversion runs backwards.

To cross more than one version, convert one step at a time. For example, when
`Order` adopts a `MoneyV3`:
`MoneyV3::try_from(MoneyV2::try_from(previous.total.clone())?)`.

WARNING: A history's own callback must not convert its own previous version
with this `TryFrom`. For example, a `Money` V2 callback that calls
`MoneyV2::try_from(previous.clone())` calls itself until the stack overflows.

### Other changes to a nested history field

**A `Schema` record becomes a history.** Suppose frozen `Order` V1 holds a
`Schema` record, and you turn that record into a history with the same structure.
The frozen entry holds a record with no recorded version, so the build fails.
`check` reports `nested_version_unrecorded`. Choose one way forward:

- Keep the `Schema` record in the frozen `Order` versions. Adopt the new history
  in the next `Order` version with a field update.
- Record the version with [`record-nested`](lifecycle.md#record-nested-history-versions).
  The field must name the version of the new history that has the frozen
  structure, such as `MoneyV1`. The command records that version. If that version
  is not frozen yet, the command's line ends with `(not yet frozen)`. Freeze it
  before release. Choose this only when
  the stored values mean what that version means.

**Sets.** A generated version does not implement `SetMembership`, so it cannot be
the element of a `HashSet` or `BTreeSet` field. Hold nested history values in a
`Vec`, an array, or a map.

**Fields frozen before recorded versions.** A ledger frozen before Type History
recorded nested versions has no keyword on these fields. The build fails, and
`check` reports `nested_version_unrecorded`. Run `record-nested` once, as the
[upgrade steps](lifecycle.md#upgrade-a-ledger-with-unrecorded-fields) describe.
`import` refuses a file written before recorded versions. Import it with the
release that wrote it, upgrade, then run `record-nested`, as
[import a complete history](lifecycle.md#import-a-complete-history) describes.

**The ledger is the authority.** Builds and `check` compare the source with the
ledger file. A hand edit that changes a recorded version in the ledger passes
both. Review ledger changes in version control, and compare released entries with
[`check --released-baseline`](lifecycle.md#compare-with-a-released-ledger).

**Stable names must be unique.** A recorded version is identified by its stable
name and version number only. Two histories must not share a stable name, even
in different crates. `record-nested` refuses a field whose nested stable name
more than one ledger defines. The refusal names each of these ledgers with its
package and path, because the tool cannot tell which one the field holds.

### Limits of recorded nested versions

Builds and `check` compare each recorded nested version with the version that
the source names at the field. They do not catch these cases:

- **A hand edit of the ledger.** Builds and `check` trust the ledger, as described
  above.
- **A hand-written `ResolvedSchema` or `WireNode` implementation.** The generated
  implementations carry the nested identity. A hand-written one that omits it
  records no version.
- **`reset` followed by `freeze`.** The new frozen entry records the versions that
  the source names at that time.
- **A change of meaning without a change of structure or version.** An edited
  conversion callback, or an edited draft, changes what stored records mean
  without a finding.
- **A nested history that no readable ledger and no local package defines.** For
  example, its ledger cannot be parsed, another frontend owns it, or a Git or
  registry dependency declares it and has not frozen it. `freeze` and `reset`
  print a note line for such a field and cannot check that the version is frozen.
- **A stable name that two other packages use.** `freeze` and `reset` check such a
  name against the ledgers that define it. They do not find a second package that
  declares the name and has not frozen it.
- **A dependent package outside the Cargo graph of the command.** `reset` checks
  the frozen entries of the packages in its own workspace and dependencies only.
  It cannot see a package in another workspace that records the version.
- **`record-nested` and another package's draft.** For a history of another
  package, a version that is not frozen there is a candidate only when the source
  names it at the field.

## Enum fields

A delivery can be pending or shipped with a tracking number. An enum represents those states inside a versioned struct. Derive `Schema` and Serde's traits on the enum, just as for `Address`. Keep `#[versioned]` on the containing struct:

<!-- example:enum-example.rs -->
```rust
pub mod deliveries {
    use serde::{Deserialize, Serialize};
    use type_history::{versioned, Schema};

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
    #[serde(deny_unknown_fields)]
    pub enum DeliveryState {
        Pending,
        Shipped { tracking: String },
    }

    #[versioned(stable_name = "shop.delivery.state")]
    pub struct Delivery {
        pub state: Option<DeliveryState>,
        pub previous_states: Vec<DeliveryState>,
    }

    #[test]
    fn read_delivery() {
        let stored = serde_json::from_str(
            r#"{"stable_name":"shop.delivery.state","version":1,"payload":{"state":{"Shipped":{"tracking":"PKG-42"}},"previous_states":["Pending"]}}"#,
        ).unwrap();
        let delivery = Delivery::from_versioned(stored).unwrap();
        assert_eq!(delivery.state, Some(DeliveryState::Shipped {
            tracking: "PKG-42".to_owned(),
        }));
        assert_eq!(delivery.previous_states, vec![DeliveryState::Pending]);
    }
}
```

Enums use Serde's externally tagged representation. A unit variant such as
`Pending` is the JSON string `"Pending"`. A payload variant uses its name as
the object's single key, as shown by `Shipped` above.

Supported variants are unit, one-field newtype, tuple with at least two fields,
and named-field variants. Their fields can contain other supported types.
Named-field variants require maps; use `rmp_serde::to_vec_named` for MessagePack.
Empty enums and zero-field tuple variants are unsupported. Empty named-field
variants are supported.

After freezing the delivery, adding a variant to `DeliveryState` would change its historical schema. Keep the old enum and introduce a new enum type through an `updated_in` field change. Supply `previous_type` and a backfill, as shown in the [payment example](https://github.com/sformisano/type-history/blob/main/crates/examples/invoice-history/src/payment.rs).

The containing struct owns the history. Enum variants have no history attributes or independent version numbers.

A variant containing one named struct can serialize exactly like a variant declaring those same fields itself. The frozen check compares their serialized structures, so it accepts that equivalent representation.

## Supported field contracts

History declarations use concrete structs with named fields, including empty
structs. Supporting records, enums, and nonempty tuple structs can appear as
fields. These supporting types do not own separate histories.

| Kind | Supported types and contract |
| --- | --- |
| Scalars | `bool`, `String`, and signed or unsigned integers from 8 to 128 bits |
| Sequences and options | `Vec<T>`, arrays of lengths 0–32, and `Option<T>` |
| Maps | `HashMap<String, V, S>` and `BTreeMap<String, V>` |
| Sets | `HashSet<T, S>` and `BTreeSet<T>` when `T` declares stable membership |
| Tuples | Bare tuples with 1–16 items and supporting tuple structs with at least one field |
| Owned pointers | `Box<T>`, plus `Rc<T>` and `Arc<T>` with the `rc` feature |
| Supporting types | Named records, externally tagged enums, and nonempty tuple structs with `Schema` and matching Serde support |

Array length, tuple length, and tuple position are part of the storage contract.
`Vec<u8>` has a dedicated byte contract. Other vectors use a sequence contract.
A one-field tuple struct uses Serde's newtype encoding. It differs from `(T,)`.

Maps require `String` keys. `HashMap` and `BTreeMap` have the same storage
contract when their value contracts match. The hasher and iteration order do
not affect compatibility. Serialization order is not a deterministic byte-order
promise.

Sets differ from sequences. `HashSet` and `BTreeSet` have the same storage
contract only when the element encoding and membership declaration match.
Standard Rust bounds still apply. `HashSet` needs `Eq + Hash`, and `BTreeSet`
needs `Ord`.

Built-in supported values provide membership declarations. Custom elements
must implement `SetMembership` with a stable, namespaced ID:

```rust
use type_history::{ConstantMembership, SetMembership};

impl SetMembership for CustomerCode {
    const MEMBERSHIP: ConstantMembership =
        ConstantMembership::custom("com.example:customer-code:case-folded:v1");
}
```

The declaration is a contract you maintain. `Schema` does not derive it or
prove custom `Eq`, `Hash`, or `Ord` behavior. Change the ID when membership
behavior changes. Introduce that change through a new history version.
Type History does not scan stored collections for duplicate members.

## Presence and nullable values

Named-field presence and nullability are separate parts of the contract.
`Option<T>` permits an omitted field or an explicit null. `Box`, `Rc`, and
`Arc` preserve the wrapped value's field-presence rule.

A one-field tuple struct is a required field even when its inner value is
`Option<T>`. Its field rejects omission and accepts an explicit null.
This preserves Serde's newtype encoding without treating the newtype as an
optional field.

Ambiguous nested nulls remain unsupported. For example,
`Option<NullableNewtype>` is rejected when `NullableNewtype` wraps `Option<T>`.
Tuple positions are always present, although a supported position can contain
an explicit null.

Changing only field presence is still a storage-contract change. Add a new
history version and migrate explicitly.

## Optional adapters

The facade has no default features. Enable only the integrations a record uses:

```toml
[dependencies]
type-history = { version = "=0.3.4", features = ["uuid", "rust-decimal", "time"] }
```

These features were introduced in 0.2.0. See
[package setup](setup.md#1-install-the-components) for matching library, build-hook,
and CLI versions.

| Feature | Public field type | Stored contract |
| --- | --- | --- |
| `typed-floats` | `typed_floats::NonNaNFinite<f32>` and `NonNaNFinite<f64>` | Finite JSON numbers with distinct 32-bit and 64-bit profiles |
| `uuid` | `type_history::adapters::UuidText` | Lowercase hyphenated UUID text; all UUID bit patterns |
| `rust-decimal` | `type_history::adapters::DecimalText` | Signed decimal text with a 96-bit coefficient and scale 0–28 |
| `chrono` | Five adapters in `type_history::adapters::chrono` | Shared checked date and time text profiles |
| `time` | Five adapters in `type_history::adapters::time` | The same checked profiles as `chrono` |
| `rc` | `Rc<T>` and `Arc<T>` | The inner value by value |

The temporal modules expose `Date`, `LocalTime`, `LocalDateTime`, `UtcInstant`,
and `OffsetDateTime`. Their shared domains are:

- Dates use proleptic Gregorian years `0000` through `9999`.
- Local times use seconds `00` through `59` and at most nine fraction digits.
- Local datetimes join the date and time with `T`.
- UTC instants end in `Z`.
- Offset datetimes retain a minute-aligned numeric offset.

Offset datetimes require both local and UTC dates to stay in range. The adapters
reject leap seconds, second offsets, excessive precision, and unknown `-00:00`
offsets. They write the shortest exact nanosecond fraction.

`DecimalText` preserves coefficient and scale, including trailing zeros.
Its membership follows numeric equality, so `1.0` and `1.00` are equal set
members. `OffsetDateTime` membership follows instant equality and ignores the
retained offset. The bytes still retain scale and offset.

Each UUID, decimal, and temporal adapter provides checked `TryFrom<Native>`,
`as_inner()`, and `into_inner()`.
It provides no mutable native access. Native values outside the profile fail
conversion. Native dependency Serde features cannot change the adapter's domain,
schema, or encoding.

Each profile is distinct from unrestricted `String`. The finite `f32` and `f64`
profiles are also distinct. Switching between these contracts requires a new
history version and an explicit migration.

## Tuple trait limits

Type History supports bare tuples through arity 16 because the supported codecs
handle those arities. Rust's standard `Debug` and `PartialEq` tuple implementations
stop at arity 12.

Use per-history derive options for a field containing a tuple of arity 13–16:

```rust
use type_history::versioned;

type Coordinates = (u8, u8, u8, u8, u8, u8, u8, u8, u8, u8, u8, u8, u8);

#[versioned(
    stable_name = "mapping.coordinates",
    derive_debug = false,
    derive_partial_eq = false,
)]
pub struct CoordinatesRecord {
    pub value: Coordinates,
}
```

Both options default to `true`. Each option applies to every retained version
in that history. Disabling one removes that generated implementation and its
field bound. `Clone` remains required.

When an option stays enabled, generated code uses the native field trait.
Custom `Debug` and `PartialEq` behavior is preserved. Type History does not
replace missing traits with byte comparison or structural formatting.

These options do not change schemas, payload bytes, frozen ledgers, migrations,
or set membership. Sets still require the standard equality, hash, or ordering
traits for their chosen collection.

## Redactable integration

Type History supports direct Redactable derives on concrete history records.
The [declaration attribute contract](macro.md#traits-and-declaration-attributes)
explains derive ordering and ownership of generated traits.
Add `redactable = "=0.15.0"` to the consuming package's dependencies.
Type History's runtime crates do not depend on Redactable.

<!-- example:redactable.rs -->
```rust
use redactable::{Secret, Sensitive};
use type_history::versioned;

#[versioned(stable_name = "account.created", derive_debug = false)]
#[derive(Sensitive)]
pub struct AccountCreated {
    #[sensitive(Secret)]
    pub owner_name: String,
}
```

Choose one Redactable derive for each declaration:

| Derive | Diagnostic output | Type History options and requirements |
| --- | --- | --- |
| `Sensitive` | Redacted structure and `Debug` | Set `derive_debug = false`. |
| `SensitiveDisplay` | Redacted template text and `Debug` | Set `derive_debug = false`. Supply a template. |
| `SensitiveDual` | Redacted structure, template text, and `Debug` | Set `derive_debug = false`. Supply a template. |
| `NotSensitive` | Raw serialized structure declared public | Native `Debug` can stay enabled. Audit every serialized field. |
| `NotSensitiveDisplay` | Existing `Display` text declared public | Native `Debug` can stay enabled. Implement `Display` for every retained numbered type. |

Combining these derives produces overlapping trait implementations.
Use `SensitiveDual` when both structural and template output are required.
Renamed dependencies, qualified paths, and renamed derive imports follow Rust's
normal resolution rules. Type History forwards derive paths without resolving
their identity.

Type History forwards field `sensitive`, `not_sensitive`, and `redactable`
helpers to each generated payload containing that field.
It forwards record helpers, including `error`, to the generated payload structs.
Redactable validates their syntax, placement, and policy bounds.
Derives and helpers never attach to the current alias or schema helpers.
Supporting records and enums combine their own Redactable, Serde, and
`Schema` derives using the [nested record rules](#nested-records).
An unannotated nested field uses its type's redaction behavior.
Declaring it `not_sensitive` bypasses that behavior.

### Historical policies and templates

Every retained version uses the policies in the current declaration.
Added fields receive their policies starting with their declared version.
Removed fields retain their current annotations on versions containing them.
A policy on a type-changed field must compile for every retained field type.
For example, a string-only policy cannot also redact an earlier numeric field.
Compilation fails for incompatible policies, even when application code never
constructs the old type.

Display templates come from `#[error("...")]` or doc comments.
The same template applies to every version, including historical structs.
Every referenced field must exist in every version using that template.
A template referencing an added or removed field fails compilation on versions
where that field is absent. Type History does not rewrite templates or supply
missing fields. Display-only redaction checks the fields referenced by the
template; `SensitiveDual` also checks the complete structure.

Policies and templates do not change storage schemas or require new schema
versions by themselves. The frozen ledger does not preserve historical privacy
semantics. Editing an annotation or policy implementation can change diagnostics
for previously stored records. Test these outputs alongside conversion behavior.

### Persistence and diagnostic boundaries

Raw Serde serialization preserves business values, including sensitive fields.
Use `ToRedacted::to_redacted` for the diagnostic projection.
Redactable's sensitive derives own the payload's redacted `Debug` implementation.
Neither deriving redaction nor disabling Type History's `Debug` creates a
redacted `Display` or `std::error::Error` implementation.
`#[error(...)]` supplies Redactable's template; it does not implement either trait.
Conversion error display text and source chains retain their own contracts.
Inspect those contracts before logging errors or raw serialized values.

The [reference declarations](https://github.com/sformisano/type-history/blob/main/crates/examples/invoice-history/src/redaction.rs)
and [compatibility tests](https://github.com/sformisano/type-history/blob/main/crates/examples/invoice-history/tests/redactable.rs)
exercise all five derives, retained field changes, nested types, and raw codecs.
The [compiler tests](https://github.com/sformisano/type-history/blob/main/crates/core/cargo-type-history/tests/standalone/compiler/redaction.rs)
compile the exact example above and reject incompatible derives, policies, and templates.
Run these checks from the repository root:

```sh
cargo test -p invoice-history --test redactable --locked
cargo test -p cargo-type-history --test standalone compiler::redaction --locked
```

## Shared JSON library features

Type History builds `serde_json` with its `arbitrary_precision`, `float_roundtrip`,
and `raw_value` features. The decoder buffers stored numbers with
`arbitrary_precision`, so they keep their precision.
Cargo builds one copy of `serde_json` 1.x for the whole application, with every
feature that any dependency requests. The application's own `serde_json` code
therefore runs with these features, and the application cannot turn them off.

The `arbitrary_precision` feature changes how ordinary application types behave.
These changes affect types that do not use Type History:

- **Floats in buffered types fail to load.** Serde buffers internally tagged enums,
  untagged enums, and `#[serde(flatten)]` fields. A float inside them fails to load.
  The error is `invalid type: map, expected f64` or `data did not match any variant`.
  Integers that fit in 64 bits still load.
- **An untagged enum can select another variant.** An enum with a float variant and
  a map variant loads the JSON number `1.5` as the map variant. No error reports it.
- **`serde_json::Value` numbers change in other formats.** A `Value` writes each
  number to MessagePack as a map with the key `$serde_json::private::Number`. A value
  read from earlier MessagePack bytes is written back as different bytes.
- **`serde_json::Value` numbers keep their text.** The numbers `1.0` and `1.00` are
  not equal. The number `1.0e2` is written as `1.0e+2`, not `100.0`. A number
  outside the `f64` range, such as `1e400`, loads.

Before adding Type History to an existing application, search the application and
its dependencies for these patterns. Then run their tests with the dependency added.

## Codec guarantees

The storage guarantees cover JSON and MessagePack with named struct fields.
Use `rmp_serde::to_vec_named` for MessagePack. The three `Versioned` fields and the
payload fields can appear in any order when decoding.

Use the default binary deserializer for stored MessagePack. Switching it to
`with_human_readable()` can reject a map whose first key is the literal
`$serde_json::private::Number`. The default `rmp_serde::from_slice` reads it.

Type History writers round-trip finite floats at the declared width, including
signed zero and subnormal values. An external MessagePack writer should emit
binary32 for a finite `f32` and binary64 for a finite `f64`. Reading a binary64
value into an `f32` rounds it to binary32. For example, `1e-100` becomes zero.
An overflow to infinity fails the finite-value check.

Decimal and temporal adapters preserve coefficient and scale, nanoseconds, and
retained offsets within their documented domains. They reject out-of-domain values.

Other Serde formats are outside this guarantee. MessagePack payload struct arrays
are unsupported. Map iteration order does not promise deterministic serialized
bytes.

### Validating records outside Rust

Read each field’s integer `format` and enforce its signedness and width.
For example, a frozen `uint32` field admits integers from 0 through 4294967295.
A standard JSON Schema validator that treats `format` as an annotation may accept
4294967296. The Type History reader rejects it. External validators also need
to implement the stored `x-type-history-profile` and `x-type-history-membership`
contracts for fields that use them. The stored `x-type-history-version` keyword
only names the version of a nested history. It adds no rule for the stored value,
and a standard JSON Schema validator ignores a keyword that it does not know.

For MessagePack interoperability with `rmp-serde`, encode `i128` and `u128`
as binary values containing exactly 16 big-endian bytes. Signed values use
two’s complement.

## Changes that require migration

An unchanged version requires the same complete storage contract. This includes
representation, admitted domain, field presence, logical profile, set membership,
tuple order, and tuple arity.

For example, these substitutions require a new version:

- `Vec<T>` to a set
- `NonNaNFinite<f32>` to `NonNaNFinite<f64>`
- `UuidText` or `DecimalText` to `String`
- a required nullable newtype to `Option<T>`
- a changed custom membership ID

Keep the previous field type in the retained version. Add an `updated_in` record
with `previous_type` and an explicit conversion. Frozen checks do not certify
custom conversion meaning, `Eq`, `Hash`, `Ord`, or serialization behavior.
Existing frozen ledger bytes remain unchanged. Schema keywords such as
`x-type-history-membership` appear only in entries whose fields use them.

## Unsupported scope

The authoring API rejects:

- history roots that are enums, tuple structs, unit structs, generic, or recursive
- non-string map keys, unit values, and empty tuple structs
- raw or non-finite floats, pointer-sized integers, and ambiguous nested options
- borrowed data, weak pointers, cycles, locks, and atomics
- arbitrary-precision decimals, named timezones, and epoch-unit profiles
- arbitrary Serde `rename`, `default`, `flatten`, `skip`, `alias`, or `with` overrides
- async callbacks and callbacks that consume the whole previous record
- conditionally compiled history declarations

Supported feature-selected aliases still undergo frozen storage-contract checks.
`Box`, `Rc`, and `Arc` store only the inner value. Allocation identity and
sharing are not preserved.

When a field type lacks schema support, compilation points to that field type.
For a supported record, enum, or tuple struct, derive `Schema` as shown above.
For another type, choose a supported stored representation.

Each retained version adds generated code. Type History validates the declared
version range before generation. A mistaken large version number fails before
the generator creates those versions.

An existing history can enter a package through [import](lifecycle.md#import-a-complete-history).
Its ledger must include every version starting at V1.

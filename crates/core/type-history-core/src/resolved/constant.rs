//! Exact static representation of the closed wire language.

use super::{
    ConstantMembership, FieldPresence, SchemaField, SchemaShape, SchemaVariant, SchemaVariantShape,
    StorageProfile,
};

#[derive(Clone, Copy)]
pub enum ConstantShape {
    Bool,
    I8,
    I16,
    I32,
    I64,
    I128,
    U8,
    U16,
    U32,
    U64,
    U128,
    String,
    Bytes,
    Option(&'static Self),
    Sequence(&'static Self),
    Array(&'static Self, usize),
    Map(&'static Self),
    Set(&'static Self, ConstantMembership),
    Tuple(ConstantItems),
    Profile(StorageProfile),
    Record(ConstantFields),
    Enum(ConstantVariants),
    /// One numbered version of another history, nested as a value.
    Version(ConstantVersion, &'static Self),
}
/// Stable name and version number of a nested history version.
#[derive(Debug, Clone, Copy)]
pub struct ConstantVersion {
    pub stable_name: &'static str,
    pub version: u32,
}
impl ConstantVersion {
    pub const fn same(&self, other: &Self) -> bool {
        let a = self.stable_name.as_bytes();
        let b = other.stable_name.as_bytes();
        if self.version != other.version || a.len() != b.len() {
            return false;
        }
        let mut index = 0;
        while index < a.len() {
            if a[index] != b[index] {
                return false;
            }
            index += 1;
        }
        true
    }
}
#[derive(Clone, Copy)]
pub enum ConstantName {
    End,
    Byte(u8, &'static Self),
}
#[derive(Clone, Copy)]
pub enum ConstantItems {
    End,
    Item(&'static ConstantShape, &'static Self),
}
#[derive(Clone, Copy)]
pub enum ConstantFields {
    End,
    Field(
        ConstantName,
        FieldPresence,
        &'static ConstantShape,
        &'static Self,
    ),
}
#[derive(Clone, Copy)]
pub enum ConstantVariants {
    End,
    Variant(ConstantName, ConstantVariant, &'static Self),
}
#[derive(Clone, Copy)]
pub enum ConstantVariant {
    Unit,
    Newtype(&'static ConstantShape),
    Tuple(ConstantItems),
    Record(ConstantFields),
}

impl ConstantShape {
    pub const fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Bool, Self::Bool)
            | (Self::I8, Self::I8)
            | (Self::I16, Self::I16)
            | (Self::I32, Self::I32)
            | (Self::I64, Self::I64)
            | (Self::I128, Self::I128)
            | (Self::U8, Self::U8)
            | (Self::U16, Self::U16)
            | (Self::U32, Self::U32)
            | (Self::U64, Self::U64)
            | (Self::U128, Self::U128)
            | (Self::String, Self::String)
            | (Self::Bytes, Self::Bytes) => true,
            (Self::Option(a), Self::Option(b))
            | (Self::Sequence(a), Self::Sequence(b))
            | (Self::Map(a), Self::Map(b)) => a.same(b),
            (Self::Array(a, an), Self::Array(b, bn)) => *an == *bn && a.same(b),
            (Self::Set(a, am), Self::Set(b, bm)) => a.same(b) && am.same(bm),
            (Self::Tuple(a), Self::Tuple(b)) => a.same(b),
            (Self::Profile(a), Self::Profile(b)) => a.same(*b),
            (Self::Record(a), Self::Record(b)) => a.same(b),
            (Self::Enum(a), Self::Enum(b)) => a.same(b),
            (Self::Version(a, av), Self::Version(b, bv)) => a.same(b) && av.same(bv),
            _ => false,
        }
    }

    /// The shape of a type's own document: a nested version's identity belongs
    /// only to the containing value.
    pub const fn root(&self) -> &Self {
        match self {
            Self::Version(_, value) => value,
            shape => shape,
        }
    }

    pub fn schema(&self) -> SchemaShape {
        match self {
            Self::Bool => SchemaShape::Bool,
            Self::I8 => SchemaShape::I8,
            Self::I16 => SchemaShape::I16,
            Self::I32 => SchemaShape::I32,
            Self::I64 => SchemaShape::I64,
            Self::I128 => SchemaShape::I128,
            Self::U8 => SchemaShape::U8,
            Self::U16 => SchemaShape::U16,
            Self::U32 => SchemaShape::U32,
            Self::U64 => SchemaShape::U64,
            Self::U128 => SchemaShape::U128,
            Self::String => SchemaShape::String,
            Self::Bytes => SchemaShape::Bytes,
            Self::Option(value) => SchemaShape::Option {
                value: Box::new(value.schema()),
            },
            Self::Sequence(value) => SchemaShape::Sequence {
                value: Box::new(value.schema()),
            },
            Self::Array(value, length) => SchemaShape::Array {
                value: Box::new(value.schema()),
                length: *length,
            },
            Self::Map(value) => SchemaShape::Map {
                value: Box::new(value.schema()),
            },
            Self::Set(value, membership) => SchemaShape::Set {
                value: Box::new(value.schema()),
                membership: membership.membership(),
            },
            Self::Tuple(items) => SchemaShape::Tuple {
                items: items.items(),
            },
            Self::Profile(profile) => SchemaShape::Profile { profile: *profile },
            Self::Record(fields) => SchemaShape::Record {
                fields: fields.fields(),
            },
            Self::Enum(variants) => SchemaShape::Enum {
                variants: variants.variants(),
            },
            Self::Version(identity, value) => SchemaShape::Version {
                stable_name: identity.stable_name.to_owned(),
                version: identity.version,
                value: Box::new(value.schema()),
            },
        }
    }
}
impl ConstantName {
    const fn same(&self, other: &Self) -> bool {
        let mut left = self;
        let mut right = other;
        loop {
            match (left, right) {
                (Self::End, Self::End) => return true,
                (Self::Byte(a, at), Self::Byte(b, bt)) if *a == *b => {
                    left = at;
                    right = bt;
                }
                _ => return false,
            }
        }
    }
    pub(super) fn name(&self) -> String {
        let mut bytes = Vec::new();
        let mut name = self;
        while let Self::Byte(byte, tail) = name {
            bytes.push(*byte);
            name = tail;
        }
        String::from_utf8(bytes).expect("Type History generated a UTF-8 wire name")
    }
}
impl ConstantItems {
    const fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::End, Self::End) => true,
            (Self::Item(a, at), Self::Item(b, bt)) => a.same(b) && at.same(bt),
            _ => false,
        }
    }
    pub(super) fn items(&self) -> Vec<SchemaShape> {
        let mut values = Vec::new();
        let mut next = self;
        while let Self::Item(value, tail) = next {
            values.push(value.schema());
            next = tail;
        }
        values
    }
}
impl ConstantFields {
    const fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::End, Self::End) => true,
            (Self::Field(an, ap, a, at), Self::Field(bn, bp, b, bt)) => {
                an.same(bn) && ap.same(*bp) && a.same(b) && at.same(bt)
            }
            _ => false,
        }
    }
    pub(super) fn fields(&self) -> Vec<SchemaField> {
        let mut values = Vec::new();
        let mut next = self;
        while let Self::Field(name, presence, value, tail) = next {
            values.push(SchemaField {
                name: name.name(),
                presence: *presence,
                schema: value.schema(),
            });
            next = tail;
        }
        values
    }
}
impl ConstantVariant {
    /// Canonicalize an externally tagged newtype containing a record or tuple.
    pub const fn newtype(value: &'static ConstantShape) -> Self {
        match value {
            ConstantShape::Record(fields) => Self::Record(*fields),
            ConstantShape::Tuple(items) => Self::Tuple(*items),
            value => Self::Newtype(value),
        }
    }

    const fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Unit, Self::Unit) => true,
            (Self::Newtype(a), Self::Newtype(b)) => a.same(b),
            (Self::Tuple(a), Self::Tuple(b)) => a.same(b),
            (Self::Record(a), Self::Record(b)) => a.same(b),
            (Self::Newtype(ConstantShape::Record(a)), Self::Record(b))
            | (Self::Record(a), Self::Newtype(ConstantShape::Record(b))) => a.same(b),
            (Self::Newtype(ConstantShape::Tuple(a)), Self::Tuple(b))
            | (Self::Tuple(a), Self::Newtype(ConstantShape::Tuple(b))) => a.same(b),
            _ => false,
        }
    }
    pub(super) fn shape(&self) -> SchemaVariantShape {
        match self {
            Self::Unit => SchemaVariantShape::Unit,
            Self::Newtype(ConstantShape::Record(fields)) => SchemaVariantShape::Record {
                fields: fields.fields(),
            },
            Self::Newtype(ConstantShape::Tuple(items)) | Self::Tuple(items) => {
                SchemaVariantShape::Tuple {
                    items: items.items(),
                }
            }
            Self::Newtype(value) => SchemaVariantShape::Newtype {
                schema: Box::new(value.schema()),
            },
            Self::Record(fields) => SchemaVariantShape::Record {
                fields: fields.fields(),
            },
        }
    }
}
impl ConstantVariants {
    const fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::End, Self::End) => true,
            (Self::Variant(an, a, at), Self::Variant(bn, b, bt)) => {
                an.same(bn) && a.same(b) && at.same(bt)
            }
            _ => false,
        }
    }
    pub(super) fn variants(&self) -> Vec<SchemaVariant> {
        let mut values = Vec::new();
        let mut next = self;
        while let Self::Variant(name, value, tail) = next {
            values.push(SchemaVariant {
                name: name.name(),
                shape: value.shape(),
            });
            next = tail;
        }
        values
    }
}

#[cfg(test)]
mod tests {
    use super::super::profile::{
        Date, DecimalText, Finite32, Finite64, LocalDateTime, LocalTime, OffsetDateTime,
        UtcInstant, UuidText,
    };
    use super::super::{
        Bool, ConstantMembership, End, Enumeration, Field, FixedArray, Item, Map, NameByte,
        NameEnd, Newtype, NewtypeVariant, Optional, Profile, Record, RecordVariant, Set,
        SetMembership, StringValue, Tuple, TupleVariant, UnitVariant, Variant, Vector, WireNode,
        I128, I16, I32, I64, I8, U128, U16, U32, U64, U8,
    };
    use super::{ConstantShape, ConstantVersion};
    use crate::resolved::SchemaShape;

    struct Exact;
    impl SetMembership for Exact {
        const MEMBERSHIP: ConstantMembership = ConstantMembership::custom("example:exact:v1");
    }
    struct Folded;
    impl SetMembership for Folded {
        const MEMBERSHIP: ConstantMembership = ConstantMembership::custom("example:folded:v1");
    }

    fn add<T: WireNode>(values: &mut Vec<(ConstantShape, SchemaShape)>) {
        values.push((T::SHAPE, T::schema()));
    }

    type A = NameByte<b'a', NameEnd>;
    type B = NameByte<b'b', NameEnd>;
    type Fields = Item<Field<A, Optional<U32>>, Item<Field<B, Vector<U8>>, End>>;
    type Narrow = Item<Field<A, U32>, End>;

    /// A generated version as a field: its identity around its record.
    macro_rules! version {
        ($node:ident, $name:literal, $version:literal, $fields:ty) => {
            struct $node;
            impl WireNode for $node {
                const SHAPE: ConstantShape = ConstantShape::Version(
                    ConstantVersion {
                        stable_name: $name,
                        version: $version,
                    },
                    &<Record<$fields> as WireNode>::SHAPE,
                );
            }
        };
    }
    version!(MoneyV1, "shop.money", 1, Fields);
    version!(MoneyV2, "shop.money", 2, Fields);
    version!(OtherV1, "shop.other", 1, Fields);
    version!(MoneyV1Narrow, "shop.money", 1, Narrow);

    #[test]
    fn exact_constant_comparison_matches_every_runtime_constructor() {
        let mut values = Vec::new();
        macro_rules! nodes { ($($node:ty),* $(,)?) => { $(add::<$node>(&mut values);)* }; }
        nodes!(Bool,I8,I16,I32,I64,I128,U8,U16,U32,U64,U128,StringValue,
            Optional<U32>,Optional<U64>,Vector<U8>,Vector<U32>,Vector<U64>,
            FixedArray<U8,1>,FixedArray<U8,2>,FixedArray<U32,2>,Record<End>,Record<Fields>,
            Record<Item<Field<A,U32>,End>>,Record<Item<Field<B,U32>,End>>,
            Enumeration<Item<Variant<A,UnitVariant>,End>>,
            Enumeration<Item<Variant<B,UnitVariant>,End>>,
            Enumeration<Item<Variant<A,NewtypeVariant<U32>>,End>>,
            Enumeration<Item<Variant<A,TupleVariant<Item<U32,End>>>,End>>,
            Enumeration<Item<Variant<A,RecordVariant<Fields>>,End>>,
            Enumeration<Item<Variant<A,NewtypeVariant<Record<Fields>>>,End>>,
            Optional<Record<Fields>>,Vector<Record<Fields>>,
            Map<U32>, Map<U64>, Map<Record<Fields>>,
            Set<U8, Exact>, Set<StringValue, Exact>, Set<StringValue, Folded>,
            Tuple<Item<U32,End>>, Tuple<Item<U32,Item<U64,End>>>, Tuple<Item<U64,Item<U32,End>>>,
            Profile<Finite32>, Profile<Finite64>, Profile<UuidText>,
            Profile<DecimalText>, Profile<Date>, Profile<LocalTime>,
            Profile<LocalDateTime>, Profile<UtcInstant>, Profile<OffsetDateTime>,
            Newtype<U32>, Newtype<Optional<U32>>,
            Record<Item<Field<A, Newtype<Optional<U32>>>, End>>,
            Record<Item<Field<A, Optional<U32>>, End>>,
            Enumeration<Item<Variant<A, NewtypeVariant<Tuple<Item<U32,End>>>>,End>>,
            MoneyV1, MoneyV2, OtherV1, MoneyV1Narrow, Record<Narrow>,
            Optional<MoneyV1>, Vector<MoneyV1>, Newtype<MoneyV1>,
            Enumeration<Item<Variant<A,NewtypeVariant<MoneyV1>>,End>>,
            Enumeration<Item<Variant<A,NewtypeVariant<MoneyV2>>,End>>);
        for (constant, runtime) in &values {
            assert_eq!(constant.schema(), *runtime);
        }
        for (a, ar) in &values {
            for (b, br) in &values {
                assert_eq!(a.same(b), ar == br);
            }
        }
    }

    #[test]
    fn a_root_shape_drops_only_the_outer_identity() {
        const ROOT: &ConstantShape = MoneyV1::SHAPE.root();
        assert!(ROOT.same(&Record::<Fields>::SHAPE));
        assert!(!MoneyV1::SHAPE.same(&Record::<Fields>::SHAPE));
        assert!(Record::<Fields>::SHAPE
            .root()
            .same(&Record::<Fields>::SHAPE));
        assert!(Optional::<MoneyV1>::SHAPE
            .root()
            .same(&Optional::<MoneyV1>::SHAPE));
    }
}

//! Static composition of type fields.
use super::TypeField;
use core::ops::RangeInclusive;
use nitori_hetero::{
    for_list_sum_shapes,
    list::{FullList, List, List0, NonEmpty},
    sum::{FullSum, Sum, Sum0},
};
use snafu::Snafu;

/// Inclusive ranges claimed by one or more parts. Reversed ranges are empty.
#[derive(Debug)]
pub enum ClaimedValues<K: 'static> {
    /// Values claimed together.
    Ranges(&'static [RangeInclusive<K>]),
    /// Union without allocating a combined array.
    Join(&'static Self, &'static Self),
}

impl<K> ClaimedValues<K> {
    /// No claimed values.
    pub const NONE: Self = Self::Ranges(&[]);
    /// Claim all values in these ranges.
    pub const fn new(ranges: &'static [RangeInclusive<K>]) -> Self {
        Self::Ranges(ranges)
    }
    /// Combine two sets of claims.
    pub const fn join(first: &'static Self, rest: &'static Self) -> Self {
        Self::Join(first, rest)
    }

    /// Whether the sets have no common value.
    pub const fn is_disjoint(&self, other: &Self) -> bool
    where
        K: const Ord,
    {
        match self {
            Self::Join(a, b) => a.is_disjoint(other) && b.is_disjoint(other),
            Self::Ranges(ranges) => {
                let mut i = 0;
                while i < ranges.len() {
                    if !other.excludes(&ranges[i]) {
                        return false;
                    }
                    i += 1;
                }
                true
            }
        }
    }

    /// Whether the entire range is outside these claims.
    pub const fn excludes(&self, range: &RangeInclusive<K>) -> bool
    where
        K: const Ord,
    {
        if range.start() > range.end() {
            return true;
        }
        match self {
            Self::Join(a, b) => a.excludes(range) && b.excludes(range),
            Self::Ranges(ranges) => {
                let mut i = 0;
                while i < ranges.len() {
                    let r = &ranges[i];
                    if r.start() <= r.end() && r.start() <= range.end() && range.start() <= r.end()
                    {
                        return false;
                    }
                    i += 1;
                }
                true
            }
        }
    }

    /// Whether any part claims this value.
    pub const fn contains(&self, value: K) -> bool
    where
        K: const Ord + Copy,
    {
        !self.excludes(&(value..=value))
    }
}

/// One contribution to a type registry. Its type must accept precisely
/// the claimed raw values.
pub trait TypePart<K: 'static> {
    /// The values recognized by this part.
    const CLAIMED: ClaimedValues<K>;
    /// The interpretation of one of these values.
    type Type: TypeField<Raw = K>;
}

/// A list of parts in dispatch order. Assert `CLAIMS_VALID` in a const
/// context at the point of composition to reject ambiguous lists.
pub trait TypeSet<K: Clone + 'static>: List {
    /// Union of all claims.
    const CLAIMED: ClaimedValues<K>;
    /// Whether distinct parts claim disjoint sets.
    const CLAIMS_VALID: bool;
    /// The canonical `Sum![...]` in list order (`Sum0` when empty).
    /// Nonempty lists implement [`TypeField`] directly; wrap in
    /// [`ClosedType`] or [`OpenType`] when generic over possibly empty lists.
    type Type: Sum + TypeAlternatives<K>;
}

impl<K: Clone + 'static> TypeSet<K> for List0 {
    const CLAIMED: ClaimedValues<K> = ClaimedValues::NONE;
    const CLAIMS_VALID: bool = true;
    type Type = Sum0;
}

/// No alternative recognizes the original field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
#[snafu(display("unclaimed type field"))]
pub struct UnclaimedTypeError<K> {
    /// The original field.
    pub raw: K,
}

mod sealed {
    pub trait Sealed<K> {}
    impl<K> Sealed<K> for super::Sum0 {}
    impl<K, S: super::TypeField<Raw = K>> Sealed<K> for S {}
}

/// The interpretations tried by [`OpenType`], including the empty tail
/// of a sum. Sealed to keep the mapping consistent with [`TypeField`].
pub trait TypeAlternatives<K>: sealed::Sealed<K> + Sized {
    /// Recover the raw field.
    fn raw(&self) -> K;
    /// Try the known alternatives in order.
    fn find(raw: K) -> Option<Self>;
}
impl<K> TypeAlternatives<K> for Sum0 {
    fn raw(&self) -> K {
        match *self {}
    }
    fn find(_: K) -> Option<Self> {
        None
    }
}

impl<K, S: TypeField<Raw = K>> TypeAlternatives<K> for S {
    fn raw(&self) -> K {
        self.to_raw()
    }
    fn find(raw: K) -> Option<Self> {
        Self::try_from_raw(raw).ok()
    }
}

macro_rules! parts {
    (empty $list:path, $sum:path) => {};
    (segment $l:ident::list::$list:ident, $s:ident::sum::$sum:ident;
     $rest:ident $tail:ident, $remaining:ident $next:ident;
     ($first:ident $ft:ident $fv:ident $variant:ident $pos:literal)
     $(($item:ident $ty:ident $value:ident $other:ident $index:literal))*) => {
        impl<K: Clone + 'static + const Ord, $first: TypePart<K>, $($item,)*
            $rest: FullList, Tail: TypeSet<K>> TypeSet<K>
            for $l::list::$list<$first, $($item,)* $rest>
        where
            Self: NonEmpty<Tail = Tail>,
            <Tail::Type as Sum>::Prepended<$first::Type>: TypeField<Raw = K>,
        {
            const CLAIMED: ClaimedValues<K> = ClaimedValues::Join(&$first::CLAIMED, &Tail::CLAIMED);
            const CLAIMS_VALID: bool = Tail::CLAIMS_VALID && $first::CLAIMED.is_disjoint(&Tail::CLAIMED);
            type Type = <Tail::Type as Sum>::Prepended<$first::Type>;
        }

        impl<$ft: TypeField<Raw: Clone>, $($ty: TypeField<Raw = $ft::Raw>,)*
            $remaining: FullSum + TypeAlternatives<$ft::Raw>>
            TypeField for $s::sum::$sum<$ft, $($ty,)* $remaining> {
            type Raw = $ft::Raw;
            type Error = UnclaimedTypeError<Self::Raw>;

            fn to_raw(&self) -> Self::Raw {
                match self {
                    Self::$variant(v) => v.to_raw(),
                    $(Self::$other(v) => v.to_raw(),)*
                    Self::$next(rest) => rest.raw(),
                }
            }

            fn try_from_raw(raw: Self::Raw) -> Result<Self, Self::Error> {
                if let Ok(v) = $ft::try_from_raw(raw.clone()) {
                    return Ok(Self::$variant(v));
                }
                $(if let Ok(v) = $ty::try_from_raw(raw.clone()) {
                    return Ok(Self::$other(v));
                })*
                $remaining::find(raw.clone()).map(Self::$next).ok_or(UnclaimedTypeError { raw })
            }
        }
    }
}
for_list_sum_shapes!(parts);

/// A closed type registry rejecting unrecognized fields with
/// [`UnclaimedTypeError`], usable generically even when the registry is empty.
pub struct ClosedType<S, K>(S, core::marker::PhantomData<fn() -> K>);

impl<S, K> ClosedType<S, K> {
    /// Wrap an interpreted registry value.
    pub const fn new(value: S) -> Self {
        Self(value, core::marker::PhantomData)
    }

    /// Borrow the interpreted registry value.
    pub const fn inner(&self) -> &S {
        &self.0
    }

    /// Unwrap the interpreted registry value.
    pub fn into_inner(self) -> S {
        self.0
    }
}

impl<S, K> From<S> for ClosedType<S, K> {
    fn from(value: S) -> Self {
        Self::new(value)
    }
}

impl<S: Clone, K> Clone for ClosedType<S, K> {
    fn clone(&self) -> Self {
        Self::new(self.0.clone())
    }
}

impl<S: Copy, K> Copy for ClosedType<S, K> {}

impl<S: core::fmt::Debug, K> core::fmt::Debug for ClosedType<S, K> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_tuple("ClosedType").field(&self.0).finish()
    }
}

impl<S: PartialEq, K> PartialEq for ClosedType<S, K> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<S: Eq, K> Eq for ClosedType<S, K> {}

impl<S: PartialOrd, K> PartialOrd for ClosedType<S, K> {
    fn partial_cmp(&self, other: &Self) -> Option<core::cmp::Ordering> {
        self.0.partial_cmp(&other.0)
    }
}

impl<S: Ord, K> Ord for ClosedType<S, K> {
    fn cmp(&self, other: &Self) -> core::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}

impl<S: core::hash::Hash, K> core::hash::Hash for ClosedType<S, K> {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl<S: TypeAlternatives<K>, K: Clone> TypeField for ClosedType<S, K> {
    type Raw = K;
    type Error = UnclaimedTypeError<K>;
    fn to_raw(&self) -> K {
        self.0.raw()
    }
    fn try_from_raw(raw: K) -> Result<Self, UnclaimedTypeError<K>> {
        S::find(raw.clone())
            .map(Self::new)
            .ok_or(UnclaimedTypeError { raw })
    }
}

/// An extensible type registry retaining unrecognized fields verbatim.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpenType<S, K> {
    /// A recognized alternative.
    Known(S),
    /// A raw field outside the registry.
    Unknown(K),
}

impl<S: TypeAlternatives<K>, K: Clone> TypeField for OpenType<S, K> {
    type Raw = K;
    type Error = !;
    fn to_raw(&self) -> K {
        match self {
            Self::Known(v) => v.raw(),
            Self::Unknown(k) => k.clone(),
        }
    }
    fn try_from_raw(raw: K) -> Result<Self, !> {
        Ok(S::find(raw.clone()).map_or(Self::Unknown(raw), Self::Known))
    }
}

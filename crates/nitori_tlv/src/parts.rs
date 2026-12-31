//! Static composition of type fields.
use super::TypeField;
use core::ops::RangeInclusive;
use nitori_hetero::{
    for_list_sum_shapes,
    list::{FullList, List, List0},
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

/// One contribution to a type registry. Its field must accept precisely
/// the claimed raw values. Implement this trait directly on the field
/// with `type Type = Self` to keep a single declaration of those values.
/// If a separate marker names the field, the field must also implement
/// this trait for dispatch and the marker must forward its claims.
pub trait TypePart<K: 'static> {
    /// The values recognized by this part.
    const CLAIMED: ClaimedValues<K>;
    /// The interpretation of one of these values.
    type Type: TypeField<Raw = K>;
}

/// A list of parts in dispatch order.
///
/// Reading [`Self::CLAIMED`] checks for overlaps between distinct parts at
/// compile time. Merely naming a type alias does not evaluate constants.
/// Dispatch through the resulting sum checks the fields' own declarations
/// when either [`TypeField`] method is instantiated.
///
/// Two ranges sharing an endpoint conflict even if the parts are distinct.
///
/// ```compile_fail,E0080
/// use nitori_hetero::List;
/// use nitori_tlv::{ClaimedValues, TypeField, TypePart, TypeSet};
/// struct Range<const LO: u8, const HI: u8>(u8);
/// impl<const LO: u8, const HI: u8> TypeField for Range<LO, HI> {
///     type Raw = u8;
///     type Error = ();
///     fn to_raw(&self) -> u8 { self.0 }
///     fn try_from_raw(n: u8) -> Result<Self, ()> {
///         (LO..=HI).contains(&n).then_some(Self(n)).ok_or(())
///     }
/// }
/// impl<const LO: u8, const HI: u8> TypePart<u8> for Range<LO, HI> {
///     type Type = Self;
///     const CLAIMED: ClaimedValues<u8> = ClaimedValues::new(&[LO..=HI]);
/// }
/// type Parts = List![Range<1, 3>, Range<3, 5>];
/// const _: ClaimedValues<u8> = Parts::CLAIMED;
/// ```
///
/// Skipping the explicit composition check still rejects duplicates across
/// a segment boundary, even when decoding an unrelated value.
///
/// ```compile_fail,E0080
/// use nitori_hetero::List;
/// use nitori_tlv::{ClaimedValues, TypeField, TypePart, TypeSet};
/// struct Tag<const N: u8>;
/// impl<const N: u8> TypeField for Tag<N> {
///     type Raw = u8;
///     type Error = ();
///     fn to_raw(&self) -> u8 { N }
///     fn try_from_raw(n: u8) -> Result<Self, ()> { (n == N).then_some(Self).ok_or(()) }
/// }
/// impl<const N: u8> TypePart<u8> for Tag<N> {
///     type Type = Self;
///     const CLAIMED: ClaimedValues<u8> = ClaimedValues::new(&[N..=N]);
/// }
/// type Parts = List![Tag<1>, Tag<2>, Tag<3>, Tag<4>, Tag<5>, Tag<6>, Tag<7>, Tag<1>];
/// let _ = <Parts as TypeSet<u8>>::Type::try_from_raw(2);
/// ```
///
/// Encoding a manually constructed sum checks the same invariant.
///
/// ```compile_fail,E0080
/// use nitori_hetero::sum::Sum2;
/// use nitori_tlv::{ClaimedValues, TypeField, TypePart};
/// struct Tag;
/// impl TypeField for Tag {
///     type Raw = u8;
///     type Error = ();
///     fn to_raw(&self) -> u8 { 1 }
///     fn try_from_raw(n: u8) -> Result<Self, ()> { (n == 1).then_some(Self).ok_or(()) }
/// }
/// impl TypePart<u8> for Tag {
///     type Type = Self;
///     const CLAIMED: ClaimedValues<u8> = ClaimedValues::new(&[1..=1]);
/// }
/// let _ = Sum2::<Tag, Tag>::V0(Tag).to_raw();
/// ```
pub trait TypeSet<K: Clone + 'static>: List {
    /// Union of all claims.
    const CLAIMED: ClaimedValues<K>;
    /// Whether distinct parts claim disjoint sets. This query alone permits
    /// inspecting a conflict without triggering the assertion.
    const CLAIMS_VALID: bool;
    /// The canonical `Sum![...]` in list order (`Sum0` when empty).
    /// Nonempty sums implement [`TypeField`] directly. Wrap the sum in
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

// The projected sum no longer carries the list of part markers. Apply the
// same checks to both shapes so dispatch cannot skip the composition check.
trait Claims<K: 'static> {
    const UNION: ClaimedValues<K>;
    const VALID: bool;
}

impl<K: 'static> Claims<K> for List0 {
    const UNION: ClaimedValues<K> = ClaimedValues::NONE;
    const VALID: bool = true;
}

impl<K: 'static> Claims<K> for Sum0 {
    const UNION: ClaimedValues<K> = ClaimedValues::NONE;
    const VALID: bool = true;
}

// The last entry is the union of all subsequent segments. Conflicts
// within that union are checked once by the tail.
const fn disjoint<K: const Ord>(claims: &[&ClaimedValues<K>]) -> bool {
    let mut i = 0;
    while i < claims.len() {
        let mut j = i + 1;
        while j < claims.len() {
            if !claims[i].is_disjoint(claims[j]) {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}

macro_rules! segment_claims {
    (@join $rest:ident;) => { $rest::UNION };
    (@join $rest:ident; $first:ident, $($item:ident,)*) => {
        ClaimedValues::Join(&$first::CLAIMED, &segment_claims!(@join $rest; $($item,)*))
    };
    ($shape:ty; $rest:ident: $full:ident; $($part:ident),+) => {
        impl<K: 'static + const Ord, $($part: TypePart<K>,)+ $rest: $full + Claims<K>>
            Claims<K> for $shape
        {
            const UNION: ClaimedValues<K> = segment_claims!(@join $rest; $($part,)+);
            const VALID: bool = $rest::VALID && disjoint(&[$(&$part::CLAIMED,)+ &$rest::UNION]);
        }
    };
}

macro_rules! parts {
    (empty $list:path, $sum:path) => {};
    (segment $l:ident::list::$list:ident, $s:ident::sum::$sum:ident;
     $rest:ident $tail:ident, $remaining:ident $next:ident;
     $(($item:ident $ty:ident $value:ident $variant:ident $index:literal))+) => {
        segment_claims!($l::list::$list<$($item,)+ $rest>; $rest: FullList; $($item),+);
        segment_claims!($s::sum::$sum<$($ty,)+ $remaining>; $remaining: FullSum; $($ty),+);

        impl<K: Clone + 'static + const Ord, $($item,)+ $rest> TypeSet<K>
            for $l::list::$list<$($item,)+ $rest>
        where
            $($item: TypePart<K, Type: TypePart<K>>,)+
            $rest: FullList + Claims<K> + TypeSet<K, Type: FullSum + Claims<K>>,
        {
            const CLAIMED: ClaimedValues<K> = const {
                assert!(<Self as TypeSet<K>>::CLAIMS_VALID, "overlapping TLV type claims");
                <Self as Claims<K>>::UNION
            };
            const CLAIMS_VALID: bool = <Self as Claims<K>>::VALID;
            type Type = $s::sum::$sum<$($item::Type,)+ $rest::Type>;
        }

        impl<K: Clone + 'static + const Ord, $($ty,)+ $remaining>
            TypeField for $s::sum::$sum<$($ty,)+ $remaining>
        where
            $($ty: TypeField<Raw = K> + TypePart<K>,)+
            $remaining: FullSum + TypeAlternatives<K> + Claims<K>,
        {
            type Raw = K;
            type Error = UnclaimedTypeError<Self::Raw>;

            fn to_raw(&self) -> Self::Raw {
                const { assert!(<Self as Claims<K>>::VALID, "overlapping TLV type claims") };
                match self {
                    $(Self::$variant($value) => $value.to_raw(),)+
                    Self::$next(rest) => rest.raw(),
                }
            }

            fn try_from_raw(raw: Self::Raw) -> Result<Self, Self::Error> {
                const { assert!(<Self as Claims<K>>::VALID, "overlapping TLV type claims") };
                $(if let Ok($value) = $ty::try_from_raw(raw.clone()) {
                    return Ok(Self::$variant($value));
                })+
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

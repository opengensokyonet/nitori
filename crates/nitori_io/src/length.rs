//! Known byte lengths and arithmetic for bounding one length by another.

/// A source that never reaches normal EOF, or a budget with no upper bound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Infinite;

/// A logical byte budget, possibly wider than one memory operation.
///
/// `limit(n)` returns the smaller of this budget and `n`. Deducting
/// more than a finite budget leaves zero. An infinite budget never changes.
pub trait ByteLength: Clone {
    /// Bound a single operation without narrowing the stored budget.
    fn limit(&self, maximum: usize) -> usize;
    /// Spend the bytes accepted in a single operation.
    fn deduct(&mut self, count: usize);
    /// Whether there is nothing left.
    fn is_zero(&self) -> bool {
        self.limit(1) == 0
    }
}

impl ByteLength for Infinite {
    fn limit(&self, maximum: usize) -> usize {
        maximum
    }
    fn deduct(&mut self, _: usize) {}
}

/// The mathematical minimum of two lengths, taking both operands by value.
/// For the built-in unsigned types a finite right operand determines the
/// result type. An infinite right operand preserves the left operand's type.
pub trait Min<Rhs = Self> {
    /// Representation of the smaller value.
    type Output;
    /// Return the smaller length.
    fn min(self, rhs: Rhs) -> Self::Output;
}

macro_rules! finite_min {
    ($lhs:ty; $($rhs:ty),+) => {$(
        impl Min<$rhs> for $lhs {
            type Output = $rhs;
            fn min(self, rhs: $rhs) -> $rhs {
                // For unsigned integers the only failed conversion is a value
                // above the largest possible rhs.
                <$rhs>::try_from(self).map_or(rhs, |lhs| core::cmp::min(lhs, rhs))
            }
        }
    )+};
}
macro_rules! lengths {
    ($($integer:ty),+) => {$(
        impl ByteLength for $integer {
            fn limit(&self, maximum: usize) -> usize { Min::min(*self, maximum) }
            fn deduct(&mut self, count: usize) { *self -= Min::min(count, *self); }
        }
        finite_min!($integer; u8, u16, u32, u64, u128, usize);
        impl Min<Infinite> for $integer {
            type Output = Self;
            fn min(self, _: Infinite) -> Self { self }
        }
        impl Min<$integer> for Infinite {
            type Output = $integer;
            fn min(self, rhs: $integer) -> $integer { rhs }
        }
        impl core::ops::SubAssign<$integer> for Infinite {
            fn sub_assign(&mut self, _: $integer) {}
        }
    )+};
}
lengths!(u8, u16, u32, u64, u128, usize);

impl Min for Infinite {
    type Output = Self;
    fn min(self, _: Self) -> Self {
        self
    }
}

/// The byte length of the encoding of a value, known without waiting.
///
/// The length must match the bytes the value would write in its current
/// state. When the length can be compared to zero (`From<u8> + PartialEq`),
/// [`Direct<T>`](nitori_call::Direct) uses it for both [`AtEnd`](crate::AtEnd)
/// and [`ExactLen`](crate::ExactLen). A source whose length can require a
/// wait or fail reports it through `ExactLen` on its own family.
pub trait KnownLen {
    /// The byte count type, such as `usize` for a byte array or `u64` for a
    /// format whose lengths can exceed `usize` on a 32-bit target.
    type Length;
    /// Return the encoded byte count without consuming the value.
    fn known_len(&self) -> Self::Length;
}

#[cfg(test)]
mod tests {
    use super::{ByteLength, Infinite};

    #[test]
    fn budgets_keep_their_width() {
        let mut wide = usize::MAX as u128 + 1;
        assert_eq!(wide.limit(usize::MAX), usize::MAX);
        wide.deduct(usize::MAX);
        assert_eq!(wide, 1);
        let mut small = u8::MAX;
        assert_eq!(small.limit(512), 255);
        small.deduct(512);
        assert!(small.is_zero());
        let mut unlimited = Infinite;
        unlimited.deduct(usize::MAX);
        assert_eq!(unlimited.limit(42), 42);
    }
}

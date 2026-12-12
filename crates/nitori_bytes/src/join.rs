use alloc::vec::Vec;
use bytes::Bytes;

/// Join byte sequences in order, keeping the same storage type.
///
/// The lifetime belongs to the separator. An implementation that copies it
/// can accept any lifetime. One that stores borrowed segments can require
/// the separator to live as long as those segments.
pub trait Join<'sep>: Sized {
    /// Returns the bytes of `self` followed by those of `others`, with
    /// `separator` between each adjacent pair, including empty sequences.
    /// With no other sequences the result is just `self`.
    fn join(self, separator: &'sep [u8], others: impl IntoIterator<Item = Self>) -> Self;
}

impl Join<'_> for Vec<u8> {
    fn join(mut self, separator: &[u8], others: impl IntoIterator<Item = Self>) -> Self {
        for other in others {
            self.extend_from_slice(separator);
            self.extend_from_slice(&other);
        }
        self
    }
}

impl Join<'_> for Bytes {
    fn join(self, separator: &[u8], others: impl IntoIterator<Item = Self>) -> Self {
        let mut others = others.into_iter();
        let Some(second) = others.next() else {
            return self;
        };
        // Let slice::join size the output before copying any of the bytes.
        let Some(third) = others.next() else {
            return Self::from([self, second].join(separator));
        };
        let parts: Vec<_> = [self, second, third].into_iter().chain(others).collect();
        Self::from(parts.join(separator))
    }
}

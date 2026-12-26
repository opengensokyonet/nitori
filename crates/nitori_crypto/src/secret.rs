use core::fmt;

use snafu::Snafu;
use zeroize::Zeroize;

use crate::ExpandLength;

/// Secret bytes, overwritten with zeros when dropped.
///
/// A `Secret` holds a key exchange's shared secret, an HKDF output, or any
/// other secret of at most [`Secret::CAPACITY`] bytes, inline. It is neither
/// `Clone` nor `Copy`, and `Debug` does not print the bytes.
pub struct Secret {
    bytes: [u8; Secret::CAPACITY],
    len: u8,
}

fn total_len(lengths: impl Iterator<Item = usize>) -> usize {
    // Parts may overlap, so their combined length need not fit in usize.
    lengths.fold(0, usize::saturating_add)
}

impl Secret {
    /// The longest secret a `Secret` holds: the 66-byte shared secret of
    /// ECDH over P-521.
    pub const CAPACITY: usize = 66;

    /// Copy `bytes` into a new secret.
    ///
    /// # Errors
    ///
    /// Fails when `bytes` is longer than [`Secret::CAPACITY`].
    pub fn new(bytes: &[u8]) -> Result<Self, SecretTooLongError> {
        Self::from_parts(&[bytes])
    }

    /// Concatenate `parts` into a new secret.
    ///
    /// # Errors
    ///
    /// Fails when the parts together are longer than [`Secret::CAPACITY`].
    pub fn from_parts(parts: &[&[u8]]) -> Result<Self, SecretTooLongError> {
        let len = total_len(parts.iter().map(|part| part.len()));
        if len > Self::CAPACITY {
            return SecretTooLongSnafu { len }.fail();
        }
        let mut secret = Self {
            bytes: [0; Self::CAPACITY],
            // The check above bounds `len` by `CAPACITY`, which fits in `u8`.
            len: len as u8,
        };
        let mut offset = 0;
        for part in parts {
            secret.bytes[offset..offset + part.len()].copy_from_slice(part);
            offset += part.len();
        }
        Ok(secret)
    }

    /// A secret of `len` zero bytes, to be filled through
    /// [`Secret::as_mut_bytes`].
    #[must_use]
    pub fn zeroed(len: ExpandLength) -> Self {
        Self {
            bytes: [0; Self::CAPACITY],
            len: len.get(),
        }
    }

    /// The secret bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }

    /// The secret bytes, for writing in place; the length does not change.
    #[must_use]
    pub fn as_mut_bytes(&mut self) -> &mut [u8] {
        &mut self.bytes[..usize::from(self.len)]
    }

    /// The number of secret bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    /// Whether the secret has no bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secret")
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

/// The bytes given for a [`Secret`] are longer than [`Secret::CAPACITY`].
#[derive(Debug, Snafu)]
#[snafu(display("secret of {len} bytes exceeds {} bytes", Secret::CAPACITY))]
pub struct SecretTooLongError {
    len: usize,
}

impl SecretTooLongError {
    /// The length that was given, always above [`Secret::CAPACITY`],
    /// capped at [`usize::MAX`] if the sum does not fit.
    #[must_use]
    pub fn requested_len(&self) -> usize {
        self.len
    }
}

#[cfg(test)]
mod tests {
    use super::total_len;

    #[test]
    fn repeated_parts_can_exceed_the_address_space() {
        // Count the lengths without allocating the underlying slices.
        let part = usize::MAX / 2;
        assert_eq!(total_len([part, part, 2].into_iter()), usize::MAX);
        assert_eq!(total_len([part, part].into_iter()), usize::MAX - 1);
    }
}

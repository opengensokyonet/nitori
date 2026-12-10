use crate::{Aead, AeadAlgorithm, AeadKeyLengthMismatchError, Supported};

/// Length in bytes of the ciphertext sample used to derive a QUIC header
/// protection mask (RFC 9001 §5.4.1).
pub const HEADER_PROTECTION_SAMPLE_LEN: usize = 16;

/// Length in bytes of a QUIC header protection mask (RFC 9001 §5.4.1).
pub const HEADER_PROTECTION_MASK_LEN: usize = 5;

/// QUIC packet header protection (RFC 9001 §5.4).
///
/// Every algorithm for which [`Aead::aead_algorithm`] issues a [`Supported`]
/// value can be used here, yielding the header protection cipher chosen for
/// that AEAD by RFC 9001 §5.4: AES-ECB for AES-GCM, and raw ChaCha20 for
/// ChaCha20-Poly1305.
pub trait HeaderProtection: Aead {
    /// A header protection cipher keyed for one algorithm.
    type Cipher: HeaderProtectionCipher;

    /// A header protection cipher of `algorithm` with the bytes `key`.
    ///
    /// # Errors
    ///
    /// Fails when `key` is not [`AeadAlgorithm::key_len`] bytes long.
    fn header_protection_cipher(
        &self,
        algorithm: Supported<Self, AeadAlgorithm>,
        key: &[u8],
    ) -> Result<Self::Cipher, AeadKeyLengthMismatchError>;
}

/// A keyed QUIC header protection cipher that derives 5-byte masks from
/// 16-byte ciphertext samples (RFC 9001 §5.4.1).
pub trait HeaderProtectionCipher {
    /// Derive the header protection mask from `sample`.
    fn mask(&self, sample: &[u8; HEADER_PROTECTION_SAMPLE_LEN])
    -> [u8; HEADER_PROTECTION_MASK_LEN];
}

use nitori_crypto::{
    AeadAlgorithm, AeadKeyLengthMismatchError, HEADER_PROTECTION_MASK_LEN,
    HEADER_PROTECTION_SAMPLE_LEN, HeaderProtection, HeaderProtectionCipher, Supported,
};
use ring::aead::quic;

use crate::RingBackend;

fn header_protection_algorithm(algorithm: AeadAlgorithm) -> &'static quic::Algorithm {
    match algorithm {
        AeadAlgorithm::Aes128Gcm => &quic::AES_128,
        AeadAlgorithm::Aes256Gcm => &quic::AES_256,
        AeadAlgorithm::ChaCha20Poly1305 => &quic::CHACHA20,
    }
}

/// A QUIC header protection cipher of ring.
pub struct RingHeaderProtectionCipher {
    algorithm: AeadAlgorithm,
    key: quic::HeaderProtectionKey,
}

impl core::fmt::Debug for RingHeaderProtectionCipher {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("RingHeaderProtectionCipher")
            .field("algorithm", &self.algorithm)
            .finish_non_exhaustive()
    }
}

impl HeaderProtection for RingBackend {
    type Cipher = RingHeaderProtectionCipher;

    fn header_protection_cipher(
        &self,
        algorithm: Supported<Self, AeadAlgorithm>,
        key: &[u8],
    ) -> Result<Self::Cipher, AeadKeyLengthMismatchError> {
        let algorithm = algorithm.algorithm();
        AeadKeyLengthMismatchError::check(algorithm, key)?;
        // invariant: ring refuses a key only when its length does not match
        // the algorithm's, which was checked above.
        let key = quic::HeaderProtectionKey::new(header_protection_algorithm(algorithm), key)
            .expect("key length was checked");
        Ok(RingHeaderProtectionCipher { algorithm, key })
    }
}

impl HeaderProtectionCipher for RingHeaderProtectionCipher {
    fn mask(
        &self,
        sample: &[u8; HEADER_PROTECTION_SAMPLE_LEN],
    ) -> [u8; HEADER_PROTECTION_MASK_LEN] {
        // invariant: sample is HEADER_PROTECTION_SAMPLE_LEN (16) bytes.
        self.key
            .new_mask(sample)
            .expect("a 16-byte sample is accepted")
    }
}

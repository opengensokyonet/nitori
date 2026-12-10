use aws_lc_rs::aead::quic;
use nitori_crypto::{
    AeadAlgorithm, AeadKeyLengthMismatchError, HEADER_PROTECTION_MASK_LEN,
    HEADER_PROTECTION_SAMPLE_LEN, HeaderProtection, HeaderProtectionCipher, Supported,
};

use crate::AwsLcBackend;

fn header_protection_algorithm(algorithm: AeadAlgorithm) -> &'static quic::Algorithm {
    match algorithm {
        AeadAlgorithm::Aes128Gcm => &quic::AES_128,
        AeadAlgorithm::Aes256Gcm => &quic::AES_256,
        AeadAlgorithm::ChaCha20Poly1305 => &quic::CHACHA20,
    }
}

/// A QUIC header protection cipher of aws-lc-rs.
pub struct AwsLcHeaderProtectionCipher {
    algorithm: AeadAlgorithm,
    key: quic::HeaderProtectionKey,
}

impl core::fmt::Debug for AwsLcHeaderProtectionCipher {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AwsLcHeaderProtectionCipher")
            .field("algorithm", &self.algorithm)
            .finish_non_exhaustive()
    }
}

impl HeaderProtection for AwsLcBackend {
    type Cipher = AwsLcHeaderProtectionCipher;

    fn header_protection_cipher(
        &self,
        algorithm: Supported<Self, AeadAlgorithm>,
        key: &[u8],
    ) -> Result<Self::Cipher, AeadKeyLengthMismatchError> {
        let algorithm = algorithm.algorithm();
        AeadKeyLengthMismatchError::check(algorithm, key)?;
        // invariant: aws-lc-rs refuses a key only when its length does not
        // match the algorithm's, which was checked above.
        let key = quic::HeaderProtectionKey::new(header_protection_algorithm(algorithm), key)
            .expect("key length was checked");
        Ok(AwsLcHeaderProtectionCipher { algorithm, key })
    }
}

impl HeaderProtectionCipher for AwsLcHeaderProtectionCipher {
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

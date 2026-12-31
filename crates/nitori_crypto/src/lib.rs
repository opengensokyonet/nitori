#![cfg_attr(not(test), no_std)]
#![warn(
    clippy::std_instead_of_core,
    clippy::std_instead_of_alloc,
    clippy::alloc_instead_of_core
)]
#![forbid(unsafe_code)]
#![doc = include_str!("../README.md")]

mod aead;
mod hash;
mod header_protection;
mod hkdf;
mod hmac;
mod key_exchange;
mod random;
mod secret;
mod signature;
mod supported;

pub use aead::{
    Aead, AeadAlgorithm, AeadAuthenticationError, AeadInputTooLongError, AeadKey,
    AeadKeyLengthMismatchError, AeadOpenError,
};
pub use hash::{Digest, DigestLengthMismatchError, Hash, HashAlgorithm, RunningHash};
pub use header_protection::{
    HEADER_PROTECTION_MASK_LEN, HEADER_PROTECTION_SAMPLE_LEN, HeaderProtection,
    HeaderProtectionCipher,
};
pub use hkdf::{ExpandLength, ExpandLengthOutOfRangeError, Hkdf};
pub use hmac::{Hmac, TagMismatchError};
pub use key_exchange::{
    CompleteError, DecapsulationFailedError, DecapsulationFailedSnafu, InvalidPeerShareError,
    InvalidPeerShareSnafu, KeyExchange, KeyGenerationFailedError, KeyGenerationFailedSnafu,
    KeyShare, NamedGroup, ServerShareError, StartedExchange,
};
pub use random::{Random, RandomError};
pub use secret::{Secret, SecretTooLongError};
pub use signature::{
    BadSignatureError, SchemeNotForKeyError, SchemeNotForKeySnafu, Signature, SignatureScheme,
    SignatureVerify, SigningKey,
};
pub use supported::{Issuer, Supported};

/// Programs that must not compile.
///
/// A [`Supported`] issued for one type is not accepted for another:
///
/// ```compile_fail,E0308
/// use nitori_crypto::{Issuer, Supported};
///
/// struct First;
/// struct Second;
/// impl Issuer for First {
///     type Token = ();
/// }
/// impl Issuer for Second {
///     type Token = ();
/// }
///
/// let first: Supported<First, u8> = Supported::new((), 0);
/// let _: Supported<Second, u8> = first;
/// ```
///
/// A [`Secret`] cannot be cloned:
///
/// ```compile_fail,E0599
/// let secret = nitori_crypto::Secret::new(&[1]).unwrap();
/// let _ = secret.clone();
/// ```
#[cfg(doctest)]
pub struct CompileFail;

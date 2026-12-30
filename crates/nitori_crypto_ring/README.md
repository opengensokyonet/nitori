# nitori_crypto_ring

The capabilities of `nitori_crypto` implemented with
[ring](https://crates.io/crates/ring) 0.17. It is experimental and builds on
stable Rust.

`RingBackend` is a zero-sized type that implements `Hash`, `Hmac`, `Hkdf`,
`Aead`, `HeaderProtection`, `KeyExchange`, `SignatureVerify` and `Random`:

| Capability | Algorithms |
| --- | --- |
| `Hash`, `Hmac`, `Hkdf` | SHA-256, SHA-384 |
| `Aead`, `HeaderProtection` | AES-128-GCM, AES-256-GCM, ChaCha20-Poly1305 |
| `KeyExchange` | x25519, secp256r1, secp384r1 |
| `SignatureVerify` | ecdsa_secp256r1_sha256, ecdsa_secp384r1_sha384, ed25519, rsa_pss_rsae_sha256/384/512, rsa_pkcs1_sha256/384/512 |
| `Random` | the operating system's generator |

RSA verification accepts moduli of 2048 to 8192 bits. The rsa_pkcs1 schemes
are for signatures in certificates; TLS 1.3 does not use them in handshake
messages. HKDF-Extract is computed as HMAC, so that the pseudorandom key is
a `Secret` like every other output.

`EcdsaSigningKey`, `Ed25519SigningKey` and `RsaSigningKey` are local
private keys built from PKCS#8 documents (and via `from_der`, SEC1 for ECDSA
or PKCS#1 for RSA; other `PrivateKeyDer` variants fail with
`UnsupportedFormat`). They implement `SigningKey`, and their signatures
complete immediately:

- `RsaSigningKey` signs with RSA-PSS only and accepts moduli of 2048 to 4096
  bits with a public exponent of at least 65537 (unlike RSA verification,
  which accepts 2048 to 8192 bits, and unlike `nitori_crypto_aws_lc`, where
  `RsaSigningKey` accepts 2048 to 8192 bits without requiring a public
  exponent of at least 65537).
- `EcdsaSigningKey` supports P-256 and P-384 only. `PrivateKeyDer::Sec1`
  wraps the bytes as an RFC 5915 `ECPrivateKey` inside PKCS#8, so it rejects
  missing optional `publicKey` fields, explicit curve parameters, and PKCS#8
  bytes passed in `Sec1` (unlike `nitori_crypto_aws_lc`, which also supports
  P-521 and accepts missing `publicKey`, explicit curve parameters, and PKCS#8
  bytes in its `Sec1` branch).

```rust
use nitori_crypto::{KeyExchange, NamedGroup, StartedExchange};
use nitori_crypto_ring::RingBackend;

let backend = RingBackend;
let group = backend.named_group(NamedGroup::X25519).unwrap();
let client = KeyExchange::start(&backend, group).unwrap();
let (server_share, server_secret) = backend.server_share(group, client.share().as_bytes()).unwrap();
let client_secret = client.complete(server_share.as_bytes()).unwrap();
assert_eq!(client_secret.as_bytes(), server_secret.as_bytes());
assert!(backend.named_group(NamedGroup::X25519MLKEM768).is_none());
```

## In-place AEAD

```rust
use nitori_crypto::{Aead, AeadAlgorithm, AeadKey};
use nitori_crypto_ring::RingBackend;

let backend = RingBackend;
let alg = backend.aead_algorithm(AeadAlgorithm::Aes128Gcm).unwrap();
let key = backend.aead_key(alg, &[0x42; 16]).unwrap();
let nonce = [7u8; 12];
let aad = b"header";

let mut buf = b"the quick brown fox".to_vec();
let tag = key.seal_in_place(&nonce, aad, &mut buf).unwrap();
assert_ne!(buf, b"the quick brown fox");

key.open_in_place(&nonce, aad, &mut buf, &tag).unwrap();
assert_eq!(buf, b"the quick brown fox");
```

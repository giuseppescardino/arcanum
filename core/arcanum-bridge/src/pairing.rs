//! Pairing v2: a hybrid X25519 + ML-KEM-768 exchange from which both sides
//! derive the long-term key and a 6-digit code the user types in the app.
//! See `docs/superpowers/specs/2026-12-04-pq-bridge-pairing-design.md`.
//!
//! Order of messages: the browser sends its commitment and its ML-KEM
//! encapsulation key; the app answers with its X25519 key and the ML-KEM
//! ciphertext; only then does the browser reveal its X25519 key. Every
//! contribution is fixed before the other side's secret one is known, so a
//! man in the middle cannot search for values that give matching codes.

use hkdf::Hkdf;
use ml_kem::kem::{Decapsulate, Encapsulate, KeyExport};
use ml_kem::{DecapsulationKey768, EncapsulationKey768, Seed, B32};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::BridgeError;

const PAIR_LABEL: &[u8] = b"pm/bridge-pair/v2";
const KEY_INFO: &[u8] = b"pm/bridge-key/v2";
const CODE_INFO: &[u8] = b"pm/bridge-code/v2";
const COMMIT_LABEL: &[u8] = b"pm/bridge-commit/v2";

/// Bytes of randomness the browser adds to its commitment.
pub const COMMIT_NONCE_LEN: usize = 32;
/// ML-KEM-768 encapsulation key length.
pub const KEM_EK_LEN: usize = 1184;
/// ML-KEM-768 ciphertext length.
pub const KEM_CT_LEN: usize = 1088;

/// One side's X25519 key pair for a single pairing attempt.
pub struct EphemeralKey(StaticSecret);

impl EphemeralKey {
    pub fn generate() -> Self {
        Self(StaticSecret::random_from_rng(OsRng))
    }

    /// Fixed scalar: for test vectors, and for the app, which keeps the
    /// scalar between `pair_start` and `pair_reveal`.
    pub fn from_scalar(scalar: [u8; 32]) -> Self {
        Self(StaticSecret::from(scalar))
    }

    pub fn public(&self) -> [u8; 32] {
        PublicKey::from(&self.0).to_bytes()
    }
}

/// The browser's ML-KEM-768 decapsulation key for a single pairing.
pub struct KemKey(DecapsulationKey768);

impl KemKey {
    pub fn generate() -> Self {
        let mut seed = Zeroizing::new([0u8; 64]);
        OsRng.fill_bytes(seed.as_mut());
        Self::from_seed(*seed)
    }

    /// Fixed seed (`d ‖ z`, FIPS 203), for test vectors only.
    pub fn from_seed(seed: [u8; 64]) -> Self {
        Self(DecapsulationKey768::from_seed(Seed::from(seed)))
    }

    /// The encapsulation key sent to the app.
    pub fn encapsulation_key(&self) -> Vec<u8> {
        self.0.encapsulation_key().to_bytes().to_vec()
    }

    pub fn decapsulate(&self, ct: &[u8]) -> Result<Zeroizing<[u8; 32]>, BridgeError> {
        let ss = self
            .0
            .decapsulate_slice(ct)
            .map_err(|_| BridgeError::InvalidKey)?;
        Ok(Zeroizing::new(ss.into()))
    }
}

/// The app's answer to `pair_start`: the ML-KEM ciphertext and the shared
/// secret it carries.
pub struct Encapsulated {
    pub ct: Vec<u8>,
    pub shared: Zeroizing<[u8; 32]>,
}

fn encapsulation_key(ek: &[u8]) -> Result<EncapsulationKey768, BridgeError> {
    let ek = ek.try_into().map_err(|_| BridgeError::InvalidKey)?;
    // Includes the FIPS 203 modulus check.
    EncapsulationKey768::new(ek).map_err(|_| BridgeError::InvalidKey)
}

/// Encapsulates a fresh secret to the browser's key (app side).
pub fn encapsulate(ek: &[u8]) -> Result<Encapsulated, BridgeError> {
    let (ct, shared) = encapsulation_key(ek)?.encapsulate();
    Ok(Encapsulated {
        ct: ct.to_vec(),
        shared: Zeroizing::new(shared.into()),
    })
}

/// Encapsulation with fixed randomness, for test vectors only.
pub fn encapsulate_with(ek: &[u8], m: [u8; 32]) -> Result<Encapsulated, BridgeError> {
    let (ct, shared) = encapsulation_key(ek)?.encapsulate_deterministic(&B32::from(m));
    Ok(Encapsulated {
        ct: ct.to_vec(),
        shared: Zeroizing::new(shared.into()),
    })
}

/// The browser's commitment, sent in `pair_start` before it sees the app's
/// key: `SHA-256(label ‖ ext_pub ‖ ek ‖ nonce)`.
pub fn commitment(ext_pub: &[u8], ek: &[u8], nonce: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(COMMIT_LABEL)
        .chain_update(ext_pub)
        .chain_update(ek)
        .chain_update(nonce)
        .finalize()
        .into()
}

/// Checks a revealed key and nonce against the earlier commitment.
pub fn verify_commitment(
    commit: &[u8],
    ext_pub: &[u8],
    ek: &[u8],
    nonce: &[u8],
) -> Result<(), BridgeError> {
    if nonce.len() != COMMIT_NONCE_LEN || commit != commitment(ext_pub, ek, nonce) {
        return Err(BridgeError::BadCommitment);
    }
    Ok(())
}

/// The public values of a pairing, in the order both sides hash them.
pub struct Transcript<'a> {
    pub ext_pub: &'a [u8],
    pub app_pub: &'a [u8],
    pub ek: &'a [u8],
    pub ct: &'a [u8],
}

/// Result of a pairing: the shared key and the verification code.
pub struct Paired {
    pub key: Zeroizing<[u8; 32]>,
    pub code: String,
}

/// Derives the key and code from this side's X25519 key, the other side's
/// X25519 public key and the ML-KEM shared secret.
pub fn derive(
    own: &EphemeralKey,
    peer: &[u8],
    kem_shared: &[u8; 32],
    t: &Transcript<'_>,
) -> Result<Paired, BridgeError> {
    let peer: [u8; 32] = peer.try_into().map_err(|_| BridgeError::InvalidKey)?;
    if t.ext_pub.len() != 32
        || t.app_pub.len() != 32
        || t.ek.len() != KEM_EK_LEN
        || t.ct.len() != KEM_CT_LEN
    {
        return Err(BridgeError::InvalidKey);
    }
    let shared = own.0.diffie_hellman(&PublicKey::from(peer));
    if !shared.was_contributory() {
        return Err(BridgeError::InvalidKey);
    }
    let th = Sha256::new()
        .chain_update(PAIR_LABEL)
        .chain_update(t.ext_pub)
        .chain_update(t.app_pub)
        .chain_update(t.ek)
        .chain_update(t.ct)
        .finalize();
    let mut ikm = Zeroizing::new([0u8; 64]);
    ikm[..32].copy_from_slice(shared.as_bytes());
    ikm[32..].copy_from_slice(kem_shared);
    let hk = Hkdf::<Sha256>::new(Some(&th), ikm.as_ref());
    let mut key = Zeroizing::new([0u8; 32]);
    let mut code = [0u8; 4];
    hk.expand(KEY_INFO, key.as_mut())
        .and_then(|()| hk.expand(CODE_INFO, &mut code))
        .map_err(|_| BridgeError::InvalidKey)?;
    let code = format!("{:06}", u32::from_be_bytes(code) % 1_000_000);
    Ok(Paired { key, code })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BridgeError;

    /// One honest pairing; returns (browser side, app side).
    fn pair(ext: &EphemeralKey, kem: &KemKey, app: &EphemeralKey) -> (Paired, Paired) {
        let (e, a, ek) = (ext.public(), app.public(), kem.encapsulation_key());
        let enc = encapsulate(&ek).unwrap();
        let t = Transcript {
            ext_pub: &e,
            app_pub: &a,
            ek: &ek,
            ct: &enc.ct,
        };
        let on_app = derive(app, &e, &enc.shared, &t).unwrap();
        let ss = kem.decapsulate(&enc.ct).unwrap();
        let on_ext = derive(ext, &a, &ss, &t).unwrap();
        (on_ext, on_app)
    }

    #[test]
    fn both_sides_derive_same_key_and_code() {
        let (x, y) = pair(
            &EphemeralKey::generate(),
            &KemKey::generate(),
            &EphemeralKey::generate(),
        );
        assert_eq!(*x.key, *y.key);
        assert_eq!(x.code, y.code);
        assert_eq!(x.code.len(), 6);
        assert!(x.code.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn sizes_match_ml_kem_768() {
        let ek = KemKey::generate().encapsulation_key();
        assert_eq!(ek.len(), KEM_EK_LEN);
        assert_eq!(encapsulate(&ek).unwrap().ct.len(), KEM_CT_LEN);
    }

    #[test]
    fn mitm_changes_code() {
        let (ext, kem, app) = (
            EphemeralKey::generate(),
            KemKey::generate(),
            EphemeralKey::generate(),
        );
        let (mallory, mallory_kem) = (EphemeralKey::generate(), KemKey::generate());
        let (on_ext, _) = pair(&ext, &kem, &mallory);
        let (_, on_app) = pair(&mallory, &mallory_kem, &app);
        assert_ne!(*on_ext.key, *on_app.key);
        assert_ne!(on_ext.code, on_app.code);
    }

    /// The key depends on the ML-KEM secret too, not only on X25519.
    #[test]
    fn different_kem_secret_changes_key() {
        let (ext, app, kem) = (
            EphemeralKey::generate(),
            EphemeralKey::generate(),
            KemKey::generate(),
        );
        let (e, a, ek) = (ext.public(), app.public(), kem.encapsulation_key());
        let enc = encapsulate(&ek).unwrap();
        let t = Transcript {
            ext_pub: &e,
            app_pub: &a,
            ek: &ek,
            ct: &enc.ct,
        };
        let good = derive(&ext, &a, &enc.shared, &t).unwrap();
        let bad = derive(&ext, &a, &[0u8; 32], &t).unwrap();
        assert_ne!(*good.key, *bad.key);
    }

    /// Swapping the ciphertext in the transcript changes the result even
    /// with the same shared secrets.
    #[test]
    fn transcript_binds_ciphertext() {
        let (ext, app, kem) = (
            EphemeralKey::generate(),
            EphemeralKey::generate(),
            KemKey::generate(),
        );
        let (e, a, ek) = (ext.public(), app.public(), kem.encapsulation_key());
        let enc = encapsulate(&ek).unwrap();
        let other = encapsulate(&ek).unwrap();
        let t = |ct| Transcript {
            ext_pub: &e,
            app_pub: &a,
            ek: &ek,
            ct,
        };
        let x = derive(&ext, &a, &enc.shared, &t(&enc.ct)).unwrap();
        let y = derive(&ext, &a, &enc.shared, &t(&other.ct)).unwrap();
        assert_ne!(*x.key, *y.key);
    }

    #[test]
    fn invalid_encapsulation_keys_rejected() {
        let mut ek = KemKey::generate().encapsulation_key();
        assert_eq!(encapsulate(&ek[..100]).err(), Some(BridgeError::InvalidKey));
        // FIPS 203 modulus check: 12-bit coefficient 0xFFF >= q = 3329.
        ek[0] = 0xff;
        ek[1] |= 0x0f;
        assert_eq!(encapsulate(&ek).err(), Some(BridgeError::InvalidKey));
    }

    #[test]
    fn wrong_length_ciphertext_rejected() {
        let kem = KemKey::generate();
        assert_eq!(
            kem.decapsulate(&[0u8; 100]).err(),
            Some(BridgeError::InvalidKey)
        );
    }

    #[test]
    fn low_order_peer_rejected() {
        let (app, kem) = (EphemeralKey::generate(), KemKey::generate());
        let ek = kem.encapsulation_key();
        let enc = encapsulate(&ek).unwrap();
        let (zero, a) = ([0u8; 32], app.public());
        let t = Transcript {
            ext_pub: &zero,
            app_pub: &a,
            ek: &ek,
            ct: &enc.ct,
        };
        let r = derive(&app, &zero, &enc.shared, &t);
        assert_eq!(r.err(), Some(BridgeError::InvalidKey));
    }

    #[test]
    fn wrong_length_inputs_rejected() {
        let (app, kem) = (EphemeralKey::generate(), KemKey::generate());
        let ek = kem.encapsulation_key();
        let enc = encapsulate(&ek).unwrap();
        let (short, a) = ([9u8; 31], app.public());
        let t = Transcript {
            ext_pub: &short,
            app_pub: &a,
            ek: &ek,
            ct: &enc.ct,
        };
        assert_eq!(
            derive(&app, &short, &enc.shared, &t).err(),
            Some(BridgeError::InvalidKey)
        );
        let e = EphemeralKey::generate().public();
        let t = Transcript {
            ext_pub: &e,
            app_pub: &a,
            ek: &ek[..1000],
            ct: &enc.ct,
        };
        assert_eq!(
            derive(&app, &e, &enc.shared, &t).err(),
            Some(BridgeError::InvalidKey)
        );
    }

    #[test]
    fn commitment_binds_key_ek_and_nonce() {
        let c = commitment(&[1; 32], &[5; 8], &[2; 32]);
        assert_eq!(c, commitment(&[1; 32], &[5; 8], &[2; 32]));
        assert_ne!(c, commitment(&[9; 32], &[5; 8], &[2; 32]));
        assert_ne!(c, commitment(&[1; 32], &[6; 8], &[2; 32]));
        assert_ne!(c, commitment(&[1; 32], &[5; 8], &[9; 32]));
    }

    #[test]
    fn verify_commitment_rejects_another_key() {
        let c = commitment(&[1; 32], &[5; 8], &[2; 32]);
        assert_eq!(verify_commitment(&c, &[1; 32], &[5; 8], &[2; 32]), Ok(()));
        assert_eq!(
            verify_commitment(&c, &[7; 32], &[5; 8], &[2; 32]),
            Err(BridgeError::BadCommitment)
        );
        assert_eq!(
            verify_commitment(&c, &[1; 32], &[7; 8], &[2; 32]),
            Err(BridgeError::BadCommitment)
        );
        assert_eq!(
            verify_commitment(&c[..31], &[1; 32], &[5; 8], &[2; 32]),
            Err(BridgeError::BadCommitment)
        );
    }

    #[test]
    fn short_nonce_rejected() {
        let c = commitment(&[1; 32], &[5; 8], &[2; 15]);
        assert_eq!(
            verify_commitment(&c, &[1; 32], &[5; 8], &[2; 15]),
            Err(BridgeError::BadCommitment)
        );
    }

    #[test]
    fn fixed_inputs_are_deterministic() {
        let ext = EphemeralKey::from_scalar([1; 32]);
        let app = EphemeralKey::from_scalar([2; 32]);
        let ek = KemKey::from_seed([3; 64]).encapsulation_key();
        assert_eq!(ek, KemKey::from_seed([3; 64]).encapsulation_key());
        let a = encapsulate_with(&ek, [4; 32]).unwrap();
        let b = encapsulate_with(&ek, [4; 32]).unwrap();
        assert_eq!(a.ct, b.ct);
        let (e, p) = (ext.public(), app.public());
        let t = Transcript {
            ext_pub: &e,
            app_pub: &p,
            ek: &ek,
            ct: &a.ct,
        };
        let x = derive(&ext, &p, &a.shared, &t).unwrap();
        let y = derive(&ext, &p, &b.shared, &t).unwrap();
        assert_eq!(x.code, y.code);
    }
}

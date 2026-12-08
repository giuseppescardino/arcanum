//! Browser extension bridge: pairing and message envelope for the app's
//! loopback server. Keys cross the boundary as bytes; the Dart side keeps
//! them in the system keychain.

use arcanum_bridge::{
    derive, encapsulate, open, seal, verify_commitment, BridgeError, Direction, EphemeralKey,
    Transcript,
};
use flutter_rust_bridge::frb;

use super::vault::{VaultFailure, VaultFailureCode};

/// The app's side of one pairing (hybrid X25519 + ML-KEM-768), held by
/// Dart only until the browser reveals its key (at most the 120 s pairing
/// window).
#[derive(Debug, Clone)]
pub struct BridgeAppKey {
    /// X25519 public key, sent in the `pair_start` answer.
    pub app_pub: Vec<u8>,
    /// ML-KEM-768 ciphertext to the browser's key, sent with `app_pub`.
    pub ct: Vec<u8>,
    /// X25519 scalar ‖ ML-KEM shared secret (64 bytes).
    pub secret: Vec<u8>,
}

/// Result of a pairing.
#[derive(Debug, Clone)]
pub struct BridgePairing {
    pub key: Vec<u8>,
    /// 6-digit code the user types in the app from the browser.
    pub code: String,
}

fn invalid(e: BridgeError) -> VaultFailure {
    VaultFailure {
        code: VaultFailureCode::InvalidInput,
        message: e.to_string(),
    }
}

fn key32(key: &[u8]) -> Result<[u8; 32], VaultFailure> {
    key.try_into().map_err(|_| invalid(BridgeError::InvalidKey))
}

/// Answers a browser's `pair_start` (its commitment and ML-KEM key `ek`)
/// with a fresh X25519 key pair and an ML-KEM ciphertext to `ek`. Both are
/// fixed before the browser reveals its X25519 key.
#[frb(sync)]
pub fn bridge_pair_begin(ek: Vec<u8>) -> Result<BridgeAppKey, VaultFailure> {
    let enc = encapsulate(&ek).map_err(invalid)?;
    let mut secret = zeroize::Zeroizing::new(vec![0u8; 64]);
    rand_core::RngCore::fill_bytes(&mut rand_core::OsRng, &mut secret[..32]);
    secret[32..].copy_from_slice(enc.shared.as_ref());
    let app = EphemeralKey::from_scalar(key32(&secret[..32])?);
    Ok(BridgeAppKey {
        app_pub: app.public().to_vec(),
        ct: enc.ct,
        secret: secret.to_vec(),
    })
}

/// Checks the browser's revealed key against its commitment, then derives
/// the message key and the verification code.
#[frb(sync)]
pub fn bridge_pair_finish(
    secret: Vec<u8>,
    ct: Vec<u8>,
    ek: Vec<u8>,
    ext_pub: Vec<u8>,
    nonce: Vec<u8>,
    commit: Vec<u8>,
) -> Result<BridgePairing, VaultFailure> {
    let secret = zeroize::Zeroizing::new(secret);
    if secret.len() != 64 {
        return Err(invalid(BridgeError::InvalidKey));
    }
    verify_commitment(&commit, &ext_pub, &ek, &nonce).map_err(invalid)?;
    let app = EphemeralKey::from_scalar(key32(&secret[..32])?);
    let kem_shared = zeroize::Zeroizing::new(key32(&secret[32..])?);
    let app_pub = app.public();
    let t = Transcript {
        ext_pub: &ext_pub,
        app_pub: &app_pub,
        ek: &ek,
        ct: &ct,
    };
    let paired = derive(&app, &ext_pub, &kem_shared, &t).map_err(invalid)?;
    Ok(BridgePairing {
        key: paired.key.to_vec(),
        code: paired.code,
    })
}

/// Decrypts a request from the browser identified by `client`.
#[frb(sync)]
pub fn bridge_open_request(
    key: Vec<u8>,
    client: String,
    ciphertext: String,
) -> Result<String, VaultFailure> {
    let key = zeroize::Zeroizing::new(key32(&key)?);
    let plain = open(&key, &client, Direction::Request, &ciphertext).map_err(invalid)?;
    String::from_utf8(plain).map_err(|_| invalid(BridgeError::Decrypt))
}

/// Encrypts a response for the browser identified by `client`.
#[frb(sync)]
pub fn bridge_seal_response(
    key: Vec<u8>,
    client: String,
    plaintext: String,
) -> Result<String, VaultFailure> {
    let key = zeroize::Zeroizing::new(key32(&key)?);
    Ok(seal(
        &key,
        &client,
        Direction::Response,
        plaintext.as_bytes(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcanum_bridge::{commitment, derive, seal, Direction, EphemeralKey, KemKey, Transcript};

    /// The browser's side: X25519 key, ML-KEM key, nonce and commitment.
    struct Browser {
        x: EphemeralKey,
        kem: KemKey,
        ek: Vec<u8>,
        nonce: [u8; 32],
        commit: Vec<u8>,
    }

    fn browser() -> Browser {
        let (x, kem) = (EphemeralKey::generate(), KemKey::generate());
        let ek = kem.encapsulation_key();
        let nonce = [4u8; 32];
        let commit = commitment(&x.public(), &ek, &nonce).to_vec();
        Browser {
            x,
            kem,
            ek,
            nonce,
            commit,
        }
    }

    #[test]
    fn begin_finish_match_extension_side_and_roundtrip() {
        let b = browser();
        let ext_pub = b.x.public();
        let app = bridge_pair_begin(b.ek.clone()).unwrap();
        let paired = bridge_pair_finish(
            app.secret.clone(),
            app.ct.clone(),
            b.ek.clone(),
            ext_pub.to_vec(),
            b.nonce.to_vec(),
            b.commit.clone(),
        )
        .unwrap();

        let ss = b.kem.decapsulate(&app.ct).unwrap();
        let t = Transcript {
            ext_pub: &ext_pub,
            app_pub: &app.app_pub,
            ek: &b.ek,
            ct: &app.ct,
        };
        let on_ext = derive(&b.x, &app.app_pub, &ss, &t).unwrap();
        assert_eq!(on_ext.code, paired.code);
        assert_eq!(on_ext.key.to_vec(), paired.key);

        let req = seal(&on_ext.key, "c", Direction::Request, b"{\"a\":1}");
        let plain = bridge_open_request(paired.key.clone(), "c".into(), req).unwrap();
        assert_eq!(plain, "{\"a\":1}");
        let res = bridge_seal_response(paired.key.clone(), "c".into(), "ok".into()).unwrap();
        let back = arcanum_bridge::open(&on_ext.key, "c", Direction::Response, &res).unwrap();
        assert_eq!(back, b"ok");
    }

    #[test]
    fn finish_rejects_a_key_other_than_the_committed_one() {
        let b = browser();
        let app = bridge_pair_begin(b.ek.clone()).unwrap();
        let other = EphemeralKey::generate().public().to_vec();
        let e = bridge_pair_finish(app.secret, app.ct, b.ek, other, b.nonce.to_vec(), b.commit)
            .err()
            .unwrap();
        assert_eq!(e.code, VaultFailureCode::InvalidInput);
    }

    #[test]
    fn finish_rejects_an_ek_other_than_the_committed_one() {
        let b = browser();
        let app = bridge_pair_begin(b.ek.clone()).unwrap();
        let other_ek = KemKey::generate().encapsulation_key();
        let e = bridge_pair_finish(
            app.secret,
            app.ct,
            other_ek,
            b.x.public().to_vec(),
            b.nonce.to_vec(),
            b.commit,
        )
        .err()
        .unwrap();
        assert_eq!(e.code, VaultFailureCode::InvalidInput);
    }

    #[test]
    fn bad_inputs_are_invalid_input() {
        let e = bridge_pair_begin(vec![0; 100]).err().unwrap();
        assert_eq!(e.code, VaultFailureCode::InvalidInput);
        let e = bridge_pair_finish(
            vec![1; 63],
            vec![0; 1088],
            vec![0; 1184],
            vec![0; 32],
            vec![0; 32],
            vec![0; 32],
        )
        .err()
        .unwrap();
        assert_eq!(e.code, VaultFailureCode::InvalidInput);
        let e = bridge_open_request(vec![1; 31], "c".into(), "x".into())
            .err()
            .unwrap();
        assert_eq!(e.code, VaultFailureCode::InvalidInput);
        let e = bridge_open_request(vec![1; 32], "c".into(), "AAAA".into())
            .err()
            .unwrap();
        assert_eq!(e.code, VaultFailureCode::InvalidInput);
    }
}

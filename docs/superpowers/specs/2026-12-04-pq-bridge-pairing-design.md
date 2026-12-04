# Browser bridge pairing v2: hybrid X25519 + ML-KEM-768

Date: 2026-12-04 · Replaces the v1 pairing of [2026-11-11-browser-extension-design.md](2026-11-11-browser-extension-design.md). Message encryption (AES-256-GCM envelopes, `pm/bridge-req/v1`, `pm/bridge-res/v1`) is unchanged.

## Why

v1 derives the long-term per-browser key from one ephemeral X25519 exchange. Someone who records the loopback traffic of a pairing (root on the device) could later recover that key with a quantum computer and decrypt every request that browser makes. v2 adds ML-KEM-768 (FIPS 203): the key stays secret unless **both** X25519 and ML-KEM are broken.

There is no production deployment yet, so v1 is removed rather than kept for compatibility. Browsers already paired keep working (the envelope is unchanged); a new pairing needs the new app and extension together.

## Messages

| Step | Browser → app | App → browser |
|---|---|---|
| 1 `pair_start` | `name`, `commit`, `ek` (ML-KEM-768 encapsulation key, 1184 B) | `pairing`, `pub` (app X25519, 32 B), `ct` (ML-KEM ciphertext to `ek`, 1088 B) |
| 2 `pair_reveal` | `pairing`, `pub` (browser X25519, 32 B), `nonce` (32 B) | `{}` |
| 3 `pair_status` | `pairing` | `state`, `client` (unchanged) |

Binary fields are standard base64, as in v1. The app's 64 KiB request limit is unaffected (~1.7 KB).

- `commit = SHA-256("pm/bridge-commit/v2" ‖ ext_pub ‖ ek ‖ nonce)`.
- The app rejects an `ek` that fails the FIPS 203 encapsulation key check, and a revealed `pub`/`nonce` that does not match `commit` (the pairing is then rejected, as in v1).

## Derivation (both sides)

```
ss_x   = X25519(own secret, peer pub)                  (must be contributory)
ss_kem = ML-KEM-768.Encaps(ek) on the app / Decaps(dk, ct) in the browser
th     = SHA-256("pm/bridge-pair/v2" ‖ ext_pub ‖ app_pub ‖ ek ‖ ct)
key    = HKDF-SHA256(salt = th, IKM = ss_x ‖ ss_kem, info = "pm/bridge-key/v2", 32 B)
code   = HKDF-SHA256(same, info = "pm/bridge-code/v2", 4 B) as u32 big-endian mod 10⁶, 6 digits
```

The transcript hash binds both public keys, `ek` and `ct`, so neither secret can be swapped without changing key and code (the combiner follows the same idea as X-Wing: both shared secrets in the IKM, the KEM's public values in the context).

## Why the ciphertext is sent in step 1

v1's protection against a man in the middle is that every value a party contributes is fixed before it sees the other side's secret contribution: the browser commits, the app answers, the browser reveals. A KEM ciphertext is the app's contribution, so it must also be fixed **before** the reveal. If the app sent `ct` only after `pair_reveal`, a man in the middle would know everything on the browser's side and could try about 10⁶ encapsulations until the browser's code matched the app's. Sending `ek` in clear in step 1 is fine: it is public by design, and the browser's hidden X25519 key and nonce still make its side of the code unpredictable. The probability that a man in the middle gets matching codes stays 10⁻⁶ per attempt, with three attempts per pairing as in v1.

## Implementations

- **Rust** (`core/arcanum-bridge`): `ml-kem` 0.3 (RustCrypto, FIPS 203 input checks). Raises the core MSRV to 1.87.
- **Protocol number:** `hello` answers `protocol: 2`.
- **Extension:** `@noble/post-quantum` 0.7.1 `ml_kem768`, vendored as a classic script (`extension/src/lib/ml-kem768.js`, inside `lib/` so the Safari project, which references that folder, picks it up) by `extension/scripts/vendor-mlkem.sh` (npm signatures and SLSA provenance checked with `npm audit signatures`). X25519, SHA-256 and HKDF stay on WebCrypto.
- **App (Dart):** keeps `ek` and the app's secrets (X25519 secret and `ss_kem`) only between `pair_start` and `pair_reveal`, within the 120 s window.
- **Vectors:** `core/arcanum-bridge/tests/vectors.rs` writes `extension/test/vectors.json` with fixed X25519 scalars, a fixed ML-KEM seed and fixed encapsulation randomness; the extension test reproduces commit, key and code from them.

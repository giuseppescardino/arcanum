import 'dart:typed_data';

import '../src/rust/api/bridge.dart' as rust;

export '../src/rust/api/bridge.dart' show BridgeAppKey, BridgePairing;

/// Pairing and envelope crypto for the browser bridge. Implemented in
/// Rust (`arcanum-bridge`); swappable so server tests run without the
/// native library. Failures throw `VaultFailure`.
abstract class BridgeCrypto {
  /// Answers the browser's commitment and ML-KEM-768 key [ek] with a fresh
  /// X25519 key pair and an ML-KEM ciphertext to [ek]. Throws on an
  /// invalid [ek].
  rust.BridgeAppKey pairBegin(Uint8List ek);

  /// Checks [extPub]/[ek]/[nonce] against [commit] and derives key and code.
  rust.BridgePairing pairFinish(
    rust.BridgeAppKey appKey,
    Uint8List ek,
    Uint8List extPub,
    Uint8List nonce,
    Uint8List commit,
  );

  String openRequest(Uint8List key, String client, String ciphertext);
  String sealResponse(Uint8List key, String client, String plaintext);
}

class RustBridgeCrypto implements BridgeCrypto {
  const RustBridgeCrypto();

  @override
  rust.BridgeAppKey pairBegin(Uint8List ek) => rust.bridgePairBegin(ek: ek);

  @override
  rust.BridgePairing pairFinish(
    rust.BridgeAppKey appKey,
    Uint8List ek,
    Uint8List extPub,
    Uint8List nonce,
    Uint8List commit,
  ) => rust.bridgePairFinish(
    secret: appKey.secret,
    ct: appKey.ct,
    ek: ek,
    extPub: extPub,
    nonce: nonce,
    commit: commit,
  );

  @override
  String openRequest(Uint8List key, String client, String ciphertext) =>
      rust.bridgeOpenRequest(key: key, client: client, ciphertext: ciphertext);

  @override
  String sealResponse(Uint8List key, String client, String plaintext) =>
      rust.bridgeSealResponse(key: key, client: client, plaintext: plaintext);
}

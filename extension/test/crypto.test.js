import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import Arcanum from './load.js';

const { commitment, derive, generateKeyPair, generateKemKeyPair, importKey, kemDecapsulate, keyPairFromScalar, mlKem768, open, seal, fromHex } = Arcanum;
const hex = (b) => Buffer.from(b).toString('hex');

const v = JSON.parse(readFileSync(new URL('./vectors.json', import.meta.url)));

const transcript = () => ({ extPub: fromHex(v.ext_pub), appPub: fromHex(v.app_pub), ek: fromHex(v.kem_ek), ct: fromHex(v.kem_ct) });

test('reproduces the Rust ML-KEM-768 vectors (keygen, encapsulate, decapsulate)', () => {
  const kem = generateKemKeyPair(fromHex(v.kem_seed));
  assert.equal(hex(kem.ek), v.kem_ek);
  const enc = mlKem768.encapsulate(fromHex(v.kem_ek), fromHex(v.kem_m));
  assert.equal(hex(enc.cipherText), v.kem_ct);
  assert.equal(hex(enc.sharedSecret), v.kem_shared);
  assert.equal(hex(kemDecapsulate(fromHex(v.kem_ct), kem.dk)), v.kem_shared);
});

test('reproduces the Rust pairing vectors on both sides', async () => {
  const ext = await keyPairFromScalar(fromHex(v.ext_scalar));
  const app = await keyPairFromScalar(fromHex(v.app_scalar));
  assert.equal(hex(ext.publicRaw), v.ext_pub);
  const shared = fromHex(v.kem_shared);
  const onExt = await derive(ext.privateKey, fromHex(v.app_pub), shared, transcript());
  const onApp = await derive(app.privateKey, fromHex(v.ext_pub), shared, transcript());
  for (const r of [onExt, onApp]) {
    assert.equal(hex(r.keyRaw), v.key);
    assert.equal(r.code, v.code);
  }
});

test('the key depends on the ML-KEM secret and the ciphertext', async () => {
  const ext = await keyPairFromScalar(fromHex(v.ext_scalar));
  const wrongSecret = await derive(ext.privateKey, fromHex(v.app_pub), new Uint8Array(32), transcript());
  assert.notEqual(hex(wrongSecret.keyRaw), v.key);
  const ct = fromHex(v.kem_ct);
  ct[0] ^= 1;
  const wrongCt = await derive(ext.privateKey, fromHex(v.app_pub), fromHex(v.kem_shared), { ...transcript(), ct });
  assert.notEqual(hex(wrongCt.keyRaw), v.key);
});

test('malformed pairing inputs are rejected', async () => {
  const ext = await keyPairFromScalar(fromHex(v.ext_scalar));
  await assert.rejects(derive(ext.privateKey, fromHex(v.app_pub), fromHex(v.kem_shared), { ...transcript(), ek: new Uint8Array(10) }));
  assert.throws(() => kemDecapsulate(new Uint8Array(100), generateKemKeyPair().dk));
});

test('reproduces the Rust request ciphertext and opens the response', async () => {
  const key = await importKey(fromHex(v.key));
  const ct = await seal(key, v.client, 'req', v.plaintext, fromHex(v.nonce));
  assert.equal(ct, v.request_ct);
  assert.equal(await open(key, v.client, 'res', v.response_ct), v.plaintext);
});

test('reproduces the Rust commitment', async () => {
  const c = await commitment(fromHex(v.ext_pub), fromHex(v.kem_ek), fromHex(v.commit_nonce));
  assert.equal(Buffer.from(c).toString('hex'), v.commit);
});

test('wrong direction is rejected', async () => {
  const key = await importKey(fromHex(v.key));
  await assert.rejects(open(key, v.client, 'req', v.response_ct));
});

test('fresh key pairs agree with each other', async () => {
  const a = await generateKeyPair();
  const b = await generateKeyPair();
  assert.equal(a.publicRaw.length, 32);
  const kem = generateKemKeyPair();
  const { cipherText: ct, sharedSecret } = mlKem768.encapsulate(kem.ek);
  const t = { extPub: a.publicRaw, appPub: b.publicRaw, ek: kem.ek, ct };
  const x = await derive(a.privateKey, b.publicRaw, kemDecapsulate(ct, kem.dk), t);
  const y = await derive(b.privateKey, a.publicRaw, sharedSecret, t);
  assert.equal(x.code, y.code);
  assert.deepEqual(x.keyRaw, y.keyRaw);
  assert.match(x.code, /^\d{6}$/);
});

test('random nonces differ', async () => {
  const key = await importKey(new Uint8Array(32));
  assert.notEqual(await seal(key, 'c', 'req', 'x'), await seal(key, 'c', 'req', 'x'));
});

# Piano di migrazione post-quantum

Data: 2026-12-03 · Stato: Fasi 0–3 completate. Fase 1 su `feat/pq-hybrid-tls`, Fase 2 su `feat/pq-age-backups`, Fase 3 su `feat/pq-bridge-pairing` (ognuno parte dal precedente). Resta la Fase 4 (OPAQUE, solo monitoraggio).

## Risultati Fase 3 (2026-12-04)

- **Protocollo:** pairing v2 ibrido X25519 + ML-KEM-768, spec in `docs/superpowers/specs/2026-12-04-pq-bridge-pairing-design.md`. Rispetto alla bozza di questo piano, il ciphertext ML-KEM viene inviato dall'app **nella risposta a `pair_start`**, insieme alla sua chiave X25519, e non dopo il reveal. Se arrivasse dopo, un man in the middle potrebbe scegliere il ciphertext per ultimo e provarne ~10⁶ fino a far coincidere i codici, annullando il commit. Commit: `SHA-256("pm/bridge-commit/v2" ‖ ext_pub ‖ ek ‖ nonce)`. Trascrizione: `ext_pub ‖ app_pub ‖ ek ‖ ct`. IKM: `ss_x25519 ‖ ss_mlkem`.
- **v1 rimosso** senza periodo di transizione (nessuna produzione). I browser già collegati continuano a funzionare perché la cifratura dei messaggi non cambia, ma restano con una chiave v1 finché non vengono ricollegati. `hello` risponde `protocol: 2`.
- **Rust:** `ml-kem` 0.3.4 (controllo FIPS 203 della chiave di incapsulamento); MSRV del core 1.80 → 1.87. API FFI: `bridge_pair_begin(ek)` → `{app_pub, ct, secret}`, `bridge_pair_finish(secret, ct, ek, ext_pub, nonce, commit)`; binding Dart rigenerati con flutter_rust_bridge 2.13.0.
- **Estensione:** `src/lib/ml-kem768.js` (43 KB) generato da `scripts/vendor-mlkem.sh` con `@noble/post-quantum` 0.7.1 ed esbuild 0.28.2 a versioni fissate, `--ignore-scripts`, `npm audit signatures` (6 firme e 6 attestazioni verificate). Il file standalone ufficiale esiste solo fino alla 0.5.1, quindi non è stato usato. X25519, SHA-256 e HKDF restano su WebCrypto.
- **Test:** 25 test unitari del bridge, tra cui il rifiuto di una chiave che fallisce il controllo di modulo; FFI (commit con `ek` diverso rifiutato); vettori condivisi Rust → JS: l'estensione riproduce byte per byte keygen/encapsulate/decapsulate ML-KEM, commit, chiave e codice di entrambi i lati, quindi noble e RustCrypto sono interoperabili. Server Dart (`ct` nella risposta, `ek` mancante o non valido rifiutato); client dell'estensione (ciphertext non valido: pairing interrotto prima del reveal). `cargo deny` ok, `flutter analyze` pulito, 227 test Flutter e 66 test dell'estensione passati.
- **Non provato:** un pairing reale tra l'app desktop in esecuzione e l'estensione caricata in Chrome/Safari. L'interoperabilità è coperta dai vettori e dai test FFI, ma non da un giro manuale nel browser.

## Risultati Fase 2 (2026-12-04)

- **Immagine di backup:** `age` v1.3.2 è compilato in uno stage `golang:1.25.14-trixie` con `go install filippo.io/age/cmd/...@v1.3.2` (`CGO_ENABLED=0`, `GOTOOLCHAIN=local`). Il modulo è verificato contro sum.golang.org, quindi non servono checksum scritti a mano né il pacchetto Debian 1.2.1.
- **`backup.sh`:** il messaggio di aiuto indica `age-keygen -pq`; all'avvio il servizio scrive un avviso se `BACKUP_AGE_RECIPIENT` non è `age1pq1…`. Se manca il destinatario, il servizio continua a fermarsi con errore.
- **`restore.sh`:** nessuna modifica di codice, perché `age -i` accetta un file con più chiavi. Documentato come tenere la chiave vecchia accanto a quella nuova.
- **Documentazione:** `.env.example`, `server/README.md` (setup con `-pq` e la sezione "Switching to a post-quantum key") e SECURITY.md.
- **Test end-to-end** (compose di sviluppo, progetto Docker isolato, poi rimosso):
  - `age --version` dà v1.3.2; `age-keygen -pq` produce `AGE-SECRET-KEY-PQ-1…` e `age1pq1…`.
  - Backup con la chiave classica (stanza `X25519`, con l'avviso nei log) e con quella PQ (stanza `mlkem768x25519`, nessun avviso, ~1,5 KB in più).
  - `restore.sh` con un unico file che contiene entrambe le chiavi ripristina sia il backup PQ sia quello classico. Lo stato del database torna quello atteso (conteggio degli inviti 2, poi 1) e i backup di sicurezza pre-ripristino sono PQ.
  - Con la sola chiave classica su un backup PQ, il ripristino si ferma alla verifica e il database resta intatto.
- **Da fare in produzione:** generare la chiave PQ, aggiornare `BACKUP_AGE_RECIPIENT`, ricostruire il servizio `backup` e conservare la chiave vecchia finché i backup fatti con essa non sono scaduti.

## Risultati Fase 1 (2026-12-04)

- `arcanum-sync` usa `ureq` con `rustls-no-provider` + `rustls-webpki-roots` e un provider `aws-lc-rs` esplicito con `prefer-post-quantum` (`src/tls.rs`), sia per il client sync sia per il controllo delle password compromesse. `ring` non è più nell'albero delle dipendenze del core; resta solo in `e2e`, perché il suo `ureq` 2 lo attiva su `rustls`, ma il client passa comunque il proprio provider.
- **Test:** X25519MLKEM768 al primo posto tra i gruppi offerti; un handshake reale contro un server rustls locale che accetta *solo* X25519MLKEM768; entrambi gli agent costruiti con questa configurazione.
- **Cross-compilazione locale di `rust_lib_arcanum`:** `aarch64-apple-ios` (deployment target 11.0, quello del podspec), `aarch64-apple-ios-sim`, `x86_64-apple-darwin` e `aarch64-linux-android` (NDK 28) compilano. Con target iOS 10.0 (default di rustc senza Xcode) il link fallisce per `___chkstk_darwin`; Xcode passa sempre il target del pod. Windows e Linux: verificati il 2026-12-08 dalla CI completa (desktop Windows e Linux, Android, iOS, macOS universal, e2e con PostgreSQL); su Windows anche `cargo test` del core in locale.
- **Già presenti su `main`, non introdotti da qui:** `cargo deny check advisories` fallisce per RUSTSEC-2026-0592 (`url`), RUSTSEC-2026-0620 (`curve25519-dalek`, backend AVX-512) e un `pin-project-lite` ritirato.

## Risultati Fase 0 (2026-12-03)

- **Licenza aws-lc: nessun blocco.** `aws-lc-sys` 0.47.0 dichiara `ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0)`: la licenza OpenSSL non c'è più. Un crate di prova con `rustls` 0.23 (`aws_lc_rs`) + `ureq` 3 (`rustls-no-provider`) passa `cargo deny check licenses advisories sources` con il `deny.toml` del repo.
- **Caddy 2.10 negozia X25519MLKEM768.** Verificato su `caddy:2.10` (v2.10.2) in locale con OpenSSL 3.5: `Negotiated TLS1.3 group: X25519MLKEM768`. 
- **Produzione (verificata il 2026-12-04): supporta X25519MLKEM768.** Su `arcanum.italynorth.cloudapp.azure.com` sia OpenSSL 4.1 (Homebrew) sia rustls + aws-lc-rs che offre *solo* quel gruppo negoziano `X25519MLKEM768`, TLS 1.3, `TLS_AES_256_GCM_SHA384`, certificato valido. Attenzione: `/usr/bin/openssl` su macOS è LibreSSL 3.3.6, che non conosce il gruppo (`Failed to set groups`) e senza `-groups` mostra `X25519`: è un limite del client, non del server. Per la verifica usare `/opt/homebrew/bin/openssl`.
- **Deploy diverso dal repo:** la produzione risponde con `Server: nginx`, mentre il `Caddyfile` del repo rimuove `Server` e nel repo non c'è nessuna configurazione nginx. Davanti a Caddy, o al suo posto, c'è quindi un nginx configurato a mano. Oggi supporta ML-KEM, ma il supporto dipende dalla sua versione di OpenSSL (≥ 3.5), che il repo non controlla. Da versionare o documentare.
- **Client rustls + aws-lc-rs: funziona.** Handshake verso lo stesso Caddy con il provider di default `aws_lc_rs`: gruppo negoziato `X25519MLKEM768`, suite `TLS13_AES_128_GCM_SHA256` (scelta del server Go; per Grover è livello NIST 1, accettabile per chiavi di sessione effimere). In `ureq` 3 il provider si passa con la feature `rustls-no-provider` e il `TlsConfig` dell'agent. Non provata la cross-compilazione per Android/iOS/Windows: è il primo passo della Fase 1.
- **age:** l'immagine `postgres:18` (Debian 13.7) offre solo `age` 1.2.1, che non conosce `-pq`. Il supporto post-quantum (`age-keygen -pq`, destinatari `age1pq1…`, identità `AGE-SECRET-KEY-PQ-1…`, ML-KEM-768 + X25519 via HPKE) c'è dalla v1.3.0 secondo le note di rilascio ufficiali. Versione da usare: **v1.3.2** (2026-08-29); la v1.4.0 è uscita il 2026-12-01, troppo recente. Il binario ufficiale non è stato provato in questa fase.
- **ML-KEM in Rust:** crate `ml-kem` (RustCrypto, Apache-2.0 OR MIT). L'ultima versione 0.3.4 richiede Rust 1.87, mentre il workspace dichiara `rust-version = "1.80"`. Decisione per la Fase 3: alzare l'MSRV oppure usare 0.2.x.
- **ML-KEM in JS:** `@noble/post-quantum` 0.7.1 (MIT). Il README dice che non ha audit indipendente (solo self-audit alla 0.6.1). Per questo il pairing v2 deve restare ibrido: X25519 via WebCrypto + ML-KEM.

## Sintesi

Sì, è possibile, e il lavoro è più piccolo di quanto sembri: **i dati del vault sono già resistenti a un computer quantistico**. Tutta la catena che li protegge è simmetrica (Argon2id → HKDF-SHA256 → XChaCha20-Poly1305 con chiavi a 256 bit), e Grover dimezza soltanto la sicurezza effettiva (256 → ~128 bit), che resta ampiamente sufficiente.

Shor rompe invece le primitive a curva ellittica. In Arcanum sono quattro, e nessuna protegge direttamente il contenuto del vault:

| # | Dove | Primitiva oggi | Rischio "harvest now, decrypt later" | Sostituto PQ | Priorità |
|---|---|---|---|---|---|
| 1 | TLS client ↔ Caddy (`arcanum-sync`, `ureq` + `rustls`/`ring`) | ECDHE X25519 | Basso: nel canale passano solo ciphertext, messaggi OPAQUE, bearer token e metadati | Ibrido **X25519MLKEM768** | Alta (costo basso) |
| 2 | Pairing estensione ↔ app (`arcanum-bridge`, `extension/src/lib/crypto.js`) | X25519 effimero + HKDF | Medio-basso: chi registra il pairing sul loopback (serve root) ricava la chiave AES a lungo termine e quindi le password che transitano in futuro | Ibrido **X25519 + ML-KEM-768** | Media |
| 3 | Backup giornalieri (`deploy/backup`) | `age` con destinatario X25519 | Basso: il dump contiene solo ciphertext, record OPAQUE, hash dei token | `age` con destinatario ibrido ML-KEM-768 + X25519 | Media (costo basso) |
| 4 | Login OPAQUE (`arcanum-proto`, `opaque-ke` 4, Ristretto255 + 3DH) | OPRF e 3DH su Ristretto255 | Basso, grazie alla Secret Key (vedi sotto) | Nessuno standard PQ per l'OPRF; al più 3DH ibrido con KEM | Bassa / monitorare |

Nessuna modifica serve per: XChaCha20-Poly1305, AES-256-GCM (canale bridge), HKDF-SHA256, SHA-256/512, HMAC, Argon2id, token di sessione, hash degli inviti, TOTP.

## Analisi per componente

### Primitive simmetriche — nessun intervento

- **Chiavi a 256 bit** (MUK, Account/Vault/Item Key, chiave bridge, chiave backup): sotto Grover restano ~128 bit. OK.
- **Secret Key a 128 bit**: sotto Grover sarebbe ~64 bit "quantistici", ma ogni tentativo passa per Argon2id (64 MiB) + HKDF, e Grover non si parallelizza bene: la ricerca resta impraticabile. È la stessa soglia della categoria NIST 1 (AES-128). Portarla a 256 bit cambierebbe formato dell'Emergency Kit, QR e login id per un guadagno teorico: **non raccomandato ora**, da rivalutare solo se cambiassero le raccomandazioni NIST.
- **Formati già versionati** (byte di versione nell'envelope, label `pm/.../v1`): la crypto-agility necessaria esiste già.

### 1. TLS verso il server sync

- Caddy 2.10 (Go ≥ 1.24) negozia **X25519MLKEM768** di default: lato server non serve nulla, basta verificarlo.
- Lato client, `ureq` 3 usa `rustls` 0.23 con il provider **`ring`**, che **non** implementa ML-KEM. Il gruppo ibrido è disponibile col provider **`aws-lc-rs`** (in rustls 0.23 è anche quello preferito di default quando il provider è aws-lc-rs).
- **Punti da verificare prima di decidere:**
  - **Licenza:** `aws-lc-sys` include codice sotto licenza OpenSSL/SSLeay, che non è nella allow-list di [deny.toml](../../../deny.toml) e che storicamente è considerata incompatibile con la (A)GPL. Va controllata l'espressione di licenza della versione attuale. Se resta il problema, alternative: un provider rustls in puro Rust con ML-KEM (es. `rustls-rustcrypto` + crate `ml-kem`, meno maturo), oppure accettare il rischio basso e rimandare.
  - **Cross-compilazione:** aws-lc-rs richiede CMake/clang (e su alcuni target NASM) per Android, iOS, Windows e Linux; va provato su tutti i target della CI (commento in `core/arcanum-sync/Cargo.toml`: oggi si è scelto `ring` proprio per la cross-compilazione).
- **Impatto sul protocollo:** nessuno, è solo negoziazione TLS. Compatibile all'indietro (fallback a X25519 se il server non supporta l'ibrido).

### 2. Pairing del bridge browser

Il pairing usa X25519 effimero e da lì deriva una chiave AES-256-GCM **a lungo termine** per quel browser. Un attaccante che oggi registrasse il traffico di loopback (serve root, già fuori dal threat model) potrebbe in futuro ricavare la chiave e decifrare tutte le richieste successive. Rischio basso, ma la correzione è contenuta.

Proposta: **protocollo di pairing v2 ibrido X25519 + ML-KEM-768 (FIPS 203)**.

- Estensione: genera coppia X25519 + coppia ML-KEM-768 (`ek` 1184 byte).
- Commit: `SHA-256("pm/bridge-commit/v2" ‖ x25519_pub ‖ ek ‖ nonce)`.
- App: invia la sua X25519 pub e, dopo il reveal, `ct = Encaps(ek)` (1088 byte).
- Chiave: `HKDF-SHA256(IKM = ss_x25519 ‖ ss_mlkem, salt = H(transcript completo incl. ek e ct), info "pm/bridge-key/v2")`; codice a 6 cifre con `pm/bridge-code/v2`.
- Ordine commit-then-reveal invariato: l'analisi anti-MITM (probabilità 10⁻⁶) resta valida perché il codice dipende dall'intero transcript.
- **Librerie:**
  - Rust: crate `ml-kem` (RustCrypto). Da passare per `cargo deny`/`cargo audit` e per la verifica di autenticità delle dipendenze.
  - JS: WebCrypto **non** offre ancora ML-KEM nei browser supportati (Chrome, Opera, Safari). Serve una libreria vendored, es. `@noble/post-quantum`; va verificato lo stato di audit e fissata la versione. Alternativa: tenere X25519 in WebCrypto e fare solo ML-KEM in JS.
- **Compatibilità:** le chiavi già accoppiate restano valide (sono simmetriche). L'app accetta solo v2 per i nuovi pairing dopo un periodo di transizione; si può suggerire di "Ricollegare" i browser accoppiati in v1.
- Messaggi più grandi (≈2,3 KB per il pairing): irrilevante su loopback.

### 3. Backup cifrati con age

- `age` supporta destinatari ibridi post-quantum (ML-KEM-768 + X25519) dalla versione 1.3; va verificato che il pacchetto Debian nell'immagine `postgres:18` sia abbastanza recente, altrimenti installare il binario ufficiale con checksum verificato nel [Dockerfile](../../../deploy/backup/Dockerfile).
- Modifiche: `age-keygen -pq` per la nuova chiave, aggiornare `BACKUP_AGE_RECIPIENT`, documentare in `server/README.md`. `restore.sh` funziona con entrambi i tipi di identità; i backup vecchi restano ripristinabili con la vecchia chiave (conservarla finché scadono).

### 4. OPAQUE

- Con un computer quantistico, da un transcript registrato si potrebbe ricavare la chiave OPRF del server (DLog) e la chiave di sessione 3DH.
- **Perché il danno è limitato:** l'input OPRF è l'Auth Key, che contiene i 128 bit della Secret Key: anche con la chiave OPRF, l'attacco a dizionario offline resta impraticabile. La chiave di sessione e la export key OPAQUE non cifrano nulla. Inoltre OPAQUE gira dentro TLS, che col punto 1 diventa ibrido.
- Non esiste un OPRF post-quantum standardizzato (ci sono solo proposte di ricerca). Azione: **monitorare** CFRG/`opaque-ke`; se `opaque-ke` offrisse uno scambio 3DH ibrido con KEM, valutarlo come nuova suite (`pm-sync/opaque/v2`) con ri-registrazione al prossimo cambio password.

## Piano di conversione

Ogni fase è indipendente e rilasciabile da sola.

### Fase 0 — Preparazione (1-2 giorni)
1. Aggiungere a [SECURITY.md](../../SECURITY.md) una sezione "Resistenza quantistica" con la tabella sopra.
2. Verificare che il server di produzione negozi X25519MLKEM768 (es. `openssl s_client -groups X25519MLKEM768` con OpenSSL ≥ 3.5, oppure Chrome DevTools → Security).
3. Decidere sulla licenza di `aws-lc-sys` (blocca la fase 1).

### Fase 1 — TLS ibrido nel client sync
1. Passare `ureq`/`rustls` al provider `aws-lc-rs` (o alternativa scelta in fase 0) in `core/arcanum-sync`.
2. Test: un test e2e che verifica il gruppo negoziato contro un server locale con ML-KEM; build della CI su tutti i target (Android, iOS, macOS, Windows, Linux).
3. Aggiornare `deny.toml` se necessario, SECURITY.md.

### Fase 2 — Backup age post-quantum
1. Aggiornare l'immagine di backup a `age` ≥ 1.3 (versione fissata, checksum).
2. `backup.sh`: messaggio di aiuto con `age-keygen -pq`; documentare la rotazione della chiave.
3. Prova di backup + restore con chiave PQ.

### Fase 3 — Pairing bridge v2 ibrido
1. Spec di dettaglio in `docs/superpowers/specs/` (messaggi, label v2, formato del commit).
2. Rust (`core/arcanum-bridge`): `ml-kem`, `pairing.rs` v2, test con vettori fissi Rust ↔ JS.
3. Estensione (`extension/src/lib/crypto.js`): libreria ML-KEM vendored, flusso v2, test.
4. App: supporto v1 + v2 per una release, poi solo v2; invito a ricollegare i browser v1.
5. SECURITY.md: aggiornare la sezione "Browser extension".

### Fase 4 — OPAQUE (monitoraggio)
- Rivedere ogni 6 mesi lo stato degli standard CFRG e di `opaque-ke`. Nessun intervento finché non esiste una suite ibrida mantenuta.

## Rischi e decisioni aperte

- **Licenza aws-lc** (fase 1): risolta in Fase 0, nessun blocco.
- **Cross-compilazione aws-lc-rs** (fase 1): ok su tutti i target (iOS, simulatore, macOS, Android, Windows, Linux).
- **MSRV per `ml-kem` 0.3** (fase 3): 1.80 → 1.87, oppure `ml-kem` 0.2.x.
- **Maturità delle librerie ML-KEM in puro Rust/JS**: preferire implementazioni con audit o ampiamente usate; usare sempre la modalità **ibrida**, così la sicurezza non scende mai sotto quella attuale anche se ML-KEM avesse difetti.
- **Secret Key a 128 bit**: tenuta volutamente invariata (vedi sopra).

//! TLS for every HTTPS request the core makes (sync server, breach check).
//!
//! rustls with the aws-lc-rs provider, which offers the hybrid post-quantum
//! key exchange X25519MLKEM768 first: traffic recorded today cannot be
//! decrypted later by a quantum computer. Servers without it fall back to
//! X25519 in the same handshake.

use std::sync::{Arc, OnceLock};

use rustls::crypto::{aws_lc_rs, CryptoProvider};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// The crypto provider shared by every agent.
pub(crate) fn provider() -> Arc<CryptoProvider> {
    static PROVIDER: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
    // `prefer-post-quantum` (Cargo.toml) puts X25519MLKEM768 first.
    PROVIDER
        .get_or_init(|| Arc::new(aws_lc_rs::default_provider()))
        .clone()
}

/// TLS settings for an agent: Mozilla's roots, the provider above.
pub(crate) fn config() -> TlsConfig {
    with_roots(RootCerts::WebPki)
}

fn with_roots(roots: RootCerts) -> TlsConfig {
    TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(roots)
        .unversioned_rustls_crypto_provider(provider())
        .build()
}

/// Whether an agent was built with [`config`].
#[cfg(test)]
pub(crate) fn uses_pq_config(agent: &ureq::Agent) -> bool {
    let tls = agent.config().tls_config();
    matches!(tls.root_certs(), RootCerts::WebPki)
        && tls
            .unversioned_rustls_crypto_provider()
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(p, &provider()))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use rustls::{NamedGroup, ServerConfig, ServerConnection, StreamOwned};
    use ureq::tls::Certificate;

    use super::*;

    #[test]
    fn hybrid_post_quantum_group_is_offered_first() {
        let groups: Vec<_> = provider().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups.first(), Some(&NamedGroup::X25519MLKEM768));
        // Fallback for servers without ML-KEM.
        assert!(groups.contains(&NamedGroup::X25519));
    }

    /// A local HTTPS server that accepts only X25519MLKEM768: the request
    /// succeeds only if the agent really negotiates the hybrid group.
    #[test]
    fn agent_negotiates_x25519mlkem768() {
        let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let cert_der = CertificateDer::from(cert.cert.der().to_vec());
        let key_der = PrivateKeyDer::try_from(cert.signing_key.serialize_der()).unwrap();

        let mut server_provider = aws_lc_rs::default_provider();
        server_provider
            .kx_groups
            .retain(|g| g.name() == NamedGroup::X25519MLKEM768);
        let server_config = ServerConfig::builder_with_provider(Arc::new(server_provider))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert_der.clone()], key_der)
            .unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (sock, _) = listener.accept().unwrap();
            let conn = ServerConnection::new(Arc::new(server_config)).unwrap();
            let mut tls = StreamOwned::new(conn, sock);
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                tls.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .unwrap();
            tls.flush().unwrap();
            tls.conn.negotiated_key_exchange_group().map(|g| g.name())
        });

        let roots = RootCerts::new_with_certs(&[Certificate::from_der(&cert_der).to_owned()]);
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(with_roots(roots))
            .build()
            .into();
        let body = agent
            .get(&format!("https://localhost:{port}/"))
            .call()
            .unwrap()
            .body_mut()
            .read_to_string()
            .unwrap();

        assert_eq!(body, "ok");
        assert_eq!(server.join().unwrap(), Some(NamedGroup::X25519MLKEM768));
    }
}

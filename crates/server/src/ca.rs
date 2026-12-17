//! A CA certificate of one's own (PEM, a file inside the data folder), for a sign-in provider or a directory
//! whose certificate a private CA made. With one, only that CA is trusted there, not the public ones.

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A CA certificate file is at most this big.
const MOST_CA_BYTES: u64 = 1024 * 1024;

/// The CA certificate file: only inside the data folder.
pub fn path(file: &str) -> Result<PathBuf, String> {
    let wrong = "The CA certificate must be a file inside Fileflop's data folder (/data in the image).";
    let data = crate::store::data_dir();
    let data = data.canonicalize().unwrap_or(data);
    let p = Path::new(file.trim());
    let p = if p.is_absolute() { p.to_path_buf() } else { data.join(p) };
    let p = p.canonicalize().map_err(|_| "The CA certificate file isn't there.".to_string())?;
    if !p.starts_with(&data) || !p.is_file() {
        return Err(wrong.into());
    }
    Ok(p)
}

/// TLS that trusts the CAs in `file` and no others. Empty: None, the usual public CAs.
pub fn tls_config(file: &str) -> Result<Option<Arc<rustls::ClientConfig>>, String> {
    if file.trim().is_empty() {
        return Ok(None);
    }
    use std::io::Read;
    let path = path(file)?;
    let mut bytes = Vec::new();
    std::fs::File::open(&path).and_then(|f| f.take(MOST_CA_BYTES).read_to_end(&mut bytes)).map_err(|_| "The CA certificate file can't be read.".to_string())?;
    trusting(&bytes).map(Some)
}

/// TLS that trusts the CAs in this PEM text and no others.
fn trusting(pem: &[u8]) -> Result<Arc<rustls::ClientConfig>, String> {
    use rustls::pki_types::{pem::PemObject, CertificateDer};
    let mut roots = rustls::RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(pem) {
        let cert = cert.map_err(|_| "The CA certificate file isn't a PEM certificate.".to_string())?;
        roots.add(cert).map_err(|_| "The CA certificate in that file can't be used.".to_string())?;
    }
    if roots.is_empty() {
        return Err("The CA certificate file holds no certificate.".into());
    }
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(ring_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|_| "TLS can't be set up.".to_string())?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// The crypto of TLS: ring, as ureq uses. (rustls marks it old because it has no post-quantum key
/// exchange; its other choice, aws-lc-rs, would bring a C build into the cross-built image.)
#[allow(deprecated)]
pub fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// What is wrong with the certificate of `whose` ("The directory's"), in plain words.
pub fn refused(whose: &str, e: &rustls::CertificateError) -> String {
    use rustls::CertificateError::*;
    match e {
        NotValidForName | NotValidForNameContext { .. } => format!("{whose} certificate is for another name than the one in the address."),
        Expired | ExpiredContext { .. } => format!("{whose} certificate has expired."),
        _ => format!("{whose} certificate isn't trusted. If a private CA made it, give that CA's certificate."),
    }
}

/// The certificate's fault inside an error of a connection, when that is what went wrong.
pub fn certificate_fault(e: &(dyn std::error::Error + 'static)) -> Option<rustls::CertificateError> {
    let mut next = Some(e);
    while let Some(e) = next {
        let inner = e.downcast_ref::<std::io::Error>().and_then(|io| io.get_ref()).and_then(|i| i.downcast_ref::<rustls::Error>());
        if let Some(rustls::Error::InvalidCertificate(c)) = inner.or_else(|| e.downcast_ref::<rustls::Error>()) {
            return Some(c.clone());
        }
        next = e.source();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
    use std::io::{Read, Write};

    /// A private CA: its certificate as PEM, and TLS for a server it vouches for under `name`.
    fn made_up(name: &str) -> (String, Arc<rustls::ServerConfig>) {
        let ca_key = KeyPair::generate().unwrap();
        let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap();
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let pem = ca.self_signed(&ca_key).unwrap().pem();
        let key = KeyPair::generate().unwrap();
        let cert = CertificateParams::new(vec![name.to_string()]).unwrap().signed_by(&key, &Issuer::new(ca, ca_key)).unwrap();
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(ring_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.der().clone()], rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into()))
            .unwrap();
        (pem, Arc::new(config))
    }

    /// A server that answers one request with 200; gives its address.
    fn serve_once(config: Arc<rustls::ServerConfig>) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("https://localhost:{}/", listener.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut tls = rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), socket);
            let mut some = [0u8; 4096];
            // (A client that refuses the certificate goes away here.)
            if tls.read(&mut some).is_ok() {
                let _ = tls.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        address
    }

    fn get(address: &str, pem: Option<&str>) -> Result<u16, Option<rustls::CertificateError>> {
        let mut agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(10));
        if let Some(pem) = pem {
            agent = agent.tls_config(trusting(pem.as_bytes()).unwrap());
        }
        agent.build().get(address).call().map(|r| r.status()).map_err(|e| certificate_fault(&e))
    }

    #[test]
    fn a_private_ca_is_trusted_only_when_its_certificate_is_given() {
        let (pem, server) = made_up("localhost");
        assert_eq!(get(&serve_once(server.clone()), Some(&pem)), Ok(200));
        let not_trusted = |r: Result<u16, Option<rustls::CertificateError>>| {
            let fault = r.unwrap_err().expect("the certificate is named as what is wrong");
            assert!(refused("The directory's", &fault).contains("isn't trusted"), "{fault:?}");
        };
        not_trusted(get(&serve_once(server.clone()), None));
        // Another CA's certificate doesn't help.
        not_trusted(get(&serve_once(server), Some(&made_up("localhost").0)));
        // The right CA, but a certificate for another server.
        let (pem, server) = made_up("other.example.com");
        let fault = get(&serve_once(server), Some(&pem)).unwrap_err().unwrap();
        assert!(refused("The directory's", &fault).contains("another name"), "{fault:?}");
    }

    #[test]
    fn a_file_that_holds_no_certificate_is_refused() {
        assert!(tls_config("  ").unwrap().is_none(), "none given: the public CAs");
        assert!(trusting(b"hello").unwrap_err().contains("holds no certificate"));
        assert!(trusting(b"-----BEGIN CERTIFICATE-----\naGVsbG8=\n-----END CERTIFICATE-----\n").unwrap_err().contains("can't be used"));
        assert!(tls_config("/etc/hosts").unwrap_err().contains("inside Fileflop's data folder"));
        assert!(tls_config("no-such-ca.pem").unwrap_err().contains("isn't there"));
    }
}

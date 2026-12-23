//! TLS for connections to the server.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use percent_encoding::percent_decode_str;
use rustgeek_database::DbError;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use tokio_postgres_rustls::MakeRustlsConnect;

/// The TLS settings of a connection string that `tokio-postgres` does not read.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct TlsOptions {
    pub(crate) root_cert: Option<PathBuf>,
    /// `sslmode=verify-ca` or `verify-full`.
    pub(crate) verify: bool,
}

impl TlsOptions {
    /// Takes `sslrootcert` and the verifying modes out of `url`, returning the
    /// string without them.
    pub(crate) fn extract(url: &str) -> (String, Self) {
        let mut options = Self::default();
        let url = if url.starts_with("postgres://") || url.starts_with("postgresql://") {
            // Credentials end at `@` and may contain a `?`.
            let start = url.find('@').unwrap_or(0);
            let Some(query) = url[start..].find('?').map(|at| start + at) else {
                return (url.to_owned(), options);
            };
            let kept: Vec<String> = url[query + 1..]
                .split('&')
                .filter_map(|pair| {
                    let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
                    let value = percent_decode_str(value).decode_utf8_lossy();
                    options.take(key, &value, pair)
                })
                .collect();
            format!("{}?{}", &url[..query], kept.join("&"))
        } else {
            let mut kept = url.to_owned();
            for token in url.split_whitespace() {
                if let Some((key, value)) = token.split_once('=') {
                    let replacement = options.take(key, value, token).unwrap_or_default();
                    kept = kept.replacen(token, &replacement, 1);
                }
            }
            kept
        };
        (url, options)
    }

    /// What to leave in the connection string in place of one setting.
    fn take(&mut self, key: &str, value: &str, setting: &str) -> Option<String> {
        match key {
            "sslrootcert" => {
                self.root_cert = Some(value.into());
                None
            }
            "sslmode" if value == "verify-ca" || value == "verify-full" => {
                self.verify = true;
                Some("sslmode=require".to_owned())
            }
            _ => Some(setting.to_owned()),
        }
    }
}

/// A connector that checks the server's certificate against the public root
/// authorities and `root_cert`, or accepts any certificate when `verify` is off.
pub(crate) fn connector(
    verify: bool,
    root_cert: Option<&Path>,
) -> Result<MakeRustlsConnect, DbError> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|error| DbError::config(format!("TLS is unavailable: {error}")))?;
    let config = if verify {
        let mut roots = RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        if let Some(path) = root_cert {
            add_certificates(&mut roots, path)?;
        }
        builder.with_root_certificates(roots).with_no_client_auth()
    } else {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
            .with_no_client_auth()
    };
    Ok(MakeRustlsConnect::new(config))
}

fn add_certificates(roots: &mut RootCertStore, path: &Path) -> Result<(), DbError> {
    let failed =
        |error: String| DbError::config(format!("sslrootcert {}: {error}", path.display()));
    let certificates = CertificateDer::pem_file_iter(path)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|error| failed(error.to_string()))?;
    if certificates.is_empty() {
        return Err(failed("no certificate found".to_owned()));
    }
    for certificate in certificates {
        roots
            .add(certificate)
            .map_err(|error| failed(error.to_string()))?;
    }
    Ok(())
}

/// Encrypts without authenticating the server, as libpq does with
/// `sslmode=prefer`: the alternative there is no encryption at all.
#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            certificate,
            signature,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            certificate,
            signature,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(root: Option<&str>, verify: bool) -> TlsOptions {
        TlsOptions {
            root_cert: root.map(PathBuf::from),
            verify,
        }
    }

    #[test]
    fn takes_tls_settings_out_of_connection_strings() {
        for (input, rest, expected) in [
            (
                "postgres://u:p?w@db/app",
                "postgres://u:p?w@db/app",
                options(None, false),
            ),
            (
                "postgres://u@db/app?sslmode=verify-full&sslrootcert=%2Fetc%2Fca.pem&x=1",
                "postgres://u@db/app?sslmode=require&x=1",
                options(Some("/etc/ca.pem"), true),
            ),
            (
                "postgresql://db/app?sslmode=disable",
                "postgresql://db/app?sslmode=disable",
                options(None, false),
            ),
            (
                "host=db sslrootcert=/ca.pem sslmode=verify-ca user=u",
                "host=db  sslmode=require user=u",
                options(Some("/ca.pem"), true),
            ),
        ] {
            let (url, found) = TlsOptions::extract(input);
            assert_eq!((url.as_str(), found), (rest, expected), "{input}");
        }
    }

    #[test]
    fn rejects_unusable_root_certificates() {
        let error = connector(true, Some(Path::new("missing.pem")))
            .err()
            .unwrap();
        assert!(error.to_string().contains("missing.pem"), "{error}");
    }
}

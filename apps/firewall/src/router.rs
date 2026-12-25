//! The router check: which TLS key answers at an address. The certificate is not verified on
//! purpose, because the pin of its key is the check; that the router holds the key is.

use std::io;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{self, CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, Error, SignatureScheme};
use socket2::{Domain, Socket, Type};

const PATIENCE: Duration = Duration::from_secs(5);
const SEQUENCE: u8 = 0x30;
const VERSION: u8 = 0xa0;

/// `sha256//<base64>` of the public key at `host:port`, or empty when no TLS server answers on the
/// network of the interface with the index `interface`.
pub fn pin(check: &str, interface: u32) -> String {
    answer(check, interface)
        .inspect_err(|error| tracing::debug!(%error, "trusted.router.silent"))
        .ok()
        .and_then(|certificate| {
            let key = public_key(&certificate)?;
            let hash = digest(&SHA256, key);
            Some(format!("sha256//{}", STANDARD.encode(hash)))
        })
        .unwrap_or_default()
}

fn answer(check: &str, interface: u32) -> io::Result<Vec<u8>> {
    let (host, _) = check.rsplit_once(':').ok_or(io::ErrorKind::InvalidInput)?;
    let host = host.trim_matches(['[', ']']).to_string();
    let name = ServerName::try_from(host).map_err(io::Error::other)?;
    let address = check
        .to_socket_addrs()?
        .next()
        .ok_or(io::ErrorKind::NotFound)?;
    let socket = bound(address, interface)?;
    socket.connect_timeout(&address.into(), PATIENCE)?;
    let mut stream = TcpStream::from(socket);
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;

    let provider = Arc::new(crypto::aws_lc_rs::default_provider());
    let verifier = Arc::new(Seen {
        provider: provider.clone(),
        certificate: Mutex::new(Vec::new()),
    });
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    let mut connection = ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?;
    while connection.is_handshaking() {
        connection.complete_io(&mut stream)?;
    }
    let certificate = verifier
        .certificate
        .lock()
        .map_err(|_| io::ErrorKind::Other)?;
    Ok(certificate.clone())
}

/// A socket that leaves through one interface, whatever the routes of a tunnel say.
fn bound(address: SocketAddr, interface: u32) -> io::Result<Socket> {
    let socket = Socket::new(Domain::for_address(address), Type::STREAM, None)?;
    bind(&socket, interface, address.is_ipv4())?;
    Ok(socket)
}

#[cfg(target_os = "macos")]
fn bind(socket: &Socket, interface: u32, ipv4: bool) -> io::Result<()> {
    // IP_BOUND_IF and IPV6_BOUND_IF.
    let interface = std::num::NonZeroU32::new(interface).ok_or(io::ErrorKind::InvalidInput)?;
    if ipv4 {
        socket.bind_device_by_index_v4(Some(interface))
    } else {
        socket.bind_device_by_index_v6(Some(interface))
    }
}

#[cfg(windows)]
fn bind(socket: &Socket, interface: u32, ipv4: bool) -> io::Result<()> {
    ztnet_windows::set_unicast_interface(socket, interface, ipv4)
}

/// Remembers the certificate and accepts it, if the server proves it has the key.
#[derive(Debug)]
struct Seen {
    provider: Arc<CryptoProvider>,
    certificate: Mutex<Vec<u8>>,
}

impl ServerCertVerifier for Seen {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        if let Ok(mut seen) = self.certificate.lock() {
            *seen = certificate.to_vec();
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signature, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signature, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// The public key of a certificate, with its header: the seventh field, or the sixth without a
/// version.
fn public_key(certificate: &[u8]) -> Option<&[u8]> {
    let signed = Field::first(Field::first(certificate)?.content)?;
    let mut fields = signed.content;
    if fields.first() == Some(&VERSION) {
        fields = Field::first(fields)?.rest;
    }
    // Serial number, algorithm, issuer, validity, subject.
    for _ in 0..5 {
        fields = Field::first(fields)?.rest;
    }
    let key = Field::first(fields)?;
    (key.whole[0] == SEQUENCE).then_some(key.whole)
}

/// One field of DER.
struct Field<'a> {
    whole: &'a [u8],
    content: &'a [u8],
    rest: &'a [u8],
}

impl<'a> Field<'a> {
    fn first(data: &'a [u8]) -> Option<Self> {
        let short = *data.get(1)?;
        // The length itself, or how many bytes of length follow.
        let (header, length) = if short < 0x80 {
            (2, usize::from(short))
        } else {
            let header = 2 + usize::from(short & 0x7f);
            let bytes = data.get(2..header).filter(|bytes| bytes.len() <= 4)?;
            let length = bytes
                .iter()
                .fold(0, |length, byte| length << 8 | usize::from(*byte));
            (header, length)
        };
        let end = header.checked_add(length)?;
        Some(Self {
            whole: data.get(..end)?,
            content: data.get(header..end)?,
            rest: data.get(end..)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binds_the_connection_to_the_interface() {
        // The loopback interface, which has the first index on both systems.
        for (address, ipv4) in [("127.0.0.1:443", true), ("[::1]:443", false)] {
            let socket = bound(address.parse().unwrap(), 1).unwrap();
            #[cfg(target_os = "macos")]
            let interface = if ipv4 {
                socket.device_index_v4().unwrap().map_or(0, u32::from)
            } else {
                socket.device_index_v6().unwrap().map_or(0, u32::from)
            };
            #[cfg(windows)]
            let interface = ztnet_windows::unicast_interface(&socket, ipv4).unwrap();
            assert_eq!(interface, 1, "{address}");
        }
    }
}

//! Requests Memora sends to addresses the owner enters (model providers, webhooks): which
//! certificates they trust, and which addresses they may reach.
//!
//! Two things are off until the owner types that they want them, and then hold for that one
//! address only: a certificate no public authority vouches for, and an address inside the
//! owner's own network. Checking certificates can never be switched off.

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, DigitallySignedStruct, SignatureScheme};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::{Host, Url};

/// What the owner types to trust a certificate.
pub const TRUST_PHRASE: &str = "I trust this certificate";
/// What the owner types to send to an address in their own network.
pub const LOCAL_PHRASE: &str = "This is in my own network";

/// Largest certificate file and most certificates in one.
const PEM_MAX: usize = 64 * 1024;
const CERTS_MAX: usize = 10;
const URL_MAX: usize = 2048;
/// How long a server may take to show its certificate.
const LOOK_MAX: Duration = Duration::from_secs(8);

/// What a certificate says about itself, for the owner to compare before trusting it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Certificate {
    /// Common name, else the organisation.
    pub name: String,
    pub issuer: String,
    /// `YYYY-MM-DD`.
    pub from: String,
    pub until: String,
    /// SHA-256, `AB:CD:…`, as browsers and openssl show it.
    pub fingerprint: String,
}

fn ders(pem: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    if pem.len() > PEM_MAX {
        return Err("the file is too large for a certificate (64 KB at most)".into());
    }
    if pem.contains("PRIVATE KEY") {
        return Err(
            "this file holds a private key, which must stay on its own server; use the certificate (the CA's .crt or .pem) instead"
                .into(),
        );
    }
    let all = CertificateDer::pem_slice_iter(pem.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "the certificate is not valid PEM".to_string())?;
    match all.len() {
        0 => Err("no certificate found: it starts with -----BEGIN CERTIFICATE-----".into()),
        n if n > CERTS_MAX => Err(format!("at most {CERTS_MAX} certificates")),
        _ => Ok(all),
    }
}

/// The certificates in a PEM text, checked to be ones a connection can trust.
pub fn certificates(pem: &str) -> Result<Vec<Certificate>, String> {
    let all = ders(pem)?;
    let mut roots = rustls::RootCertStore::empty();
    all.iter()
        .map(|c| {
            roots
                .add(c.clone())
                .map_err(|_| "a certificate in it cannot be used".to_string())?;
            let sum = Sha256::digest(c);
            let hex: Vec<String> = sum.iter().map(|b| format!("{b:02X}")).collect();
            let mut out = der::read(c).ok_or("a certificate in it cannot be read")?;
            out.fingerprint = hex.join(":");
            Ok(out)
        })
        .collect()
}

/// TLS settings that trust the public authorities and the certificates in `pem`.
pub fn trusting(pem: &str) -> Result<Arc<rustls::ClientConfig>, String> {
    config(Arc::new(Trusting::new(ders(pem)?)?))
}

fn config(checks: Arc<dyn ServerCertVerifier>) -> Result<Arc<rustls::ClientConfig>, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(checks)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

/// The usual checks, against the public authorities and the owner's certificates, with one more
/// way to pass: a server that shows the very certificate the owner trusted. That is how a server
/// that signed for itself is known, whatever name is in it, as with a key of SSH. It still has to
/// prove that it holds the key, and dates still count.
#[derive(Debug)]
struct Trusting {
    usual: Arc<WebPkiServerVerifier>,
    own: Vec<CertificateDer<'static>>,
}

impl Trusting {
    fn new(own: Vec<CertificateDer<'static>>) -> Result<Self, String> {
        let mut roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        for c in &own {
            roots
                .add(c.clone())
                .map_err(|_| "a trusted certificate cannot be used".to_string())?;
        }
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let usual = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider)
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { usual, own })
    }
}

impl ServerCertVerifier for Trusting {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        between: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if self.own.iter().any(|c| c == cert) {
            let now = memora_state::backup::utc_stamp(now.as_secs() as i64);
            let no = |e| Err(rustls::Error::InvalidCertificate(e));
            return match der::times(cert) {
                None => no(CertificateError::BadEncoding),
                Some((from, _)) if now < from => no(CertificateError::NotValidYet),
                Some((_, until)) if now > until => no(CertificateError::Expired),
                Some(_) => Ok(ServerCertVerified::assertion()),
            };
        }
        self.usual
            .verify_server_cert(cert, between, name, ocsp, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.usual.verify_tls12_signature(message, cert, signed)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.usual.verify_tls13_signature(message, cert, signed)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.usual.supported_verify_schemes()
    }
}

/// What a failed connection says when the certificate was the reason, and the way out.
pub fn untrusted(e: &str) -> Option<&'static str> {
    Some(
        if e.contains("UnknownIssuer") || e.contains("CaUsedAsEndEntity") {
            "its certificate is not from a public authority. If it is your own server, trust it in Settings, Certificates"
        } else if e.contains("NotValidForName") {
            "its certificate is for another name than the one in the address. If it is your own server, trust it in Settings, Certificates"
        } else if e.contains("Expired") {
            "its certificate has expired"
        } else if e.contains("NotValidYet") {
            "its certificate is not valid yet: check the clock of both servers"
        } else {
            return None;
        },
    )
}

/// Only looks: it keeps what the server shows and then ends the connection, so nothing is ever
/// sent to a server that is not trusted yet.
#[derive(Debug)]
struct Look {
    seen: Mutex<Vec<CertificateDer<'static>>>,
    schemes: Vec<SignatureScheme>,
}

impl ServerCertVerifier for Look {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        between: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let all = std::iter::once(cert).chain(between.iter().take(CERTS_MAX));
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) =
            all.map(|c| c.clone().into_owned()).collect();
        Err(rustls::Error::General("only looking".into()))
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("only looking".into()))
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("only looking".into()))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes.clone()
    }
}

/// The certificate to trust for a server, as the server itself shows it.
#[derive(Debug)]
pub struct Shown {
    pub pem: String,
    /// The server's own certificate, trusted alone; else the authority that signed it.
    pub own: bool,
    /// A public authority vouches for the server already: there is nothing to add.
    pub public: bool,
}

/// Ask the server at `address` for its certificate.
pub fn shown(address: &str) -> Result<Shown, String> {
    let to = target(address, Local::Yes).map_err(|e| e.text())?;
    if to.url.scheme() != "https" {
        return Err("a certificate only matters for an https:// address".into());
    }
    let host = match to.url.host() {
        Some(Host::Domain(d)) => ServerName::try_from(d.to_string()).ok(),
        Some(Host::Ipv4(ip)) => Some(ServerName::from(IpAddr::V4(ip))),
        Some(Host::Ipv6(ip)) => Some(ServerName::from(IpAddr::V6(ip))),
        None => None,
    }
    .ok_or("this is not a web address")?;
    let mut last = "the server did not answer".to_string();
    let schemes = Trusting::new(Vec::new())?.supported_verify_schemes();
    for a in &to.addrs {
        let mut tcp = match TcpStream::connect_timeout(a, LOOK_MAX) {
            Ok(t) => t,
            Err(e) => {
                last = format!("the server did not answer: {}", e.kind());
                continue;
            }
        };
        let _ = tcp.set_read_timeout(Some(LOOK_MAX));
        let _ = tcp.set_write_timeout(Some(LOOK_MAX));
        let look = Arc::new(Look {
            seen: Mutex::new(Vec::new()),
            schemes: schemes.clone(),
        });
        let mut tls = rustls::ClientConnection::new(config(look.clone())?, host.clone())
            .map_err(|e| e.to_string())?;
        let _ = tls.complete_io(&mut tcp);
        let seen = std::mem::take(&mut *look.seen.lock().unwrap_or_else(|e| e.into_inner()));
        if !seen.is_empty() {
            return Ok(choose(&seen, &host));
        }
        last = "the server answered, but not with https".into();
    }
    Err(last)
}

/// Of what a server shows, the least there is to trust that lasts: its authority when it came along
/// and really signed for this name, else the certificate itself.
fn choose(seen: &[CertificateDer<'static>], host: &ServerName<'_>) -> Shown {
    let passes = |own: Vec<CertificateDer<'static>>| {
        Trusting::new(own).is_ok_and(|t| {
            t.verify_server_cert(&seen[0], &seen[1..], host, &[], UnixTime::now())
                .is_ok()
        })
    };
    let above = seen.last().filter(|_| seen.len() > 1);
    let authority = above.filter(|c| passes(vec![(*c).clone()]));
    Shown {
        pem: pem_of(authority.unwrap_or(&seen[0])),
        own: authority.is_none(),
        public: passes(Vec::new()),
    }
}

fn pem_of(c: &CertificateDer<'_>) -> String {
    let text = crate::webhooks::base64(c);
    let lines: Vec<&str> = (0..text.len())
        .step_by(64)
        .map(|i| &text[i..text.len().min(i + 64)])
        .collect();
    format!(
        "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
        lines.join("\n")
    )
}

/// The few fields of a certificate worth showing, read from its DER form.
mod der {
    use super::Certificate;

    const COMMON_NAME: &[u8] = &[0x55, 4, 3];
    const ORGANISATION: &[u8] = &[0x55, 4, 10];
    const NAME_MAX: usize = 80;

    /// The first element: (tag, content, what follows).
    fn next(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
        let (&tag, rest) = b.split_first()?;
        let (&first, rest) = rest.split_first()?;
        let (len, rest) = if first < 0x80 {
            (first as usize, rest)
        } else {
            let n = (first & 0x7f) as usize;
            if n == 0 || n > 4 || rest.len() < n {
                return None;
            }
            let len = rest[..n].iter().fold(0usize, |a, x| a << 8 | *x as usize);
            (len, &rest[n..])
        };
        (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
    }

    fn name(mut b: &[u8]) -> Option<String> {
        let (mut common, mut organisation) = (None, None);
        while !b.is_empty() {
            let (_, set, rest) = next(b)?;
            b = rest;
            let (_, pair, _) = next(set)?;
            let (_, kind, value) = next(pair)?;
            let (_, value, _) = next(value)?;
            let text: String = String::from_utf8_lossy(value)
                .chars()
                .filter(|c| !c.is_control())
                .take(NAME_MAX)
                .collect();
            match kind {
                COMMON_NAME => common = Some(text),
                ORGANISATION => organisation = Some(text),
                _ => {}
            }
        }
        Some(common.or(organisation).unwrap_or_default())
    }

    /// `YYMMDDHHMMSSZ` (UTCTime, 1950 to 2049) or `YYYYMMDDHHMMSSZ` (GeneralizedTime), as
    /// `YYYYMMDD-HHMMSS`.
    fn time(tag: u8, b: &[u8]) -> Option<String> {
        let s = std::str::from_utf8(b).ok()?.strip_suffix('Z')?;
        if !s.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let full = match tag {
            0x17 => format!("{}{s}", if s.get(..2)? < "50" { "20" } else { "19" }),
            0x18 => s.to_string(),
            _ => return None,
        };
        (full.len() == 14).then(|| format!("{}-{}", &full[..8], &full[8..]))
    }

    /// From when until when it is valid.
    pub(super) fn times(cert: &[u8]) -> Option<(String, String)> {
        let (_, _, dates) = parts(cert)?;
        let (from_tag, from, rest) = next(dates)?;
        let (until_tag, until, _) = next(rest)?;
        Some((time(from_tag, from)?, time(until_tag, until)?))
    }

    /// (subject, issuer, dates).
    fn parts(cert: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
        let (_, cert, _) = next(cert)?;
        let (_, mut b, _) = next(cert)?;
        // The version is optional; then serial number and signature algorithm.
        if b.first() == Some(&0xa0) {
            b = next(b)?.2;
        }
        b = next(b)?.2;
        b = next(b)?.2;
        let (_, issuer, b) = next(b)?;
        let (_, dates, b) = next(b)?;
        let (_, subject, _) = next(b)?;
        Some((subject, issuer, dates))
    }

    pub(super) fn read(cert: &[u8]) -> Option<Certificate> {
        let (subject, issuer, _) = parts(cert)?;
        let (from, until) = times(cert)?;
        let day = |s: &str| format!("{}-{}-{}", &s[..4], &s[4..6], &s[6..8]);
        Some(Certificate {
            name: name(subject)?,
            issuer: name(issuer)?,
            from: day(&from),
            until: day(&until),
            fingerprint: String::new(),
        })
    }
}

/// Where a request goes, checked: the addresses to connect to and nothing else, so a name
/// that answers differently a moment later leads nowhere new (DNS rebinding).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub url: Url,
    pub addrs: Vec<SocketAddr>,
    /// The ones inside the owner's own network, to remember as approved.
    pub local: Vec<IpAddr>,
}

/// Which addresses in the owner's own network a request may go to.
#[derive(Debug, Clone, Copy)]
pub enum Local<'a> {
    /// Whatever the name leads to: the owner just typed yes.
    Yes,
    /// Those approved before and their neighbours, since a home network hands out new
    /// addresses. Empty: none.
    Near(&'a [IpAddr]),
}

impl Local<'_> {
    fn allows(self, ip: IpAddr) -> bool {
        match self {
            Local::Yes => true,
            Local::Near(known) => known.iter().any(|k| neighbours(*k, ip)),
        }
    }
}

/// Whether two local addresses are in one small network: this machine itself, the same /24,
/// or the same /64.
fn neighbours(a: IpAddr, b: IpAddr) -> bool {
    match (a.to_canonical(), b.to_canonical()) {
        (a, b) if a.is_loopback() || b.is_loopback() => a.is_loopback() && b.is_loopback(),
        (IpAddr::V4(a), IpAddr::V4(b)) => a.octets()[..3] == b.octets()[..3],
        (IpAddr::V6(a), IpAddr::V6(b)) => a.segments()[..4] == b.segments()[..4],
        _ => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// Only a yes to a local address is missing.
    Local,
    No(String),
}

impl Refused {
    pub fn text(&self) -> String {
        match self {
            Refused::Local => "this address is inside your own network".into(),
            Refused::No(s) => s.clone(),
        }
    }
}

/// Addresses no request may reach, a yes to local ones or not: this very machine's link and
/// the services clouds answer on there, which hand out credentials to anyone who asks.
fn never(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || v.is_multicast()
                || v == Ipv4Addr::new(100, 100, 100, 200)
                || v.octets()[0] == 0
                || v.octets()[0] >= 240
        }
        IpAddr::V6(v) => {
            let s = v.segments();
            v.to_ipv4_mapped().is_some_and(|m| never(IpAddr::V4(m)))
                || v.is_unspecified()
                || v.is_multicast()
                || s[0] & 0xffc0 == 0xfe80
                || s == [0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254]
                // Addresses that carry another one: say the inner one plainly instead.
                || (!v.is_loopback() && s[..6] == [0; 6])
                || s[..6] == [0x64, 0xff9b, 0, 0, 0, 0]
                || s[..3] == [0x64, 0xff9b, 1]
                || s[0] == 0x2002
                || s[..2] == [0x2001, 0]
        }
    }
}

/// Check where `url` leads.
pub fn target(url: &str, local: Local) -> Result<Target, Refused> {
    let no = |s: &str| Err(Refused::No(s.into()));
    if url.len() > URL_MAX {
        return no("the address is too long");
    }
    let Ok(url) = Url::parse(url.trim()) else {
        return no("this is not a web address; it looks like https://hooks.example.com/abc");
    };
    if !matches!(url.scheme(), "https" | "http") {
        return no("the address must start with https://");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return no("leave the user name and password out of the address; use the token field");
    }
    if url.fragment().is_some() {
        return no("leave out the part after #");
    }
    let (Some(host), Some(port)) = (url.host(), url.port_or_known_default()) else {
        return no("the address has no server name");
    };
    if port == 0 {
        return no("the port cannot be 0");
    }
    let addrs: Vec<SocketAddr> = match host {
        Host::Ipv4(ip) => vec![(ip, port).into()],
        Host::Ipv6(ip) => vec![(ip, port).into()],
        Host::Domain(name) => match (name, port).to_socket_addrs() {
            Ok(a) => a.collect(),
            Err(_) => return no("the server name was not found"),
        },
    };
    if addrs.is_empty() {
        return no("the server name was not found");
    }
    if addrs.iter().any(|a| never(a.ip())) {
        return no("this address cannot be used");
    }
    let inside: Vec<IpAddr> = addrs
        .iter()
        .map(SocketAddr::ip)
        .filter(|ip| !public_ip(*ip))
        .collect();
    if url.scheme() == "http" && inside.len() < addrs.len() {
        return no("a server on the internet needs https://");
    }
    if !inside.iter().all(|ip| local.allows(*ip)) {
        return Err(Refused::Local);
    }
    Ok(Target {
        url,
        addrs,
        local: inside,
    })
}

/// Whether an address is safe to fetch from (public unicast only).
pub(crate) fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || v.is_multicast()
                // 0.0.0.0/8 ("this network"), 100.64.0.0/10 (CGNAT), 240.0.0.0/4 (reserved)
                || o[0] == 0
                || o[0] == 100 && (64..128).contains(&o[1])
                || o[0] >= 240
                // 192.0.0.0/24 (protocol assignments), 198.18.0.0/15 (benchmarking),
                // and the documentation ranges.
                || o[..3] == [192, 0, 0]
                || o[0] == 198 && (o[1] == 18 || o[1] == 19)
                || o[..3] == [192, 0, 2]
                || o[..3] == [198, 51, 100]
                || o[..3] == [203, 0, 113])
        }
        IpAddr::V6(v) => {
            let s = v.segments();
            let seg = s[0];
            // An IPv4 address carried inside IPv6 (NAT64, 6to4, IPv4-compatible)
            // must itself be public: a gateway would deliver it to that address.
            let embedded = if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] || s[..6] == [0; 6] {
                Some(std::net::Ipv4Addr::new(
                    (s[6] >> 8) as u8,
                    s[6] as u8,
                    (s[7] >> 8) as u8,
                    s[7] as u8,
                ))
            } else if seg == 0x2002 {
                Some(std::net::Ipv4Addr::new(
                    (s[1] >> 8) as u8,
                    s[1] as u8,
                    (s[2] >> 8) as u8,
                    s[2] as u8,
                ))
            } else {
                None
            };
            !(v.is_loopback()
                || v.is_unspecified()
                || v.is_multicast()
                || seg & 0xfe00 == 0xfc00
                || seg & 0xffc0 == 0xfe80
                // fec0::/10 (old site-local), 64:ff9b:1::/48 (local NAT64),
                // 2001::/32 (Teredo), 2001:db8::/32 (documentation), 100::/64 (discard).
                || seg & 0xffc0 == 0xfec0
                || s[..3] == [0x64, 0xff9b, 1]
                || s[..2] == [0x2001, 0]
                || s[..2] == [0x2001, 0xdb8]
                || s[..4] == [0x100, 0, 0, 0])
                && v.to_ipv4_mapped().is_none_or(|m| public_ip(IpAddr::V4(m)))
                && embedded.is_none_or(|m| public_ip(IpAddr::V4(m)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Made for this test with openssl; its key was thrown away.
    const CA: &str = include_str!("../tests/fixtures/test-ca.txt");

    #[test]
    fn a_certificate_is_read_and_can_be_trusted() {
        let c = certificates(CA).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].name, "Memora Test CA");
        assert_eq!(c[0].issuer, "Memora Test CA");
        assert_eq!((c[0].from.len(), c[0].until.len()), (10, 10));
        assert_eq!(c[0].fingerprint.len(), 32 * 3 - 1);
        assert!(trusting(CA).is_ok());
    }

    #[test]
    fn anything_but_certificates_is_refused() {
        let key = format!("{CA}\n-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n");
        assert!(certificates(&key).unwrap_err().contains("private key"));
        assert!(certificates("").is_err());
        assert!(certificates("hello").is_err());
        assert!(
            certificates("-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n").is_err()
        );
        assert!(certificates(&CA.repeat(CERTS_MAX + 1)).is_err());
        // A cut certificate is an answer, never a panic.
        let der = &ders(CA).unwrap()[0];
        for n in 0..der.len() {
            let _ = der::read(&der[..n]);
        }
    }

    /// Stand-ins with the key and dates of `ca.pem`: verification of names and signatures is
    /// rustls' own, so only what is added to it is tried here.
    #[test]
    fn the_very_certificate_that_was_trusted_passes_and_no_other() {
        let ca = ders(CA).unwrap().remove(0);
        let host = ServerName::try_from("another.example.com").unwrap();
        let (from, until) = der::times(&ca).unwrap();
        assert!(from < until && from.len() == 15);
        let at = |t: &Trusting, now: UnixTime| t.verify_server_cert(&ca, &[], &host, &[], now);
        let mine = Trusting::new(vec![ca.clone()]).unwrap();
        assert!(at(&mine, UnixTime::now()).is_ok());
        let far = UnixTime::since_unix_epoch(Duration::from_secs(40_000_000_000));
        let old = UnixTime::since_unix_epoch(Duration::from_secs(1));
        assert!(matches!(
            at(&mine, far),
            Err(rustls::Error::InvalidCertificate(CertificateError::Expired))
        ));
        assert!(at(&mine, old).is_err());
        assert!(at(&Trusting::new(Vec::new()).unwrap(), UnixTime::now()).is_err());
        // What was shown comes back as the same certificate, to be trusted by itself.
        let s = choose(std::slice::from_ref(&ca), &host);
        assert!(s.own && !s.public);
        assert_eq!(ders(&s.pem).unwrap(), vec![ca]);
    }

    fn refused(url: &str, local: Local) -> Refused {
        target(url, local).unwrap_err()
    }

    const NONE: Local = Local::Near(&[]);

    #[test]
    fn local_addresses_need_a_yes_and_some_never_get_one() {
        for u in [
            "http://127.0.0.1/x",
            "https://10.0.0.5:8080/x",
            "https://192.168.1.2/",
            "https://100.64.1.1/",
            "https://[::1]/",
            "https://[fd12::1]/",
            // The same address written in ways people overlook.
            "http://2130706433/",
            "http://0x7f.1/",
            "https://[::ffff:10.0.0.1]/",
        ] {
            assert_eq!(refused(u, NONE), Refused::Local, "{u}");
            assert_eq!(target(u, Local::Yes).unwrap().local.len(), 1, "{u}");
        }
        for u in [
            "http://169.254.169.254/latest/meta-data",
            "https://[fe80::1]/",
            "https://[fd00:ec2::254]/",
            "https://100.100.100.200/",
            "https://0.0.0.0/",
            "https://[::]/",
            "https://[::ffff:169.254.169.254]/",
            "https://[64:ff9b::a9fe:a9fe]/",
            "https://[2002:a9fe:a9fe::1]/",
            "https://224.0.0.1/",
        ] {
            assert!(matches!(refused(u, Local::Yes), Refused::No(_)), "{u}");
        }
    }

    #[test]
    fn a_yes_covers_the_network_it_was_given_for() {
        let yes: Vec<IpAddr> = vec!["192.168.1.20".parse().unwrap()];
        let to = |u: &str| target(u, Local::Near(&yes));
        assert!(to("https://192.168.1.77/x").is_ok());
        for u in [
            "https://192.168.2.20/x",
            "https://10.0.0.1/x",
            "http://127.0.0.1:8400/x",
            "https://[::1]/",
        ] {
            assert_eq!(to(u).unwrap_err(), Refused::Local, "{u}");
        }
        let here: Vec<IpAddr> = vec!["127.0.0.1".parse().unwrap()];
        assert!(target("http://127.0.0.2/", Local::Near(&here)).is_ok());
        assert!(target("https://10.0.0.1/", Local::Near(&here)).is_err());
    }

    #[test]
    fn only_plain_web_addresses_pass() {
        for u in [
            "ftp://1.1.1.1/",
            "file:///etc/passwd",
            "http://1.1.1.1/",
            "https://user:pw@1.1.1.1/",
            "https://1.1.1.1/#x",
            "https://1.1.1.1:0/",
            "nonsense",
            "https://no-such-host.invalid/",
        ] {
            assert!(matches!(refused(u, Local::Yes), Refused::No(_)), "{u}");
        }
        let t = target("https://1.1.1.1/topic", NONE).unwrap();
        assert_eq!((t.local.len(), t.addrs.len()), (0, 1));
    }
}

//! Explicit TLS 1.3 identities from host-local PEM files. Servers require
//! a verified peer certificate. Clients verify the server name or IP SAN.
use super::*;
use std::{path::Path, sync::Arc};
use tokio_rustls::{
    TlsAcceptor, TlsConnector,
    rustls::{
        ClientConfig, RootCertStore, ServerConfig,
        crypto::ring,
        pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject},
        server::WebPkiClientVerifier,
        version::TLS13,
    },
};

pub struct Identity {
    roots: RootCertStore,
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
}
impl Identity {
    pub fn load(dir: &Path) -> io::Result<Self> {
        let certs = |name: &str| -> io::Result<Vec<CertificateDer<'static>>> {
            CertificateDer::pem_file_iter(dir.join(name))
                .map_err(io::Error::other)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(io::Error::other)
        };
        let mut roots = RootCertStore::empty();
        for cert in certs("ca.pem")? {
            roots.add(cert).map_err(io::Error::other)?;
        }
        let chain = certs("cert.pem")?;
        if roots.is_empty() || chain.is_empty() {
            return Err(invalid("missing TLS certificate or trust root"));
        }
        let key = PrivateKeyDer::from_pem_file(dir.join("key.pem")).map_err(io::Error::other)?;
        Ok(Self { roots, chain, key })
    }
    pub(crate) fn duplicate(&self) -> Self {
        Self {
            chain: self.chain.clone(),
            key: self.key.clone_key(),
            roots: self.roots.clone(),
        }
    }
    pub(super) fn server(self) -> io::Result<TlsAcceptor> {
        let provider = Arc::new(ring::default_provider());
        let verifier =
            WebPkiClientVerifier::builder_with_provider(Arc::new(self.roots), provider.clone())
                .build()
                .map_err(io::Error::other)?;
        let mut cfg = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&TLS13])
            .map_err(io::Error::other)?
            .with_client_cert_verifier(verifier)
            .with_single_cert(self.chain, self.key)
            .map_err(io::Error::other)?;
        // Revalidate the certificate on every new session.
        cfg.send_tls13_tickets = 0;
        Ok(TlsAcceptor::from(Arc::new(cfg)))
    }
}
impl Channel {
    pub async fn connect_tls(
        addr: SocketAddr,
        identity: Identity,
        server_name: Option<&str>,
    ) -> io::Result<Self> {
        let name = match server_name {
            Some(dns) => ServerName::try_from(dns.to_owned()).map_err(io::Error::other)?,
            None => ServerName::from(addr.ip()),
        };
        let cfg = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
            .with_protocol_versions(&[&TLS13])
            .map_err(io::Error::other)?
            .with_root_certificates(identity.roots)
            .with_client_auth_cert(identity.chain, identity.key)
            .map_err(io::Error::other)?;
        let connector = TlsConnector::from(Arc::new(cfg));
        tokio::time::timeout(Duration::from_secs(5), async {
            let stream = TcpStream::connect(addr).await?;
            stream.set_nodelay(true)?;
            let secure = connector.connect(name, stream).await?;
            Ok(Self::new(secure, MAX_MESSAGE))
        })
        .await?
    }
}

//! Loopback integration harness for the shared Valkey port. No production listener.
use anyhow::{Context, Result, ensure};
use rustls::{ClientConfig, RootCertStore, ServerConfig};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject};
use serde::Deserialize;
use std::{collections::BTreeMap, net::Ipv4Addr, path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    io::copy_bidirectional,
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    time::timeout,
};
use tokio_rustls::{LazyConfigAcceptor, TlsConnector};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    port: u16,
    backend_name: String,
    identity: PathBuf,
}

struct Route {
    target: Target,
    public: Arc<ServerConfig>,
    backend: TlsConnector,
}

fn route(target: Target) -> Result<Route> {
    let dir = &target.identity;
    let certificate =
        |file: &str| CertificateDer::pem_file_iter(dir.join(file))?.collect::<Result<Vec<_>, _>>();
    let public = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            certificate("front.crt")?,
            PrivateKeyDer::from_pem_file(dir.join("front.key"))?,
        )?;
    let mut roots = RootCertStore::empty();
    for ca in certificate("ca.crt")? {
        roots.add(ca)?;
    }
    let backend = ClientConfig::builder()
        .with_root_certificates(roots)
        .with_client_auth_cert(
            certificate("client.crt")?,
            PrivateKeyDer::from_pem_file(dir.join("client.key"))?,
        )?;
    Ok(Route {
        target,
        public: Arc::new(public),
        backend: TlsConnector::from(Arc::new(backend)),
    })
}

async fn proxy(stream: TcpStream, routes: &BTreeMap<String, Route>) -> Result<()> {
    let (mut inbound, mut outbound) = timeout(Duration::from_secs(5), async {
        let hello = LazyConfigAcceptor::new(rustls::server::Acceptor::default(), stream).await?;
        let name = hello
            .client_hello()
            .server_name()
            .context("missing SNI")?
            .to_ascii_lowercase();
        let route = routes.get(&name).context("unregistered SNI")?;
        let inbound = hello.into_stream(route.public.clone()).await?;
        let server = ServerName::try_from(route.target.backend_name.clone())?;
        let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, route.target.port)).await?;
        let outbound = route.backend.connect(server, tcp).await?;
        Ok::<_, anyhow::Error>((inbound, outbound))
    })
    .await??;
    copy_bidirectional(&mut inbound, &mut outbound).await?;
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let file = std::env::args_os()
        .nth(1)
        .context("supply a test route file")?;
    let inputs: Vec<(String, Target)> = serde_json::from_slice(&std::fs::read(file)?)?;
    let mut routes = BTreeMap::new();
    for (host, target) in inputs {
        ensure!(
            vmotter_edge::valid_hostname(&host) && target.port != 0 && !host.contains(".private."),
            "invalid test endpoint"
        );
        ensure!(
            routes.insert(host, route(target)?).is_none(),
            "duplicate SNI"
        );
    }
    let routes = Arc::new(routes);
    let slots = Arc::new(Semaphore::new(64));
    let port = std::env::args()
        .nth(2)
        .map(|s| s.parse::<u16>())
        .transpose()?
        .unwrap_or(0);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    println!("{}", listener.local_addr()?.port());
    loop {
        let permit = slots.clone().acquire_owned().await?;
        let (stream, _) = listener.accept().await?;
        let routes = routes.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = proxy(stream, &routes).await {
                if !e
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::UnexpectedEof)
                {
                    eprintln!("connection ended: {e}");
                }
            }
        });
    }
}

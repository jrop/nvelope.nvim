//! Downloads files, and unpacks archives.
use crate::{Error, Result, bail};
use std::io::Read;
use std::path::Path;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

fn get(url: &str, token: Option<&str>) -> std::result::Result<Vec<u8>, String> {
    if let Some(path) = url.strip_prefix("file://") {
        let path = path.split('?').next().unwrap_or(path);
        return std::fs::read(path).map_err(|error| error.to_string());
    }
    // The certificates of the system, because a company can add its own there.
    let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
    let agent: Agent = Agent::config_builder().tls_config(tls).build().into();
    // GitHub refuses a request that names no client.
    let mut request = agent.get(url).header("User-Agent", "nvl");
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let mut body = Vec::new();
    let mut response = request.call().map_err(|error| error.to_string())?;
    response.body_mut().as_reader().read_to_end(&mut body).map_err(|error| error.to_string())?;
    Ok(body)
}

/// The content at `url`. `token` goes along as the bearer token.
pub fn fetch(url: &str, token: Option<&str>) -> Result<Vec<u8>> {
    get(url, token).map_err(|error| Error(format!("cannot download {url}: {error}")))
}

/// Unpacks the archive `name`, a `.tar.gz` or a `.zip`, into `dir`. Neither kind can write
/// outside it.
pub fn unpack(name: &str, content: &[u8], dir: &Path) -> Result<()> {
    let result = if name.ends_with(".zip") {
        let archive = zip::ZipArchive::new(std::io::Cursor::new(content));
        archive.and_then(|mut archive| archive.extract(dir)).map_err(|error| error.to_string())
    } else {
        tar::Archive::new(flate2::read::GzDecoder::new(content)).unpack(dir).map_err(|error| error.to_string())
    };
    if let Err(error) = result {
        bail!("cannot extract {name}: {error}");
    }
    Ok(())
}

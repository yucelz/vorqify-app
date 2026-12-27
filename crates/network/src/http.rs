//! Requests to web servers.

use std::sync::{Arc, Once};
use std::time::Duration;

use anyhow::{Result, bail};
use reqwest::{Client, ClientBuilder, Url, redirect::Policy};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// A client for this address, which must be https, except on this computer. It
/// follows no redirects.
///
/// Make a new one for each request: a changed network can leave an old client with
/// a dead connection.
pub fn client(url: &Url) -> Result<ClientBuilder> {
    static ENCRYPTION: Once = Once::new();
    ENCRYPTION.call_once(|| {
        // Fails only if somebody else was faster, which is just as good.
        let _ = Arc::unwrap_or_clone(iroh_relay::tls::default_provider()).install_default();
    });
    if !is_safe(url) {
        bail!("{url} is not https");
    }
    let client = Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(Policy::none());
    Ok(if is_here(url) {
        client.no_proxy()
    } else {
        client
    })
}

/// Nobody on the way can read or change what comes from there.
pub fn is_safe(url: &Url) -> bool {
    url.scheme() == "https" || is_here(url)
}

fn is_here(url: &Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
}

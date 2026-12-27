//! Asks vorqify-server for the list of members, again and again.

use std::sync::{Arc, Once};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use reqwest::{Client, Url, redirect::Policy};
use serde::Deserialize;
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::sleep;
use vorqify_network::members::{ListRequest, MemberList, SignedList};
use vorqify_network::{PublicKey, SecretKey};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The server may wait about 20 seconds with its answer.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(40);
const FIRST_RETRY: Duration = Duration::from_millis(500);
const LAST_RETRY: Duration = Duration::from_secs(10);
const MAX_ANSWER: usize = 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
pub struct Server {
    /// Where to ask. Must be https, except on this computer.
    pub url: Url,
    /// Lists must be signed with this key.
    pub key: PublicKey,
}

/// Send every new list to `lists`, until nobody listens.
pub async fn follow(server: Server, me: SecretKey, lists: UnboundedSender<MemberList>) {
    let (mut last, mut retry) = (0, FIRST_RETRY);
    let mut reported = String::new();
    while !lists.is_closed() {
        match ask(&server, &me, last).await {
            Ok(list) => {
                last = list.number;
                retry = FIRST_RETRY;
                reported.clear();
                if lists.send(list).is_err() {
                    return;
                }
                sleep(FIRST_RETRY).await; // never ask in a tight loop
            }
            Err(error) => {
                let text = format!("{error:#}");
                if text != reported {
                    eprintln!("No new list of members: {text}");
                    reported = text;
                }
                sleep(retry).await;
                retry = (retry * 2).min(LAST_RETRY);
            }
        }
    }
}

async fn ask(server: &Server, me: &SecretKey, after: u64) -> Result<MemberList> {
    let request = ListRequest::new(me, after, SystemTime::now());
    let mut answer = client(&server.url)?
        .post(server.url.clone())
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&request)?)
        .send()
        .await
        .context("the server does not answer")?;
    if !answer.status().is_success() {
        bail!("the server says {}", answer.status());
    }
    let mut data = Vec::new();
    while let Some(piece) = answer.chunk().await? {
        data.extend_from_slice(&piece);
        if data.len() > MAX_ANSWER {
            bail!("the answer is too long");
        }
    }
    let signed: SignedList = serde_json::from_slice(&data).context("this is not a list")?;
    let list = signed.open(&server.key, SystemTime::now())?;
    if list.number <= after {
        bail!("the server sent an old list again");
    }
    Ok(list)
}

/// A new one each time, so that a changed network cannot leave us with a dead
/// connection.
fn client(url: &Url) -> Result<Client> {
    static ENCRYPTION: Once = Once::new();
    ENCRYPTION.call_once(|| {
        // Fails only if somebody else was faster, which is just as good.
        let _ = Arc::unwrap_or_clone(iroh_relay::tls::default_provider()).install_default();
    });
    let here = matches!(url.host_str(), Some("127.0.0.1" | "[::1]"));
    if url.scheme() != "https" && !here {
        bail!("{url} is not https");
    }
    let mut client = Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(ANSWER_TIMEOUT)
        .redirect(Policy::none());
    if here {
        client = client.no_proxy();
    }
    Ok(client.build()?)
}

//! Talks to vorqify-server: asks for the list of members, again and again, and sends
//! reports.

use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail};
use reqwest::{Client, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;
use tokio::time::sleep;
use vorqify_network::http;
use vorqify_network::members::{ListRequest, MemberList, SignedList};
use vorqify_network::orders::{Order, Report, Signed};
use vorqify_network::{PublicKey, SecretKey};

/// The server may wait about 20 seconds with its answer.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(40);
const FIRST_RETRY: Duration = Duration::from_millis(500);
const LAST_RETRY: Duration = Duration::from_secs(10);
/// Short problems are normal, for example until the server has listed a new computer.
const PATIENCE: Duration = Duration::from_secs(5);
/// A question can have long files in it.
const MAX_ANSWER: usize = 4 * 1024 * 1024;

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
    let (mut reported, mut failing_since) = (String::new(), None);
    while !lists.is_closed() {
        match ask(&server, &me, last).await {
            Ok(list) => {
                last = list.number;
                retry = FIRST_RETRY;
                reported.clear();
                failing_since = None;
                if lists.send(list).is_err() {
                    return;
                }
                sleep(FIRST_RETRY).await; // never ask in a tight loop
            }
            Err(error) => {
                let text = format!("{error:#}");
                let since = *failing_since.get_or_insert_with(Instant::now);
                if text != reported && since.elapsed() > PATIENCE {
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
    let signed: SignedList = post(&server.url, &request).await?;
    let list = signed.open(&server.key, SystemTime::now())?;
    if list.number <= after {
        bail!("the server sent an old list again");
    }
    Ok(list)
}

/// Tell the server how we are. It answers with an order.
pub async fn report(
    server: &Url,
    server_key: &PublicKey,
    me: &SecretKey,
    report: &Report,
) -> Result<Order> {
    let signed: Signed = post(&server.join("report")?, &report.sign(me)?).await?;
    Order::open(&signed, server_key, &me.public(), SystemTime::now())
}

pub async fn post<T: DeserializeOwned>(url: &Url, content: &impl Serialize) -> Result<T> {
    post_with(&client(url)?, url, content).await
}

/// For several requests, one shortly after the other.
pub fn client(url: &Url) -> Result<Client> {
    Ok(http::client(url)?.timeout(ANSWER_TIMEOUT).build()?)
}

pub async fn post_with<T: DeserializeOwned>(
    client: &Client,
    url: &Url,
    content: &impl Serialize,
) -> Result<T> {
    let mut answer = client
        .post(url.clone())
        .header("content-type", "application/json")
        .body(serde_json::to_vec(content)?)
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
    serde_json::from_slice(&data).context("the answer of the server makes no sense")
}

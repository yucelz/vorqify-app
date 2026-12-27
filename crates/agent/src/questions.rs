//! Takes questions from vorqify-server, if we hold the first part, and sends the
//! answers of our engine back. The text is never saved or shown.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc::{Sender, UnboundedReceiver, UnboundedSender, channel, unbounded_channel};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use vorqify_network::members::seconds;
use vorqify_network::questions::{
    Fetch, MOST_TEXT, Progress, Question, Reply, SILENT_AFTER, UPDATE_EVERY, Update,
};
use vorqify_network::{SecretKey, http};

use crate::engine::model_name;
use crate::server;

const FIRST_RETRY: Duration = Duration::from_millis(500);
const LAST_RETRY: Duration = Duration::from_secs(10);
/// Short problems are normal, for example until the server knows that we are ready.
const PATIENCE: Duration = Duration::from_secs(5);
/// One word is a few letters, so a longer line is not from a working engine.
const LONGEST_LINE: usize = 1024 * 1024;

/// What the engine says.
enum Piece {
    /// One token.
    Text(String),
    End(Progress),
}

/// Answer every question that the server has for us. When `leave` becomes true, finish
/// the running answers and return.
pub async fn serve(
    server: Url,
    me: SecretKey,
    engine: SocketAddr,
    mut leave: watch::Receiver<bool>,
) {
    // Every running answer holds a sender.
    let (running, mut finished) = channel::<()>(1);
    tokio::select! {
        () = answer_all(server, me, engine, &running) => {}
        // The server gives a question that we miss here to another computer.
        Ok(_) = leave.wait_for(|leave| *leave) => {}
    }
    drop(running);
    finished.recv().await;
}

async fn answer_all(server: Url, me: SecretKey, engine: SocketAddr, running: &Sender<()>) {
    let (mut retry, mut reported) = (FIRST_RETRY, false);
    let mut failing_since = None;
    loop {
        let started = Instant::now();
        match fetch(&server, &me).await {
            Ok(question) => {
                (retry, reported, failing_since) = (FIRST_RETRY, false, None);
                if let Some(question) = question {
                    // It ends by itself when the engine stops.
                    let answer = answer(server.clone(), me.clone(), engine, question);
                    let running = running.clone();
                    tokio::spawn(async move {
                        answer.await;
                        drop(running);
                    });
                } else if started.elapsed() < FIRST_RETRY {
                    sleep(FIRST_RETRY).await; // never ask in a tight loop
                }
            }
            Err(error) => {
                let since = *failing_since.get_or_insert_with(Instant::now);
                if !reported && since.elapsed() > PATIENCE {
                    eprintln!("Cannot get questions: {error:#}");
                    reported = true;
                }
                sleep(retry).await;
                retry = (retry * 2).min(LAST_RETRY);
            }
        }
    }
}

async fn fetch(server: &Url, me: &SecretKey) -> Result<Option<Question>> {
    let (key, time) = (me.public(), seconds(SystemTime::now()));
    let request = Fetch { key, time }.sign(me)?;
    server::post(&server.join("question")?, &request).await
}

async fn answer(server: Url, me: SecretKey, engine: SocketAddr, question: Question) {
    let id = question.id.clone();
    let (pieces, said) = unbounded_channel();
    let mut work = JoinSet::new(); // ends with this function
    work.spawn(async move {
        let end = ask(engine, &question, &pieces).await;
        let end = end.unwrap_or_else(|error| {
            eprintln!("The engine could not finish an answer: {error:#}");
            Progress::Lost
        });
        let _ = pieces.send(Piece::End(end)); // fails if nobody waits any more
    });
    if let Err(error) = pass_on(&server, &me, id, said).await {
        eprintln!("Cannot send an answer: {error:#}");
    }
}

/// Send the words to the server, until the end or until nobody wants them.
async fn pass_on(
    server: &Url,
    me: &SecretKey,
    question: String,
    mut said: UnboundedReceiver<Piece>,
) -> Result<()> {
    let url = server.join("answer")?;
    let mut client = server::client(&url)?;
    let mut waiting = VecDeque::new();
    // The first one is empty: we have the question.
    let mut update = Update {
        key: me.public(),
        time: 0,
        question,
        number: 0,
        text: String::new(),
        tokens: 0,
        state: Progress::Working,
    };
    loop {
        if !send(&mut client, &url, me, &mut update).await? || update.state != Progress::Working {
            return Ok(());
        }
        update.number += 1;
        update.text.clear();
        update.tokens = 0;
        if waiting.is_empty() {
            match timeout(UPDATE_EVERY, said.recv()).await {
                Ok(piece) => waiting.extend(piece),
                Err(_) => continue, // still working
            }
        }
        while let Ok(piece) = said.try_recv() {
            waiting.push_back(piece);
        }
        while let Some(piece) = waiting.pop_front() {
            match piece {
                Piece::Text(text) if update.text.len() + text.len() <= MOST_TEXT => {
                    update.text += &text;
                    update.tokens += 1;
                }
                Piece::Text(text) if text.len() > MOST_TEXT => update.state = Progress::Lost,
                Piece::Text(_) => {
                    waiting.push_front(piece); // in the next update
                    break;
                }
                // The server throws away what comes with the state `lost`. So the words
                // go first.
                Piece::End(Progress::Lost) if !update.text.is_empty() => {
                    waiting.push_front(piece);
                    break;
                }
                Piece::End(state) => update.state = state,
            }
        }
    }
}

/// Returns whether the server wants more. A short problem on the way does no harm.
async fn send(client: &mut Client, url: &Url, me: &SecretKey, update: &mut Update) -> Result<bool> {
    let start = Instant::now();
    loop {
        update.time = seconds(SystemTime::now());
        let signed = update.sign(me)?;
        let sent = server::post_with::<Reply>(client, url, &signed);
        match timeout(SILENT_AFTER, sent).await {
            Ok(Ok(reply)) => return Ok(reply.go_on),
            // By now, another computer has the question.
            Ok(Err(error)) if start.elapsed() > SILENT_AFTER => return Err(error),
            Err(_) => bail!("the server does not answer"),
            Ok(Err(_)) => sleep(Duration::from_millis(200)).await,
        }
        *client = server::client(url)?; // the network may have changed
    }
}

/// Ask our engine. Returns how the answer ended.
async fn ask(
    engine: SocketAddr,
    question: &Question,
    pieces: &UnboundedSender<Piece>,
) -> Result<Progress> {
    #[derive(Deserialize)]
    struct Line {
        #[serde(default)]
        choices: Vec<Choice>,
        error: Option<serde::de::IgnoredAny>,
    }
    #[derive(Deserialize)]
    struct Choice {
        text: Option<String>,
        finish_reason: Option<String>,
    }
    let url: Url = format!("http://{engine}/v1/completions").parse()?;
    let body = json!({
        "model": model_name(engine).await?,
        "prompt": question.prompt,
        "max_tokens": question.max_tokens,
        "temperature": question.temperature,
        "stream": true,
    });
    let client: Client = http::client(&url)?.build()?;
    let request = client.post(url).header("content-type", "application/json");
    let mut answer = request.body(body.to_string()).send().await?;
    match answer.status().as_u16() {
        200 => {}
        400 | 413 | 422 => return Ok(Progress::Refused),
        status => bail!("it says {status}"),
    }
    let mut end = Progress::Finished;
    let mut rest = Vec::new();
    while let Some(bytes) = answer.chunk().await? {
        for part in bytes.split_inclusive(|&byte| byte == b'\n') {
            rest.extend_from_slice(part);
            if rest.len() > LONGEST_LINE {
                bail!("its answer makes no sense");
            }
            if !part.ends_with(b"\n") {
                continue;
            }
            let line = std::mem::take(&mut rest);
            let Some(data) = line.strip_prefix(b"data:") else {
                continue;
            };
            let data = data.trim_ascii();
            if data == b"[DONE]" {
                return Ok(end);
            }
            // The error must not repeat the text.
            let line: Line = serde_json::from_slice(data)
                .ok()
                .context("its answer makes no sense")?;
            if line.error.is_some() {
                bail!("it stopped in the middle");
            }
            for choice in line.choices {
                if let Some(text) = choice.text.filter(|text| !text.is_empty()) {
                    pieces.send(Piece::Text(text))?;
                }
                if choice.finish_reason.as_deref() == Some("length") {
                    end = Progress::Full;
                }
            }
        }
    }
    bail!("its answer was cut off")
}

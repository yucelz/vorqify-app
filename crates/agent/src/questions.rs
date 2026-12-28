//! Takes questions from vorqify-server, if we hold the first part, and sends the
//! answers of our engine back. The text is never saved or shown.

use std::collections::{BTreeSet, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc::{Sender, UnboundedReceiver, UnboundedSender, channel, unbounded_channel};
use tokio::sync::{Mutex, oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use vorqify_network::members::seconds;
use vorqify_network::questions::{
    Fetch, MOST_TEXT, Progress, Question, Reply, SILENT_AFTER, UPDATE_EVERY, Update,
};
use vorqify_network::{SecretKey, http};

use crate::engine::model_name;
use crate::router::Status;
use crate::server;

const FIRST_RETRY: Duration = Duration::from_millis(500);
const LAST_RETRY: Duration = Duration::from_secs(10);
/// Short problems are normal, for example until the server knows that we are ready.
const PATIENCE: Duration = Duration::from_secs(5);
/// So long the router may take to show a new question.
const APPEARS_WITHIN: Duration = Duration::from_secs(20);
/// One word is a few letters, so a longer line is not from a working engine.
const LONGEST_LINE: usize = 1024 * 1024;

/// What the engine says.
enum Piece {
    /// One token.
    Text(String),
    /// It has read so many tokens of the question.
    Read(u32),
    End(Progress),
}

/// Finds out which computers work on an answer. The engine does not tell us which question
/// of the router is which of the server, so we start one after the other, and look which
/// new one the router shows.
#[derive(Clone)]
struct Paths {
    router: watch::Receiver<Status>,
    /// Tells the router which member the next question goes through.
    through: watch::Sender<Option<String>>,
    starting: Arc<Mutex<()>>,
}

impl Paths {
    /// Start the work, and send the path to `path` whenever it changes, until the work ends.
    async fn follow(
        mut self,
        path: watch::Sender<Vec<String>>,
        through: Option<String>,
        start: impl FnOnce(),
    ) {
        let number = {
            let _only_one = self.starting.lock().await;
            let numbers = |status: &Status| -> BTreeSet<u64> {
                status.questions.iter().map(|q| q.request).collect()
            };
            let before = numbers(&self.router.borrow_and_update());
            self.through.send_replace(through);
            start();
            let new = self.router.wait_for(|now| !numbers(now).is_subset(&before));
            match timeout(APPEARS_WITHIN, new).await {
                Ok(Ok(now)) => {
                    let mut new = numbers(&now)
                        .difference(&before)
                        .copied()
                        .collect::<Vec<_>>();
                    // Two at once must not happen. If so, nobody knows which is ours.
                    if new.len() == 1 { new.pop() } else { None }
                }
                _ => None,
            }
        };
        let Some(number) = number else { return };
        loop {
            {
                let now = self.router.borrow_and_update();
                if let Some(ours) = now.questions.iter().find(|q| q.request == number) {
                    path.send_if_modified(|path| {
                        let differs = *path != ours.path && !ours.path.is_empty();
                        if differs {
                            path.clone_from(&ours.path);
                        }
                        differs
                    });
                }
            }
            if self.router.changed().await.is_err() {
                return;
            }
        }
    }
}

/// Answer every question that the server has for us. When `leave` becomes true, finish
/// the running answers and return.
pub async fn serve(
    server: Url,
    me: SecretKey,
    engine: SocketAddr,
    router: watch::Receiver<Status>,
    through: watch::Sender<Option<String>>,
    mut leave: watch::Receiver<bool>,
) {
    let paths = Paths {
        router,
        through,
        starting: Arc::default(),
    };
    // Every running answer holds a sender.
    let (running, mut finished) = channel::<()>(1);
    tokio::select! {
        () = answer_all(server, me, engine, paths, &running) => {}
        // The server gives a question that we miss here to another computer.
        Ok(_) = leave.wait_for(|leave| *leave) => {}
    }
    drop(running);
    finished.recv().await;
}

async fn answer_all(
    server: Url,
    me: SecretKey,
    engine: SocketAddr,
    paths: Paths,
    running: &Sender<()>,
) {
    let (mut retry, mut reported) = (FIRST_RETRY, false);
    let mut failing_since = None;
    let mut group = paths.router.clone();
    loop {
        // We take no question if we reach nobody for one of the parts.
        if group.wait_for(|now| now.complete).await.is_err() {
            return;
        }
        let started = Instant::now();
        let fetched = tokio::select! {
            fetched = fetch(&server, &me) => fetched,
            Ok(_) = group.wait_for(|now| !now.complete) => continue,
        };
        match fetched {
            Ok(question) => {
                (retry, reported, failing_since) = (FIRST_RETRY, false, None);
                if let Some(question) = question {
                    // It ends by itself when the engine stops.
                    let answer =
                        answer(server.clone(), me.clone(), engine, paths.clone(), question);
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

async fn answer(server: Url, me: SecretKey, engine: SocketAddr, paths: Paths, question: Question) {
    let id = question.id.clone();
    let (pieces, said) = unbounded_channel();
    let (start, started) = oneshot::channel();
    let path = watch::Sender::new(Vec::new());
    let shown = path.subscribe();
    let mut work = JoinSet::new(); // ends with this function
    let through = question.through.clone();
    work.spawn(paths.follow(path, through, || _ = start.send(())));
    work.spawn(async move {
        let _ = started.await;
        let end = ask(engine, &question, &pieces).await;
        let end = end.unwrap_or_else(|error| {
            eprintln!("The engine could not finish an answer: {error:#}");
            Progress::Lost
        });
        let _ = pieces.send(Piece::End(end)); // fails if nobody waits any more
    });
    if let Err(error) = pass_on(&server, &me, id, said, shown).await {
        eprintln!("Cannot send an answer: {error:#}");
    }
}

/// Send the words to the server, until the end or until nobody wants them.
async fn pass_on(
    server: &Url,
    me: &SecretKey,
    question: String,
    mut said: UnboundedReceiver<Piece>,
    path: watch::Receiver<Vec<String>>,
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
        read: 0,
        path: Vec::new(),
        state: Progress::Working,
    };
    loop {
        if !send(&mut client, &url, me, &mut update).await? || update.state != Progress::Working {
            return Ok(());
        }
        update.number += 1;
        update.text.clear();
        (update.tokens, update.read) = (0, 0);
        update.path.clear();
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
                Piece::Read(tokens) => update.read = tokens,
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
        update.path.clone_from(&path.borrow());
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
        usage: Option<Usage>,
        error: Option<serde::de::IgnoredAny>,
    }
    #[derive(Deserialize)]
    struct Usage {
        prompt_tokens: u32,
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
        "stream_options": { "include_usage": true },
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
            if let Some(usage) = line.usage {
                pieces.send(Piece::Read(usage.prompt_tokens))?;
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

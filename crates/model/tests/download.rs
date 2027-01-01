//! Splits a small made-up model and downloads parts of it from a web server on this
//! computer, which can be told to misbehave.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use vorqify_model::{Engine, SignedModel, SplitModel, download, prepare, publish};
use vorqify_network::SecretKey;

const MB: usize = 1024 * 1024;
/// Name, size, and the parts that need it.
const TENSORS: [(&str, usize, &[usize]); 5] = [
    ("words", 3 * MB, &[0, 2]),
    ("first", 20 * MB, &[0]),
    ("second", 9 * MB, &[1]),
    ("nobody", 5 * MB, &[]),
    ("third", 100, &[2]),
];

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("vorqify-model-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn text(file: &mut Vec<u8>, text: &str) {
    file.extend((text.len() as u64).to_le_bytes());
    file.extend(text.as_bytes());
}

fn made_up_model() -> Vec<u8> {
    let mut file = b"GGUF".to_vec();
    file.extend(3_u32.to_le_bytes());
    file.extend((TENSORS.len() as u64).to_le_bytes());
    file.extend(3_u64.to_le_bytes());
    text(&mut file, "general.name");
    file.extend(8_u32.to_le_bytes());
    text(&mut file, "made up");
    text(&mut file, "tokens"); // a list of two texts
    file.extend(9_u32.to_le_bytes());
    file.extend(8_u32.to_le_bytes());
    file.extend(2_u64.to_le_bytes());
    text(&mut file, "a");
    text(&mut file, "b");
    text(&mut file, "general.alignment");
    file.extend(4_u32.to_le_bytes());
    file.extend(64_u32.to_le_bytes());
    let mut start = 0_u64;
    for (name, size, _) in TENSORS {
        text(&mut file, name);
        file.extend(1_u32.to_le_bytes());
        file.extend((size as u64).to_le_bytes());
        file.extend(24_u32.to_le_bytes());
        file.extend(start.to_le_bytes());
        start += size.next_multiple_of(64) as u64;
    }
    file.resize(file.len().next_multiple_of(64), 0);
    let mut number = 1_u32;
    for (_, size, _) in TENSORS {
        for _ in 0..size.next_multiple_of(64) / 4 {
            number = number.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            file.extend(number.to_le_bytes());
        }
    }
    file
}

/// Where a tensor is in the file.
fn place(file: &[u8], name: &str) -> std::ops::Range<usize> {
    let sizes = || TENSORS.iter().map(|(_, size, _)| size.next_multiple_of(64));
    let i = TENSORS.iter().position(|t| t.0 == name).unwrap();
    let start = file.len() - sizes().sum::<usize>() + sizes().take(i).sum::<usize>();
    start..start + TENSORS[i].1
}

fn split(folder: &Folder, file: &[u8], server: &Server) -> SplitModel {
    let path = folder.join("whole.gguf");
    std::fs::write(&path, file).unwrap();
    for part in 0..3 {
        let needs = TENSORS.iter().filter(|(_, _, parts)| parts.contains(&part));
        let settings = json!({
            "source_model_bytes": file.len(),
            "model_path": "/home/somebody/whole.gguf",
            "source_model_path": "/home/somebody/whole.gguf",
            "resident_tensor_names": needs.map(|t| t.0).collect::<Vec<_>>(),
            "layer_start": part,
        });
        let path = folder.join(&format!("stage-{part}.json"));
        std::fs::write(path, settings.to_string()).unwrap();
    }
    let engine = Engine {
        version: "1".into(),
        builds: BTreeMap::new(),
    };
    prepare(
        &path,
        Some(&folder.0),
        "made up",
        server.url(),
        1000,
        engine,
    )
    .unwrap()
}

#[derive(Default)]
struct Behaviour {
    /// Close the connection after this many bytes, if it is not 0.
    cut_after: AtomicUsize,
    /// Answer this many requests with "too busy".
    busy: AtomicUsize,
    ignores_ranges: AtomicUsize,
    requests: AtomicUsize,
    sent: AtomicU64,
}

struct Server {
    port: u16,
    file: Arc<Mutex<Vec<u8>>>,
    behaviour: Arc<Behaviour>,
}

impl Server {
    async fn start(file: Vec<u8>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let file = Arc::new(Mutex::new(file));
        let behaviour = Arc::new(Behaviour::default());
        let (shared, how) = (file.clone(), behaviour.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let file = shared.lock().unwrap().clone();
                let how = how.clone();
                tokio::spawn(async move { answer(stream, &file, &how).await });
            }
        });
        Self {
            port,
            file,
            behaviour,
        }
    }

    fn url<T: std::str::FromStr<Err: std::fmt::Debug>>(&self) -> T {
        let url = format!("http://127.0.0.1:{}/model.gguf", self.port);
        url.parse().unwrap()
    }

    fn sent(&self) -> u64 {
        self.behaviour.sent.swap(0, Ordering::SeqCst)
    }
}

async fn answer(stream: TcpStream, file: &[u8], how: &Behaviour) -> std::io::Result<()> {
    let mut stream = BufReader::new(stream);
    let mut range = 0..file.len();
    loop {
        let mut line = String::new();
        stream.read_line(&mut line).await?;
        if line.trim().is_empty() {
            break;
        }
        if let Some(asked) = line.to_lowercase().trim().strip_prefix("range: bytes=") {
            let (start, end) = asked.split_once('-').unwrap();
            range = start.parse().unwrap()..end.parse::<usize>().unwrap() + 1;
        }
    }
    how.requests.fetch_add(1, Ordering::SeqCst);
    if how.busy.load(Ordering::SeqCst) > 0 {
        how.busy.fetch_sub(1, Ordering::SeqCst);
        let busy = b"HTTP/1.1 503 Busy\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
        return stream.write_all(busy).await;
    }
    let status = if how.ignores_ranges.load(Ordering::SeqCst) == 1 {
        range = 0..file.len();
        "200 OK"
    } else {
        "206 Partial Content"
    };
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\ncontent-range: bytes {}-{}/{}\r\n\
         connection: close\r\n\r\n",
        range.len(),
        range.start,
        range.end - 1,
        file.len()
    );
    stream.write_all(head.as_bytes()).await?;
    let mut bytes = &file[range];
    let cut = how.cut_after.load(Ordering::SeqCst);
    if cut > 0 {
        bytes = &bytes[..cut.min(bytes.len())];
    }
    stream.write_all(bytes).await?;
    how.sent.fetch_add(bytes.len() as u64, Ordering::SeqCst);
    stream.shutdown().await
}

/// Everything the part needs is right, and everything else is empty.
fn check(path: &Path, whole: &[u8], part: usize) {
    let file = std::fs::read(path).unwrap();
    assert_eq!(file.len(), whole.len());
    let header = place(whole, "words").start;
    assert!(file[..header] == whole[..header]);
    for (name, _, parts) in TENSORS {
        let place = place(whole, name);
        if parts.contains(&part) {
            assert!(file[place.clone()] == whole[place], "{name} is wrong");
        } else {
            assert!(file[place].iter().all(|b| *b == 0), "{name} is there");
        }
    }
}

async fn get(model: &SplitModel, part: usize, path: &Path) -> anyhow::Result<()> {
    download(&model.file, &model.parts[part].pieces, path, |_, _| {}).await
}

#[tokio::test]
async fn every_part_is_downloaded_alone() {
    let folder = Folder::new("alone");
    let whole = made_up_model();
    let server = Server::start(whole.clone()).await;
    let model = split(&folder, &whole, &server);
    for part in 0..3 {
        let path = folder.join(&format!("new/part-{part}.gguf"));
        let mut last = (0, 1);
        download(
            &model.file,
            &model.parts[part].pieces,
            &path,
            |done, total| last = (done, total),
        )
        .await
        .unwrap();
        check(&path, &whole, part);
        let size = model.file.size_of(&model.parts[part].pieces);
        assert_eq!(model.parts[part].memory, size + 1000);
        assert_eq!(last, (size, size));
        assert_eq!(server.sent(), size);
        // The second time, everything is there.
        get(&model, part, &path).await.unwrap();
        assert_eq!(server.sent(), 0);
    }
    let settings = &model.parts[1].engine_settings;
    assert_eq!(settings["layer_start"], 1);
    assert!(!settings.contains_key("model_path") && !settings.contains_key("source_model_path"));
}

#[cfg(unix)]
#[tokio::test]
async fn empty_places_take_no_space() {
    use std::os::unix::fs::MetadataExt;
    let folder = Folder::new("space");
    let whole = made_up_model();
    let server = Server::start(whole.clone()).await;
    let model = split(&folder, &whole, &server);
    let path = folder.join("part-2.gguf");
    get(&model, 2, &path).await.unwrap();
    let used = std::fs::metadata(&path).unwrap().blocks() * 512;
    assert!(used < 4 * MB as u64, "{used} bytes");
}

#[tokio::test]
async fn it_continues_after_a_break() {
    let folder = Folder::new("break");
    let whole = made_up_model();
    let server = Server::start(whole.clone()).await;
    let model = split(&folder, &whole, &server);
    let path = folder.join("part-0.gguf");

    // The program stops in the middle.
    let middle = tokio::sync::Notify::new();
    let work = download(&model.file, &model.parts[0].pieces, &path, |done, _| {
        if done > 9 * MB as u64 {
            middle.notify_one();
        }
    });
    tokio::select! {
        biased;
        () = middle.notified() => {}
        _ = work => panic!("it was not stopped"),
    }

    // The connection breaks again and again, and the server is busy in between.
    server.behaviour.cut_after.store(10 * MB, Ordering::SeqCst);
    server.behaviour.busy.store(2, Ordering::SeqCst);
    get(&model, 0, &path).await.unwrap();
    check(&path, &whole, 0);
    assert!(server.behaviour.requests.load(Ordering::SeqCst) >= 5);
}

#[tokio::test]
async fn damage_is_repaired() {
    let folder = Folder::new("damage");
    let whole = made_up_model();
    let server = Server::start(whole.clone()).await;
    let model = split(&folder, &whole, &server);
    let path = folder.join("part-1.gguf");
    get(&model, 1, &path).await.unwrap();
    server.sent();
    let mut file = std::fs::read(&path).unwrap();
    file[place(&whole, "second").end - 1] ^= 1;
    std::fs::write(&path, file).unwrap();
    get(&model, 1, &path).await.unwrap();
    check(&path, &whole, 1);
    assert!(server.sent() <= 8 * MB as u64, "only the damaged piece");
}

#[tokio::test]
async fn a_changed_file_is_refused() {
    let folder = Folder::new("changed");
    let whole = made_up_model();
    let server = Server::start(whole.clone()).await;
    let model = split(&folder, &whole, &server);
    let path = folder.join("part-1.gguf");
    let wrong = place(&whole, "second").start + 5;
    server.file.lock().unwrap()[wrong] ^= 1;
    let error = get(&model, 1, &path).await.unwrap_err().to_string();
    assert!(error.contains("has changed"), "{error}");
    let place = place(&whole, "second");
    let piece = place.start..place.start + MB;
    let file = std::fs::read(&path).unwrap();
    assert!(file[piece].iter().all(|b| *b == 0), "wrong data was kept");

    server.file.lock().unwrap().push(0);
    let error = get(&model, 1, &path).await.unwrap_err().to_string();
    assert!(error.contains("is not the file"), "{error}");
}

#[tokio::test]
async fn a_server_that_sends_everything_is_refused() {
    let folder = Folder::new("everything");
    let whole = made_up_model();
    let server = Server::start(whole.clone()).await;
    let model = split(&folder, &whole, &server);
    server.behaviour.ignores_ranges.store(1, Ordering::SeqCst);
    let path = folder.join("part-1.gguf");
    let error = get(&model, 1, &path).await.unwrap_err().to_string();
    assert!(error.contains("200 OK"), "{error}");
    assert_eq!(server.behaviour.requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_whole_file_is_downloaded() {
    let folder = Folder::new("whole");
    let whole = made_up_model();
    let server = Server::start(whole.clone()).await;
    let path = folder.join("whole.gguf");
    std::fs::write(&path, &whole).unwrap();
    let file = publish(&path, server.url()).unwrap();
    let copy = folder.join("copy");
    download(&file, &file.all_pieces(), &copy, |_, _| {})
        .await
        .unwrap();
    assert!(std::fs::read(copy).unwrap() == whole);
}

#[tokio::test]
async fn only_our_signature_counts() {
    let folder = Folder::new("signature");
    let whole = made_up_model();
    let server = Server::start(whole.clone()).await;
    let model = split(&folder, &whole, &server);
    let (ours, other) = (SecretKey::generate(), SecretKey::generate());
    let signed = SignedModel::sign(&model, &ours).unwrap();
    assert_eq!(signed.open(&ours.public()).unwrap(), model);
    assert!(signed.open(&other.public()).is_err());
    let text = serde_json::to_string(&signed).unwrap();
    let changed: SignedModel = serde_json::from_str(&text.replace("made up", "made in")).unwrap();
    assert!(changed.open(&ours.public()).is_err());

    // Descriptions that make no sense are not signed.
    let mut wrong = model.clone();
    wrong.parts[0].pieces.push(10_000);
    assert!(SignedModel::sign(&wrong, &ours).is_err());
    let mut wrong = model.clone();
    wrong.file.pieces[1].start = 0;
    assert!(SignedModel::sign(&wrong, &ours).is_err());
    let mut wrong = model;
    wrong.file.size = 10;
    assert!(SignedModel::sign(&wrong, &ours).is_err());
}

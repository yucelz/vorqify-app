//! Keeps the data of running questions in encrypted files instead of in memory.
//!
//! The router must be able to send a whole conversation again when a computer
//! leaves. For a big model that is hundreds of megabytes, and members share their
//! GPU, not their memory. So big pieces are written to a file at once, and read
//! again one by one when somebody takes them.
//!
//! The key is made at every start and never written down. A file that stays behind
//! after a crash or a power cut cannot be read by anybody.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result, anyhow};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use vorqify_router::{Data, Event, LinkId, LinkMessage, RunId, Stored};

/// Smaller pieces stay in memory.
const SMALL: usize = 512;
const ENDING: &str = "saved";

/// Who the data belongs to. Each has its own file, so that it can go early.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Owner {
    /// From our engine. Kept until the question ends.
    Run(RunId),
    /// From another member. Kept until our engine has taken it.
    Link(LinkId),
}

pub struct SavedData {
    folder: PathBuf,
    secret: Arc<Secret>,
    files: BTreeMap<Owner, Arc<SavedFile>>,
    warned: bool,
}

struct Secret {
    key: LessSafeKey,
    /// No number may be used twice with the same key.
    used: AtomicU64,
}

/// Deleted when nobody needs any piece of it.
struct SavedFile {
    path: PathBuf,
    file: Mutex<File>,
}

struct Piece {
    file: Arc<SavedFile>,
    secret: Arc<Secret>,
    number: u64,
    start: u64,
    /// Without the encryption.
    size: usize,
}

impl SavedData {
    /// Use this folder, and delete what an earlier run has left there.
    pub fn new(folder: &Path) -> Result<Self> {
        let problem = || format!("cannot use the folder {}", folder.display());
        create_folder(folder).with_context(problem)?;
        for entry in std::fs::read_dir(folder).with_context(problem)? {
            let path = entry.with_context(problem)?.path();
            if path.extension().is_some_and(|e| e == ENDING) {
                std::fs::remove_file(&path).with_context(problem)?;
            }
        }
        Ok(Self {
            folder: folder.into(),
            secret: Arc::new(Secret::new()?),
            files: BTreeMap::new(),
            warned: false,
        })
    }

    /// Move the data of an event into a file. If the disk is full or broken, the
    /// data stays in memory.
    pub fn save(&mut self, event: &mut Event) {
        let (owner, data) = match event {
            Event::FromEngine { run, frame, .. } => (Owner::Run(*run), &mut frame.data),
            Event::LinkMessage {
                link,
                message: LinkMessage::Data { frame, .. } | LinkMessage::Reply { frame, .. },
            } => (Owner::Link(*link), &mut frame.data),
            _ => return,
        };
        if data.len() < SMALL {
            return;
        }
        match self.write(owner, data) {
            Ok(piece) => {
                *data = Data::stored(piece);
                self.warned = false;
            }
            Err(error) => {
                if !std::mem::replace(&mut self.warned, true) {
                    eprintln!("Cannot save data in {}: {error}", self.folder.display());
                }
            }
        }
    }

    /// Delete the files that nobody needs any more.
    pub fn clean_up(&mut self) {
        self.files.retain(|_, file| Arc::strong_count(file) > 1);
    }

    fn write(&mut self, owner: Owner, data: &Data) -> io::Result<Piece> {
        let mut bytes = data.load()?.into_owned();
        let size = bytes.len();
        let file = match self.files.get(&owner) {
            Some(file) => Arc::clone(file),
            None => {
                let number = self.secret.next_number();
                let name = format!("{}-{number}.{ENDING}", std::process::id());
                let file = Arc::new(SavedFile::create(self.folder.join(name))?);
                self.files.insert(owner, Arc::clone(&file));
                file
            }
        };
        let number = self.secret.next_number();
        self.secret.close(number, &mut bytes)?;
        let start = file.append(&bytes)?;
        Ok(Piece {
            file,
            secret: Arc::clone(&self.secret),
            number,
            start,
            size,
        })
    }
}

impl Secret {
    fn new() -> Result<Self> {
        let mut key = [0; 32];
        let failed = |_| anyhow!("cannot make a random key");
        SystemRandom::new().fill(&mut key).map_err(failed)?;
        let key = UnboundKey::new(&AES_256_GCM, &key).map_err(failed)?;
        Ok(Self {
            key: LessSafeKey::new(key),
            used: AtomicU64::new(0),
        })
    }

    fn next_number(&self) -> u64 {
        self.used.fetch_add(1, Ordering::Relaxed)
    }

    fn close(&self, number: u64, bytes: &mut Vec<u8>) -> io::Result<()> {
        let done = self
            .key
            .seal_in_place_append_tag(nonce(number), Aad::empty(), bytes);
        done.map_err(|_| io::Error::other("the data cannot be encrypted"))
    }

    fn open(&self, number: u64, bytes: &mut [u8]) -> io::Result<()> {
        let done = self.key.open_in_place(nonce(number), Aad::empty(), bytes);
        done.map(|_| ())
            .map_err(|_| io::Error::other("the saved data has changed"))
    }
}

fn nonce(number: u64) -> Nonce {
    let mut bytes = [0; NONCE_LEN];
    bytes[..8].copy_from_slice(&number.to_le_bytes());
    Nonce::assume_unique_for_key(bytes)
}

impl SavedFile {
    fn create(path: PathBuf) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(&path)?;
        // On Linux and Mac an open file lives on without a name. So it is gone
        // however we end. Elsewhere it is deleted when we close it.
        #[cfg(unix)]
        std::fs::remove_file(&path)?;
        Ok(Self {
            path,
            file: Mutex::new(file),
        })
    }

    /// Returns where the bytes start.
    fn append(&self, bytes: &[u8]) -> io::Result<u64> {
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        let start = file.seek(SeekFrom::End(0))?;
        if let Err(error) = file.write_all(bytes) {
            let _ = file.set_len(start); // give back what was written
            return Err(error);
        }
        Ok(start)
    }

    fn read(&self, start: u64, size: usize) -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; size];
        let mut file = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

impl Drop for SavedFile {
    fn drop(&mut self) {
        if !cfg!(unix) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl Stored for Piece {
    fn size(&self) -> usize {
        self.size
    }

    fn load(&self) -> io::Result<Vec<u8>> {
        let size = self.size + AES_256_GCM.tag_len();
        let mut bytes = self.file.read(self.start, size)?;
        self.secret.open(self.number, &mut bytes)?;
        bytes.truncate(self.size);
        Ok(bytes)
    }
}

fn create_folder(folder: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vorqify_router::{Frame, Lane};

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("vorqify-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    fn event(run: u64, bytes: Vec<u8>) -> Event {
        Event::FromEngine {
            run: RunId(run),
            lane: Lane::Forward,
            frame: Frame {
                data: bytes.into(),
                stop: false,
            },
        }
    }

    fn data(event: &Event) -> &Data {
        let Event::FromEngine { frame, .. } = event else {
            panic!()
        };
        &frame.data
    }

    fn bytes(seed: usize, size: usize) -> Vec<u8> {
        (0..size).map(|i| (i * 31 + seed) as u8).collect()
    }

    #[test]
    fn data_comes_back_and_files_go_away() {
        let folder = folder("saved-back");
        let mut saved = SavedData::new(&folder).unwrap();
        let sizes = [0, 10, SMALL, 8_192, 3_000_000, 700];
        let mut events: Vec<Event> = (0..12)
            .map(|i| event(i % 2, bytes(i as usize, sizes[i as usize % 6])))
            .collect();
        events.iter_mut().for_each(|e| saved.save(e));
        for (i, event) in events.iter().enumerate().rev() {
            let size = sizes[i % 6];
            assert_eq!(*data(event).load().unwrap(), bytes(i, size));
            assert_eq!(data(event).len(), size);
            assert_eq!(data(event).is_stored(), size >= SMALL);
        }
        assert_eq!(saved.files.len(), 2);
        events.retain(|e| matches!(e, Event::FromEngine { run: RunId(1), .. }));
        saved.clean_up();
        assert_eq!(saved.files.len(), 1);
        events.clear();
        saved.clean_up();
        assert!(saved.files.is_empty());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_file_cannot_be_read_or_changed() {
        let folder = folder("saved-secret");
        let mut saved = SavedData::new(&folder).unwrap();
        let text = b"my secret question ".repeat(100);
        let mut event = event(1, text.clone());
        saved.save(&mut event);
        let file = Arc::clone(saved.files.values().next().unwrap());
        let written = file.read(0, text.len() + 16).unwrap();
        assert!(!written.windows(6).any(|w| w == b"secret"));

        // another start has another key
        let mut copy = written.clone();
        assert!(Secret::new().unwrap().open(1, &mut copy).is_err());

        let mut changed = written;
        changed[5] ^= 1;
        let mut inside = file.file.lock().unwrap();
        inside.seek(SeekFrom::Start(0)).unwrap();
        inside.write_all(&changed).unwrap();
        drop(inside);
        assert!(data(&event).load().is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn old_files_are_deleted_at_the_start() {
        let folder = folder("saved-old");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("1-2.saved"), b"old").unwrap();
        std::fs::write(folder.join("other.txt"), b"not ours").unwrap();
        SavedData::new(&folder).unwrap();
        let left: Vec<_> = std::fs::read_dir(&folder).unwrap().collect();
        assert_eq!(left.len(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn without_a_disk_the_data_stays_in_memory() {
        let folder = folder("saved-gone");
        let mut saved = SavedData::new(&folder).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let mut event = event(1, bytes(1, 5_000));
        saved.save(&mut event);
        assert!(!data(&event).is_stored());
        assert_eq!(*data(&event).load().unwrap(), bytes(1, 5_000));
    }

    /// Two questions as big as those of an 80B model with 16,000 tokens go to a
    /// computer whose engine is slow. Neither side may need the memory for it.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn long_conversations_need_little_memory() {
        use std::collections::VecDeque;
        use tokio::sync::mpsc::unbounded_channel;
        use vorqify_network::{Conditions, Network, Peer, Relays, SecretKey, Settings};
        use vorqify_router::{MemberId, Open, QuestionId};

        const TOKENS: u64 = 16_000;
        const ONE: usize = 8_192;
        let memory_mb = || {
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            let line = status.lines().find(|l| l.starts_with("VmRSS")).unwrap();
            let kb: usize = line.split_whitespace().nth(1).unwrap().parse().unwrap();
            kb / 1024
        };
        let (a, b) = (SecretKey::generate(), SecretKey::generate());
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let at_b = socket.local_addr().unwrap();
        drop(socket);
        let settings = |key: &SecretKey, listen, other: &SecretKey, id, addresses| Settings {
            key: key.clone(),
            listen: Some(listen),
            relays: Relays::None,
            peers: [(
                MemberId(id),
                Peer {
                    key: other.public(),
                    addresses,
                },
            )]
            .into(),
            conditions: Conditions::default(),
        };
        let (events, mut at_alice) = unbounded_channel();
        let alice = settings(&a, "127.0.0.1:0".parse().unwrap(), &b, 2, vec![at_b]);
        let mut alice = Network::start(alice, events).await.unwrap();
        let (events, mut inbox) = unbounded_channel();
        let bob = settings(&b, at_b, &a, 1, vec![]);
        let _bob = Network::start(bob, events).await.unwrap();

        let folders = [folder("saved-long-a"), folder("saved-long-b")];
        let mut saved = folders.each_ref().map(|f| SavedData::new(f).unwrap());
        let mut conversations = [Vec::new(), Vec::new()];
        let before = memory_mb();
        for i in 0..TOKENS {
            for (run, conversation) in conversations.iter_mut().enumerate() {
                let mut event = event(run as u64, bytes(i as usize + run, ONE));
                saved[0].save(&mut event);
                conversation.push(data(&event).clone());
            }
        }
        let open = Open {
            question: QuestionId {
                leader: MemberId(1),
                request: 1,
                session: 1,
                round: 1,
            },
            part: 1,
            path: vec![],
            version: vec![],
            initial: true,
            replies: 0,
        };
        while alice.routes()[0].1 == vorqify_network::Route::None {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        for (run, conversation) in (0..).zip(&conversations) {
            alice.open(LinkId(run), MemberId(2), open.clone());
            for (number, data) in (0..).zip(conversation) {
                let frame = Frame {
                    data: data.clone(),
                    stop: false,
                };
                alice.send(LinkId(run), LinkMessage::Data { number, frame });
            }
        }
        let (mut waiting, mut most, mut checked) = (VecDeque::new(), 0, 0);
        let mut received = 0;
        while received < 2 * TOKENS {
            let mut event = inbox.recv().await.unwrap();
            saved[1].save(&mut event);
            if let Event::LinkMessage {
                message: LinkMessage::Data { number, frame },
                ..
            } = event
            {
                received += 1;
                waiting.push_back((number as usize, frame));
            }
            // The engine takes one of four.
            if received % 4 == 0
                && let Some((number, frame)) = waiting.pop_front()
            {
                let bytes_now = frame.data.load().unwrap();
                assert!(*bytes_now == bytes(number, ONE) || *bytes_now == bytes(number + 1, ONE));
                checked += 1;
            }
            if received % 1_000 == 0 {
                most = most.max(memory_mb());
            }
        }
        let megabytes = 2 * TOKENS as usize * ONE / 1_000_000;
        println!("{megabytes} MB, memory from {before} MB to at most {most} MB, {checked} read");
        assert!(most < before + 60, "{before} MB before, {most} MB");
        assert!(at_alice.try_recv().is_err());
        for folder in folders {
            std::fs::remove_dir_all(folder).unwrap();
        }
    }
}

//! The secret key of this computer.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use iroh::SecretKey;

/// Read the key from a file, or make a new one. The key never leaves this
/// computer, and only the owner of the file may read it.
pub fn load_or_create(path: &Path) -> Result<SecretKey> {
    match File::open(path) {
        Ok(file) => load(file).with_context(|| format!("cannot use the key {}", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            create(path).with_context(|| format!("cannot save the key {}", path.display()))
        }
        Err(error) => Err(error).with_context(|| format!("cannot open the key {}", path.display())),
    }
}

fn load(mut file: File) -> Result<SecretKey> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if file.metadata()?.permissions().mode() & 0o077 != 0 {
            bail!("other users of this computer can read it");
        }
    }
    let mut data = Vec::new();
    file.read_to_end(&mut data)?;
    let Ok(bytes) = <[u8; 32]>::try_from(data) else {
        bail!("the file is damaged")
    };
    Ok(SecretKey::from_bytes(&bytes))
}

fn create(path: &Path) -> Result<SecretKey> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let key = SecretKey::generate();
    // Never overwrite: another program may have made a key in the meantime.
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(&key.to_bytes())?;
    file.sync_all()?;
    Ok(key)
}

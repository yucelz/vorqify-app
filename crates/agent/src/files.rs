//! The files that this computer needs for its order: the description of the model,
//! the engine, and one part of the model.
//!
//! ```text
//! models/FINGERPRINT/model.json     the signed description
//!                   /part-3.gguf    our part
//! engines/FINGERPRINT/skippy ...
//! ```

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use reqwest::Url;
use vorqify_model::{Part, Published, SignedModel, SplitModel, download, fingerprint};
use vorqify_network::orders::Description;
use vorqify_network::{PublicKey, http};

use crate::engine::{self, PROGRAM};

const MAX_DESCRIPTION: usize = 64 * 1024 * 1024;
/// Leave the owner this much of the disk, in bytes.
const KEEP_FREE: u64 = 2_000_000_000;

pub struct Files {
    pub folder: PathBuf,
    /// Who must have signed the models.
    pub maker: PublicKey,
}

impl Files {
    pub async fn model(&self, from: &Description) -> Result<SplitModel> {
        // The name of a folder, and it comes from the server.
        if from.sha256.len() != 64 || !from.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("the fingerprint of the model makes no sense");
        }
        let file = self.model_folder(from).join("model.json");
        let data = match std::fs::read(&file) {
            Ok(data) if fingerprint(&data) == from.sha256 => data,
            _ => {
                let data = fetch(&from.url).await?;
                if fingerprint(&data) != from.sha256 {
                    bail!("this is another model than the one we should get");
                }
                std::fs::create_dir_all(self.model_folder(from))?;
                std::fs::write(&file, &data)?;
                data
            }
        };
        let signed: SignedModel = serde_json::from_slice(&data)?;
        signed.open(&self.maker)
    }

    /// Bring the engine and one part here. Returns where they are.
    pub async fn get(
        &self,
        from: &Description,
        model: &SplitModel,
        number: usize,
        system: &str,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<(PathBuf, PathBuf)> {
        let part = model.part(number)?;
        let builds = &model.engine.builds;
        let build = builds.get(system);
        let build = build.with_context(|| format!("there is no engine for {system} yet"))?;

        let packed = build.size_of(&build.all_pieces());
        let total = packed + model.file.size_of(&part.pieces);
        let program = self
            .engine(&model.engine.version, system, build, |done| {
                progress(done, total);
            })
            .await?;
        let file = self.model_folder(from).join(format!("part-{number}.gguf"));
        self.check_space(model, part, &file)?;
        download(&model.file, &part.pieces, &file, |done, _| {
            progress(packed + done, total);
        })
        .await?;
        Ok((program, file))
    }

    fn model_folder(&self, from: &Description) -> PathBuf {
        self.folder.join("models").join(&from.sha256)
    }

    fn check_space(&self, model: &SplitModel, part: &Part, file: &Path) -> Result<()> {
        if file.exists() {
            return Ok(()); // we continue a download, or it is there already
        }
        let needed = model.file.size_of(&part.pieces) + KEEP_FREE;
        let free = fs4::available_space(&self.folder)?;
        if free < needed {
            let gb = |bytes: u64| bytes as f64 / 1e9;
            bail!(
                "the disk has {:.1} GB free, and {:.1} GB are needed",
                gb(free),
                gb(needed)
            );
        }
        Ok(())
    }

    /// Download, check and unpack the engine, if it is not here yet.
    async fn engine(
        &self,
        version: &str,
        system: &str,
        build: &Published,
        mut progress: impl FnMut(u64),
    ) -> Result<PathBuf> {
        let name = fingerprint(&serde_json::to_vec(&build.pieces)?);
        let engines = self.folder.join("engines");
        let folder = engines.join(&name);
        let program = folder.join(PROGRAM);
        if !program.exists() {
            let packed = engines.join(format!("{name}.tar.gz"));
            download(build, &build.all_pieces(), &packed, |done, _| {
                progress(done);
            })
            .await?;
            // Unpack next to it and rename, so that it is there completely or not at all.
            let new = engines.join(format!("{name}.new"));
            let _ = std::fs::remove_dir_all(&new);
            let reader = BufReader::new(File::open(&packed)?);
            tar::Archive::new(flate2::read::GzDecoder::new(reader))
                .unpack(&new)
                .context("cannot unpack the engine")?;
            if !new.join(PROGRAM).is_file() {
                bail!("the engine {version} for {system} has no program in it");
            }
            engine::check(&new.join(PROGRAM)).await?;
            std::fs::rename(&new, &folder)?;
            std::fs::remove_file(packed)?;
        }
        Ok(program)
    }

    /// Remove the models and engines that we do not need any more.
    pub fn keep_only(&self, model: &Description, program: &Path) -> Result<()> {
        remove_others(&self.model_folder(model))?;
        remove_others(program.parent().context("the engine has no folder")?)
    }
}

/// Remove everything that is next to this folder.
fn remove_others(folder: &Path) -> Result<()> {
    let parent = folder.parent().context("the folder has no parent")?;
    for entry in std::fs::read_dir(parent)? {
        let path = entry?.path();
        if path == folder {
            continue;
        }
        if path.is_dir() {
            std::fs::remove_dir_all(path)?;
        } else {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

async fn fetch(url: &str) -> Result<Vec<u8>> {
    let url: Url = url
        .parse()
        .context("the address of the model makes no sense")?;
    let mut answer = http::client(&url)?.build()?.get(url).send().await?;
    if !answer.status().is_success() {
        bail!(
            "cannot get the description of the model ({})",
            answer.status()
        );
    }
    let mut data = Vec::new();
    while let Some(piece) = answer.chunk().await? {
        data.extend_from_slice(&piece);
        if data.len() > MAX_DESCRIPTION {
            bail!("the description of the model is too long");
        }
    }
    Ok(data)
}

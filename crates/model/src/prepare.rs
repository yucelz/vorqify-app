//! Describes a split model. Only the makers of vorqify do this.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use anyhow::{Context, Result, bail};
use reqwest::Url;
use serde_json::{Map, Value};

use crate::gguf::{Layout, layout};
use crate::{MAX_PIECE, Part, Piece, SplitModel, fingerprint};

/// `plan` is the folder that the engine's `plan-split` has written for this file.
/// `url` is where members can download the same file.
pub fn prepare(file: &Path, plan: &Path, name: &str, engine: &str, url: Url) -> Result<SplitModel> {
    let mut model = BufReader::new(File::open(file).context("cannot open the model")?);
    let size = model.get_ref().metadata()?.len();
    let layout = layout(&mut model, size)?;
    let mut settings = Vec::new();
    loop {
        let path = plan.join(format!("stage-{}.json", settings.len()));
        if !path.exists() {
            break;
        }
        settings.push(read_settings(&path, size).with_context(|| path.display().to_string())?);
    }
    if settings.is_empty() {
        bail!("there is no plan in {}", plan.display());
    }

    let needs: Vec<_> = settings.iter().map(needed_tensors).collect::<Result<_>>()?;
    let ranges = ranges(&layout, &needs)?;
    let mut parts: Vec<Part> = settings
        .into_iter()
        .map(|engine_settings| Part {
            pieces: Vec::new(),
            engine_settings,
        })
        .collect();
    let mut pieces = Vec::new();
    for (mut range, users) in ranges {
        while !range.is_empty() {
            let size = (range.end - range.start).min(MAX_PIECE.into());
            let mut bytes = vec![0; size as usize];
            model.seek(SeekFrom::Start(range.start))?;
            model.read_exact(&mut bytes)?;
            for user in &users {
                parts[*user].pieces.push(pieces.len());
            }
            pieces.push(Piece {
                start: range.start,
                size: size as u32,
                sha256: fingerprint(&bytes),
            });
            range.start += size;
        }
    }
    Ok(SplitModel {
        name: name.into(),
        engine: engine.into(),
        url,
        size,
        pieces,
        parts,
    })
}

fn read_settings(path: &Path, size: u64) -> Result<Map<String, Value>> {
    let mut settings: Map<String, Value> = serde_json::from_slice(&std::fs::read(path)?)?;
    if settings.get("source_model_bytes").and_then(Value::as_u64) != Some(size) {
        bail!("this plan is for another model");
    }
    if let Some(Value::Array(files)) = settings.get("model_part_paths")
        && !files.is_empty()
    {
        bail!("models in several files are not supported yet");
    }
    // The paths of our own computer are of no use to others.
    settings.remove("model_path");
    settings.remove("source_model_path");
    Ok(settings)
}

fn needed_tensors(settings: &Map<String, Value>) -> Result<BTreeSet<&str>> {
    let names = settings
        .get("resident_tensor_names")
        .and_then(Value::as_array)
        .context("the plan does not say which tensors a part needs")?;
    names
        .iter()
        .map(|name| name.as_str().context("the plan is damaged"))
        .collect()
}

/// The ranges of the file, and which parts need them. Neighbours that are needed by
/// the same parts are one range.
fn ranges(layout: &Layout, needs: &[BTreeSet<&str>]) -> Result<Vec<(Range<u64>, Vec<usize>)>> {
    let mut users: BTreeMap<u64, (Range<u64>, Vec<usize>)> = BTreeMap::new();
    let everybody = (0..needs.len()).collect();
    users.insert(0, (layout.header.clone(), everybody));
    for (part, names) in needs.iter().enumerate() {
        for name in names {
            let range = layout
                .tensors
                .get(*name)
                .with_context(|| format!("the model has no tensor {name}"))?;
            let entry = users.entry(range.start);
            entry.or_insert((range.clone(), Vec::new())).1.push(part);
        }
    }
    let mut merged: Vec<(Range<u64>, Vec<usize>)> = Vec::new();
    for (range, users) in users.into_values() {
        match merged.last_mut() {
            Some((last, same)) if last.end == range.start && *same == users => last.end = range.end,
            _ => merged.push((range, users)),
        }
    }
    Ok(merged)
}

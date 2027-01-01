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
use crate::{Engine, MAX_PIECE, Part, Piece, Published, SplitModel, fingerprint};

/// `plan` is the folder that the engine's `plan-split` has written for this file.
/// Without it, the whole model is one part. `url` is where members can download the
/// same file. `extra_memory` is what the engine needs on the card for each part, besides
/// the numbers of the model. Measure it: it depends on the room for conversations.
pub fn prepare(
    file: &Path,
    plan: Option<&Path>,
    name: &str,
    url: Url,
    extra_memory: u64,
    engine: Engine,
) -> Result<SplitModel> {
    let mut model = BufReader::new(File::open(file).context("cannot open the model")?);
    let size = model.get_ref().metadata()?.len();
    let layout = layout(&mut model, size)?;
    let mut parts = Vec::new();
    let mut add = |settings| {
        parts.push(Part {
            pieces: Vec::new(),
            memory: extra_memory,
            engine_settings: settings,
        });
    };
    let ranges = if let Some(plan) = plan {
        let settings = read_plan(plan, size)?;
        let needs: Vec<_> = settings.iter().map(needed_tensors).collect::<Result<_>>()?;
        let ranges = ranges(&layout, &needs)?;
        settings.into_iter().for_each(&mut add);
        ranges
    } else {
        add(Map::new());
        vec![(0..size, vec![0])]
    };

    let mut pieces = Vec::new();
    for (range, users) in ranges {
        for piece in cut(&mut model, range)? {
            for user in &users {
                parts[*user].pieces.push(pieces.len());
                parts[*user].memory += u64::from(piece.size);
            }
            pieces.push(piece);
        }
    }
    Ok(SplitModel {
        name: name.into(),
        architecture: layout.architecture,
        file: Published { url, size, pieces },
        parts,
        engine,
    })
}

/// Describes a whole file.
pub fn publish(file: &Path, url: Url) -> Result<Published> {
    let mut file = File::open(file).with_context(|| format!("cannot open {}", file.display()))?;
    let size = file.metadata()?.len();
    let pieces = cut(&mut file, 0..size)?;
    Ok(Published { url, size, pieces })
}

fn cut(file: &mut (impl Read + Seek), mut range: Range<u64>) -> Result<Vec<Piece>> {
    let mut pieces = Vec::new();
    file.seek(SeekFrom::Start(range.start))?;
    while !range.is_empty() {
        let size = (range.end - range.start).min(MAX_PIECE.into());
        let mut bytes = vec![0; size as usize];
        file.read_exact(&mut bytes)?;
        pieces.push(Piece {
            start: range.start,
            size: size as u32,
            sha256: fingerprint(&bytes),
        });
        range.start += size;
    }
    Ok(pieces)
}

fn read_plan(plan: &Path, size: u64) -> Result<Vec<Map<String, Value>>> {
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
    Ok(settings)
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

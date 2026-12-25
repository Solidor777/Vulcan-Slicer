// SPDX-License-Identifier: AGPL-3.0-only
//! Compares two print files of one model, layer by layer, and writes what differs as JSON:
//! `compare_layers ours.pp1m theirs.pp1m model.stl report.json`.

use std::error::Error;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;

use serde_json::{Value, json};
use vulcan_resin::compare::{
    EdgeFacts, EdgeTotals, Kinds, LayerReport, Region, Report, Side, compare,
};
use vulcan_resin::print::PrintFile;
use vulcan_task::{Pool, PoolConfig, Queue, TaskEnd};

/// The worker threads, few enough to leave a shared computer usable: each holds two pictures of
/// the screen.
const WORKERS: usize = 3;

fn main() -> Result<(), Box<dyn Error>> {
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [ours, theirs, model, out] = paths.as_slice() else {
        return Err("Give the two print files, the STL model and the report to write.".into());
    };
    let mut ours = PrintFile::open(ours)?;
    let mut theirs = PrintFile::open(theirs)?;
    let model = vulcan_io::read_stl(model, &mut |_| true)?;
    let pool = Pool::new(PoolConfig {
        workers: WORKERS,
        screen_workers: 0,
    });
    let task = pool.submit(Queue::Background, "compare", move |task| {
        compare(&mut ours, &mut theirs, &model, task)
    });
    let report = match task.wait() {
        TaskEnd::Done(report) => report?,
        TaskEnd::Cancelled => return Err("Stopped.".into()),
        TaskEnd::Panicked(text) => return Err(text.into()),
    };
    let mut file = BufWriter::new(File::create(out)?);
    serde_json::to_writer_pretty(&mut file, &as_json(&report))?;
    file.flush()?;
    Ok(())
}

fn as_json(report: &Report) -> Value {
    let totals = &report.totals;
    json!({
        "shift_px": report.shift_px,
        "model_fit_px": report.model_fit_px,
        "totals": {
            "only_ours_px": totals.only_ours_px,
            "only_theirs_px": totals.only_theirs_px,
            "large_regions_ours_wrong": totals.large_regions_ours_wrong,
            "large_regions_theirs_wrong": totals.large_regions_theirs_wrong,
            "edges": kinds(&totals.edges, total),
        },
        "layers": report.layers.iter().map(layer).collect::<Vec<_>>(),
    })
}

fn kinds<T>(kinds: &Kinds<T>, one: fn(&T) -> Value) -> Value {
    json!({
        "straight": one(&kinds.straight),
        "thin": one(&kinds.thin),
        "corner": one(&kinds.corner),
    })
}

fn facts(facts: &EdgeFacts) -> Value {
    json!({
        "points": facts.points,
        "max_px": facts.max_px,
        "over_1px": facts.over_1px,
        "over_2px": facts.over_2px,
        "over_limit_ours_right": facts.ours_right,
        "over_limit_theirs_right": facts.theirs_right,
    })
}

fn total(total: &EdgeTotals) -> Value {
    let mut value = facts(&total.facts);
    value["median_px"] = total.median_px.into();
    value["p999_px"] = total.p999_px.into();
    value
}

fn layer(layer: &LayerReport) -> Value {
    json!({
        "layer": layer.layer,
        "only_ours_px": layer.only_ours_px,
        "only_theirs_px": layer.only_theirs_px,
        "regions": layer.regions.iter().map(region).collect::<Vec<_>>(),
        "edges": kinds(&layer.edges, facts),
    })
}

fn region(region: &Region) -> Value {
    let side = |side| match side {
        Side::Ours => "ours",
        Side::Theirs => "theirs",
    };
    json!({
        "lit_by": side(region.lit_by),
        "pixels": region.pixels,
        "wide_px": region.wide_px,
        "at_px": region.at_px,
        "size_px": region.size_px,
        "right": side(region.right),
    })
}

//! Analyze the current actor draft without applying it or running game code.
use crate::{
    logic::{script::Script, source::FILE},
    studio_ui::{Entry, Studio},
};
use std::{collections::BTreeSet, io};

pub(super) fn show(ui: &mut Studio, source: &str) -> io::Result<&'static str> {
    ui.set_xr_report_open(false);
    // Keep the actor language and resource restrictions of the editor.
    let script = Script::parse(source)?;
    let doc =
        xrack_compiler::parse_document(&script.text, FILE, Some(&[])).map_err(io::Error::other)?;
    let report = xrack_compiler::optimization_report(&doc, FILE, Some(&[]), &Default::default())
        .map_err(io::Error::other)?;
    let passes = report["passes"]
        .as_array()
        .ok_or_else(|| io::Error::other("Invalid MLIR report"))?;
    let mut starts = vec![0];
    starts.extend(source.match_indices('\n').map(|(at, _)| at + 1));
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    let mut changed = 0;
    let mut micros = 0;
    let mut omitted = report["omitted"].as_u64().unwrap_or_default() > 0;
    for pass in passes {
        let name = pass["pass"].as_str().unwrap_or("MLIR");
        let time = pass["elapsedUs"].as_u64().unwrap_or_default();
        micros += time;
        let added = pass["added"].as_u64().unwrap_or_default();
        let removed = pass["removed"].as_u64().unwrap_or_default();
        let modified = pass["changed"].as_u64().unwrap_or_default();
        if added + removed + modified == 0 {
            continue;
        }
        changed += 1;
        for site in pass["sites"].as_array().into_iter().flatten() {
            let Some(line) = site["line"].as_u64().and_then(|n| usize::try_from(n).ok()) else {
                continue;
            };
            let Some(&start) = starts.get(line.saturating_sub(1)) else {
                continue;
            };
            if !seen.insert((name, line)) {
                continue;
            }
            if rows.len() == 128 {
                omitted = true;
                break;
            }
            let end = starts.get(line).copied().unwrap_or(source.len());
            let end = start + source[start..end].trim_end().len();
            let label =
                format!("L{line}   {name}     +{added}  −{removed}  Δ{modified}    {time} µs");
            rows.push(Entry {
                slot: start as i64,
                key: end as i64,
                label,
                chosen: false,
            });
        }
    }
    ui.set_xr_pass_summary(format!(
        "MLIR   {} → {} ops    ·    {changed}/{}    ·    {micros} µs{}",
        report["before"],
        report["after"],
        passes.len(),
        if omitted { "   …" } else { "" }
    ));
    ui.set_xr_pass_sites(rows);
    ui.set_xr_report_open(true);
    Ok("MLIR optimization report")
}

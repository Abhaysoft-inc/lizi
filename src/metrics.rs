//! Appends every run to metrics.csv next to the exe. Your demo numbers come from here.

use crate::types::Proposal;
use std::io::Write;
use std::path::PathBuf;

pub fn path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("metrics.csv")))
        .unwrap_or_else(|| PathBuf::from("metrics.csv"))
}

pub fn append(p: &Proposal) {
    let path = path();
    let new = !path.exists();
    let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else {
        return;
    };
    if new {
        let _ = writeln!(f, "timestamp,task,process,capture_ms,ocr_ms,route_ms,model_ms,total_ms,model");
    }
    let t = &p.timings;
    let _ = writeln!(
        f,
        "{},{},{},{:.1},{:.1},{:.1},{:.1},{:.1},{}",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        p.task.label(),
        p.process,
        t.capture_ms,
        t.ocr_ms,
        t.route_ms,
        t.model_ms,
        t.total_ms,
        t.model
    );
}

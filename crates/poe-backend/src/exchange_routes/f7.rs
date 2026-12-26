//! League-scoped, per-direction observations. Never synthesize the reverse book.
use super::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScanMode {
    #[default]
    Combined,
    Currency,
    AllToEx,
    Quick,
    Runes,
}
static MODE: std::sync::Mutex<ScanMode> = std::sync::Mutex::new(ScanMode::Combined);
static REV: AtomicU64 = AtomicU64::new(0);
pub fn mode() -> ScanMode {
    *MODE.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn set_mode(mode: ScanMode) {
    *MODE.lock().unwrap_or_else(|e| e.into_inner()) = mode;
}
pub fn revision() -> u64 {
    REV.load(Ordering::Acquire)
}
pub(crate) fn notify() {
    REV.fetch_add(1, Ordering::Release);
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pair {
    pub have: String,
    pub want: String,
    pub at: i64,
    pub top: Option<f64>,
    /// [I Have, I Want, Stock in I Want]. Exact displayed integer ratios.
    pub levels: Vec<[u64; 3]>,
}
impl Pair {
    pub fn fresh(&self, now: i64) -> bool {
        (0..MANUAL_TTL).contains(&now.saturating_sub(self.at))
    }
}
#[derive(Default, Serialize, Deserialize)]
struct File {
    league: String,
    pairs: Vec<Pair>,
}
fn path(league: &str) -> std::path::PathBuf {
    feed::directory(league).join("market-depth-v1.json")
}
pub(super) fn read(league: &str) -> Vec<Pair> {
    std::fs::read(path(league))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<File>(&bytes).ok())
        .filter(|f| f.league == league)
        .map(|f| f.pairs)
        .unwrap_or_default()
}
#[cfg(windows)]
pub(crate) fn record(league: &str, pair: Pair) -> anyhow::Result<()> {
    let mut pairs = read(league);
    pairs.retain(|q| {
        (q.want != pair.want || q.have != pair.have) && pair.at.saturating_sub(q.at) < 24 * HOUR
    });
    pairs.insert(0, pair);
    let bytes = serde_json::to_vec_pretty(&File {
        league: league.to_owned(),
        pairs,
    })?;
    crate::config::atomic_write_cache_bytes(&path(league), &bytes)?;
    notify();
    Ok(())
}

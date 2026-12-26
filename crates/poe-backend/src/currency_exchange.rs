//! The F7 overlay and route planner share one public, immutable GGG hour.
//! Only background threads may call load_hour. Never send player data or orders.
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

pub(crate) const EX: &str = "Metadata/Items/Currency/CurrencyAddModToRare";
pub(crate) const ALVA_TTL: i64 = 3600;
pub(crate) const HOUR: i64 = 3600;
const MAX_BYTES: usize = 32 * 1024 * 1024;
pub(crate) type Observed = BTreeMap<String, (i64, f64)>;

pub(crate) fn directory(league: &str) -> PathBuf {
    let key = urlencoding::encode(league);
    crate::config::app_data_dir()
        .join("Alva")
        .join(format!("league-{key}"))
}
#[derive(serde::Serialize, Deserialize)]
pub(crate) struct Saved {
    pub league: String,
    pub items: Observed,
}
pub(crate) fn names() -> &'static HashMap<&'static str, &'static str> {
    static NAMES: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    NAMES.get_or_init(|| {
        include_str!("poe2_screenshot/four_tabs/win/runes/exchange.tsv")
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .collect()
    })
}
#[derive(Deserialize)]
pub(crate) struct Digest {
    pub next_change_id: i64,
    pub markets: Vec<Market>,
}
#[derive(Deserialize)]
pub(crate) struct Market {
    pub league: String,
    pub market_pair: Vec<String>,
    pub volume_traded: HashMap<String, u64>,
    #[serde(default)]
    pub lowest_stock: HashMap<String, u64>,
}

pub(crate) fn parse(bytes: &[u8], end: i64) -> Result<Digest> {
    let d: Digest = serde_json::from_slice(bytes)?;
    ensure!(
        d.next_change_id == end && !d.markets.is_empty(),
        "GGG ще не опублікувала зведення за цю годину"
    );
    Ok(d)
}

fn download(end: i64) -> Result<Vec<u8>> {
    let url = format!(
        "https://web.poecdn.com/api/currency-exchange/poe2/{}",
        end - HOUR
    );
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let mut response = reqwest::Client::builder()
                .user_agent(crate::app_info::GGG_USER_AGENT)
                .timeout(Duration::from_secs(15))
                .build()?
                .get(url)
                .send()
                .await?
                .error_for_status()?;
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                ensure!(
                    bytes.len() + chunk.len() <= MAX_BYTES,
                    "Currency digest too large"
                );
                bytes.extend_from_slice(&chunk);
            }
            Ok(bytes)
        })
}
pub(crate) struct Hour {
    pub digest: Digest,
    pub fetched_at: i64,
}
fn path() -> PathBuf {
    crate::config::app_data_dir()
        .join("Alva")
        .join("exchange-hour-v1.json")
}
pub(crate) fn cached(now: i64) -> Result<Arc<Hour>> {
    let p = path();
    let meta = fs::metadata(&p)?;
    ensure!(meta.len() <= MAX_BYTES as u64, "Кеш зведення завеликий");
    let at = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs() as i64;
    let digest: Digest = serde_json::from_slice(&fs::read(&p)?)?;
    let end = digest.next_change_id;
    ensure!(
        end > 0 && end % HOUR == 0 && end <= now && !digest.markets.is_empty(),
        "Невірний час зведення"
    );
    Ok(Arc::new(Hour {
        digest,
        fetched_at: at.min(now),
    }))
}
pub(crate) fn load_hour(end: i64) -> Result<Arc<Hour>> {
    static CACHE: Mutex<Option<Arc<Hour>>> = Mutex::new(None);
    // Serialise F7 and the tab at rollover. A closed hour is the same across leagues.
    let mut slot = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hour) = slot.as_ref().filter(|h| h.digest.next_change_id == end) {
        return Ok(hour.clone());
    }
    let now = chrono::Utc::now().timestamp();
    if let Ok(hour) = cached(now) {
        if hour.digest.next_change_id == end {
            *slot = Some(hour.clone());
            return Ok(hour);
        }
    }
    let bytes = download(end).context("Не вдалося завантажити годину GGG")?;
    let digest = parse(&bytes, end)?;
    let _ = crate::config::atomic_write_cache_bytes(&path(), &bytes);
    let hour = Arc::new(Hour {
        digest,
        fetched_at: chrono::Utc::now().timestamp(),
    });
    *slot = Some(hour.clone());
    Ok(hour)
}

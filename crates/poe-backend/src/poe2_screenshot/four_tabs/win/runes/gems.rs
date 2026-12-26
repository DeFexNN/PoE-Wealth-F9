//! Trade 2 estimates for the English Runeshape gem rewards. Only known
//! item names and public filters leave the client, never OCR text or pixels.
use super::*;
use crate::rate_limit::GggRateLimiter;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    sync::mpsc,
};
#[cfg(test)]
mod tests;

const ACTIVE: &[&str] = &[
    "Rain of Blades",
    "Wardbound Minions",
    "Voltaic Barrier",
    "Hollow Shell",
    "Explosive Transmutation",
    "Animus Splinters",
    "Skyfall",
    "Triskelion Cascade",
    "Runic Reprieve",
    "Leylines",
    "Animus Exchange",
    "Verisium Manifestations",
    "Powered by Verisium",
    "Remnants of Kalguur",
    "Grim Pillars",
    "Bitter Dead",
    "Conductive Runes",
    "Repulsion",
    "Frostflame Nova",
    "Fragments Of The Past",
    "Eternal March",
    "Detonate Living",
];
const SUPPORT: &[&str] = &[
    "Healing Runes",
    "Runic Infusion",
    "Runic Extraction",
    "Fist Of Kalguur",
    "Scouring Flame",
    "Runeforged Blades",
    "Concussive Runes",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Level20,
    Ordinary,
    Support,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Gem {
    name: &'static str,
    kind: Kind,
}

impl Gem {
    fn parse(line: &str) -> Option<(Self, bool)> {
        let key = normalize(line);
        // A chat badge can hide "Sk" on the left. Never infer a level
        // from just a name, or send a truncated label as a query.
        let level = key
            .split_once("level20")
            .or_else(|| key.split_once("level2o"));
        let (kind, tail, partial) = if let Some((prefix, tail)) = level {
            if !prefix.ends_with("ill") && !prefix.is_empty() {
                return None;
            }
            (
                Kind::Level20,
                tail,
                prefix != "skill" || !key.contains("level20"),
            )
        } else if let Some(tail) = key.strip_prefix("support") {
            (Kind::Support, tail, false)
        } else {
            (Kind::Ordinary, key.strip_prefix("skill")?, false)
        };
        let names = if kind == Kind::Support {
            SUPPORT
        } else {
            ACTIVE
        };
        if !(6..=32).contains(&tail.len()) {
            return None;
        }
        let mut near = None;
        for &name in names {
            let target = normalize(name);
            if target == tail {
                return Some((Self { name, kind }, partial));
            }
            if !partial && distance(tail, &target) == 1 {
                if near.is_some() {
                    return None;
                }
                near = Some((Self { name, kind }, true));
            }
        }
        near
    }

    fn key(self) -> String {
        format!("{:?}:{}", self.kind, self.name)
    }

    fn query(self) -> Value {
        let category = if self.kind == Kind::Support {
            "gem.supportgem"
        } else {
            "gem"
        };
        let mut misc = json!({"corrupted":{"option":"false"}});
        if self.kind != Kind::Support {
            // Compare clean, unexpanded gems. The plain recipe has no
            // displayed level so its price is explicitly approximate.
            misc["gem_level"] = if self.kind == Kind::Level20 {
                json!({"min":20,"max":20})
            } else {
                json!({"max":19})
            };
            misc["gem_sockets"] = json!({"max":2});
        }
        json!({"query":{"status":{"option":"securable"},"type":self.name,"stats":[],
            "filters":{"type_filters":{"filters":{"category":{"option":category},"quality":{"max":0}}},
            "misc_filters":{"filters":misc}}},"sort":{"price":"asc"}})
    }

    fn matches(self, item: &Value, league: &str) -> bool {
        if item["league"].as_str() != Some(league)
            || item["baseType"].as_str() != Some(self.name)
            || item["corrupted"].as_bool() == Some(true)
        {
            return false;
        }
        if self.kind == Kind::Support {
            return true;
        }
        let level = item["properties"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["name"] == "Level" || p["type"] == 5)
            .and_then(|p| p["values"][0][0].as_str())
            .and_then(|s| s.split_whitespace().next()?.parse::<u8>().ok());
        matches!(
            (self.kind, level),
            (Kind::Level20, Some(20)) | (Kind::Ordinary, Some(1..=19))
        )
    }
}

// Store only public asking amounts and currencies. Revalue them whenever
// the league's Exalted conversion table changes.
#[derive(Serialize, Deserialize, Debug)]
struct Sample {
    at: i64,
    asks: Vec<(String, f64)>,
}
impl Sample {
    fn from_page(gem: Gem, league: &str, seller: &str, page: &Value, at: i64) -> Self {
        let mut sellers = HashSet::new();
        let mut asks = Vec::new();
        for row in page["result"].as_array().into_iter().flatten().take(10) {
            if !gem.matches(&row["item"], league) {
                continue;
            }
            let listing = &row["listing"];
            let price = &listing["price"];
            let (Some(owner), Some(cur), Some(n)) = (
                listing["account"]["name"].as_str(),
                price["currency"].as_str(),
                price["amount"].as_f64(),
            ) else {
                continue;
            };
            if n > 0.
                && n.is_finite()
                && !owner.is_empty()
                && !owner.eq_ignore_ascii_case(seller)
                && sellers.insert(owner)
            {
                asks.push((cur.to_owned(), n));
            }
        }
        Self { at, asks }
    }
    fn fresh(&self, now: i64) -> bool {
        let ttl = if self.asks.is_empty() { 300 } else { 3600 };
        now.checked_sub(self.at)
            .is_some_and(|age| (0..ttl).contains(&age))
    }
    fn usable(&self, now: i64) -> bool {
        self.fresh(now)
            || (!self.asks.is_empty()
                && now
                    .checked_sub(self.at)
                    .is_some_and(|age| (0..86400).contains(&age)))
    }
    fn quote(&self, gem: Gem, prices: &Poe2PriceTable, partial: bool) -> Option<Quote> {
        let mut values: Vec<_> = self
            .asks
            .iter()
            .map(|(cur, amt)| amt * market::exchange(cur, prices))
            .filter(|p| p.is_finite() && *p > 0.)
            .collect();
        let n = values.len();
        if n == 0 {
            return None;
        }
        values.sort_by(f64::total_cmp);
        Some(Quote {
            name: if gem.kind == Kind::Level20 {
                format!("{} (20)", gem.name)
            } else {
                gem.name.into()
            },
            amount: 1,
            total: (values[(n - 1) / 2] + values[n / 2]) / 2.,
            uncertain: partial || gem.kind == Kind::Ordinary || n < 3 || n < self.asks.len(),
            source: exchange::Source::Trade,
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    league: String,
    items: BTreeMap<String, Sample>,
}
impl Cache {
    fn path(league: &str) -> PathBuf {
        exchange::directory(league).join("skill-prices.json")
    }
    fn load(league: &str, now: i64) -> Self {
        let mut cache = fs::read(Self::path(league))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|c| c.league == league)
            .unwrap_or_else(|| Self {
                league: league.into(),
                ..Self::default()
            });
        cache
            .items
            .retain(|_, s| s.asks.len() <= 10 && s.usable(now));
        cache
    }
    fn save(&self) -> Result<()> {
        crate::config::atomic_write_cache_bytes(
            &Self::path(&self.league),
            &serde_json::to_vec(self)?,
        )
    }
}

struct Job {
    gem: Gem,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<Sample>>,
    started: std::time::Instant,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Job {
    fn start(
        gem: Gem,
        league: String,
        seller: String,
        search: GggRateLimiter,
        fetch: GggRateLimiter,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        std::thread::Builder::new()
            .name("runeshape-trade".into())
            .spawn(move || {
                let result = (|| {
                    let rt = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    rt.block_on(async {
                        let client = reqwest::Client::builder()
                            .redirect(reqwest::redirect::Policy::none())
                            .build()?;
                        let (total, page, _id) = market::offers(
                            &client,
                            &search,
                            &fetch,
                            &league,
                            &gem.query(),
                            Some(&cancel),
                        )
                        .await?;
                        let sample = Sample::from_page(
                            gem,
                            &league,
                            &seller,
                            &page,
                            chrono::Utc::now().timestamp(),
                        );
                        #[cfg(test)]
                        println!("{gem:?} total={total} id={_id} asks={:?}", sample.asks);
                        ensure!(
                            total == 0 || !sample.asks.is_empty(),
                            "No usable gem offers"
                        );
                        Ok(sample)
                    })
                })();
                let _ = tx.send(result);
            })?;
        Ok(Self {
            gem,
            stop,
            rx,
            started: std::time::Instant::now(),
        })
    }
}

#[derive(Default)]
pub(super) struct Market {
    cache: Cache,
    job: Option<Job>,
    // Failed HTTP requests have a short local backoff, never a fake price.
    retry: BTreeMap<String, (i64, &'static str)>,
    unavailable: Option<(i64, &'static str)>,
    labels: Vec<String>,
    next_tick: Option<i64>,
    pub revision: u64,
}
impl Market {
    pub fn switch(&mut self, league: &str, now: i64) {
        *self = Self {
            cache: Cache::load(league, now),
            ..Self::default()
        };
    }
    pub fn pause(&mut self) {
        self.job = None;
        self.next_tick = None;
    }
    pub fn poll(&mut self, now: i64) {
        // watch.rs otherwise skips unchanged frames until the next minute.
        // Repaint only while there is a countdown or an in-flight request.
        if self.next_tick.is_some_and(|t| now >= t) {
            self.next_tick = None;
            self.revision += 1;
        }
        let Some(job) = self.job.as_ref() else { return };
        let gem = job.gem;
        match job.rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Ok(Ok(sample)) => {
                self.cache.items.insert(gem.key(), sample);
                if let Err(e) = self.cache.save() {
                    eprintln!("Runeshape cache: {e}");
                }
            }
            Ok(Err(e)) => {
                let msg = e.to_string();
                if msg.starts_with("Trade rate limited") {
                    // Both the actual retry time and any concurrent activity
                    // are accounted for by the shared search/fetch limiters.
                    self.unavailable = Some((now + 2, "Ліміт"));
                } else if msg.starts_with("Trade HTTP 403") || msg.starts_with("Trade HTTP 401") {
                    self.unavailable = Some((now + 300, "Доступ"));
                } else if msg.starts_with("Trade request failed") || msg.starts_with("Trade HTTP 5")
                {
                    self.unavailable = Some((now + 20, "Trade"));
                    self.retry.insert(gem.key(), (now + 90, "Збій"));
                } else {
                    self.retry.insert(
                        gem.key(),
                        (
                            now + 90,
                            if msg == "No usable gem offers" {
                                "Без збігів"
                            } else {
                                "Збій"
                            },
                        ),
                    );
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.retry.insert(gem.key(), (now + 90, "Збій"));
            }
        }
        self.job = None;
        self.revision += 1;
    }

    // Request at most one visible recipe at a time, in screen order.
    // The revision forces a redraw when a reply arrives even on a still frame.
    pub fn apply(
        &mut self,
        lines: &[String],
        values: &mut [Option<Quote>],
        prices: &Poe2PriceTable,
        now: i64,
        seller: &str,
        search: &GggRateLimiter,
        fetch: &GggRateLimiter,
    ) -> Vec<&str> {
        self.labels.clear();
        self.labels.resize_with(lines.len(), || "—".into());
        self.next_tick = None;
        let wait = search
            .snapshot()
            .waiting_secs
            .max(fetch.snapshot().waiting_secs)
            .max(market::restored_wait())
            .ceil() as i64;
        let mut pending = 0;
        for (i, (line, value)) in lines.iter().zip(values).enumerate() {
            let Some((gem, partial)) = Gem::parse(line) else {
                continue;
            };
            let key = gem.key();
            *value = None;
            let label = &mut self.labels[i];
            let sample = self.cache.items.get(&key).filter(|s| s.usable(now));
            if let Some(sample) = sample.filter(|s| s.fresh(now)) {
                *value = sample.quote(gem, prices, partial);
                if value.is_none() {
                    *label = if sample.asks.is_empty() {
                        "Немає лотів"
                    } else {
                        "Немає курсу"
                    }
                    .into();
                }
                continue;
            }
            if self.cache.league.is_empty() {
                *label = "Немає ліги".into();
                continue;
            }
            self.next_tick = Some(now + 1);
            if wait > 0 {
                *label = countdown("Ліміт", wait);
            } else if let Some((until, reason)) = self.unavailable.filter(|(until, _)| *until > now)
            {
                *label = countdown(reason, until - now);
            } else if let Some(&(until, reason)) =
                self.retry.get(&key).filter(|(until, _)| *until > now)
            {
                *label = countdown(reason, until - now);
            } else {
                pending += 1;
                if self.job.is_none() {
                    match Job::start(
                        gem,
                        self.cache.league.clone(),
                        seller.to_owned(),
                        search.clone(),
                        fetch.clone(),
                    ) {
                        Ok(job) => self.job = Some(job),
                        Err(_) => {
                            self.retry.insert(key, (now + 90, "Збій"));
                        }
                    }
                }
                *label = match &self.job {
                    Some(job) if job.gem == gem => {
                        format!("Пошук {} с", job.started.elapsed().as_secs())
                    }
                    Some(_) => format!("Черга №{pending}"),
                    None => "Збій Trade".into(),
                };
            }
            // Old prices are grey hints, never quotes participating in
            // the green best-reward highlight. Refresh them in the background.
            if let Some(q) = sample.and_then(|s| s.quote(gem, prices, partial)) {
                *label = if q.total < 0.01 {
                    "Кеш <0.01 ex".into()
                } else if q.total < 100. {
                    format!("Кеш {:.2} ex", q.total)
                } else {
                    format!("Кеш {:.0} ex", q.total)
                };
            }
        }
        self.labels.iter().map(String::as_str).collect()
    }
}

fn countdown(label: &str, secs: i64) -> String {
    format!("{label} {}:{:02}", secs / 60, secs % 60)
}

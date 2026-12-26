//! Direct Exalted trades from the last completed GGG hour and observed in-game rates.
//! Kept separate from the stash price table. No account or screenshot data goes to GGG.
use super::*;
pub(super) use crate::currency_exchange::directory;
use crate::currency_exchange::{self, names, Digest, Observed, Saved, ALVA_TTL, EX, HOUR};
use std::{
    collections::HashMap,
    sync::{mpsc, OnceLock},
};

type Prices = HashMap<String, f64>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source {
    Alva(i64),
    Hour,
    Estimate,
    Trade,
    Face,
}

impl Source {
    pub fn label(self) -> String {
        match self {
            Self::Alva(age) => format!("{age}m"),
            Self::Hour => "1h".into(),
            Self::Estimate => "~".into(),
            Self::Trade => "T".into(),
            Self::Face => String::new(),
        }
    }
}

pub(super) fn canonical(key: &str) -> Option<&'static str> {
    static INDEX: OnceLock<HashMap<String, Option<&'static str>>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            let mut index = HashMap::new();
            for &name in names().values() {
                let entry = index.entry(normalize(name)).or_insert(Some(name));
                if *entry != Some(name) {
                    *entry = None;
                }
            }
            index
        })
        .get(key)
        .copied()
        .flatten()
}

#[cfg(test)]
fn parse(bytes: &[u8], league: &str, end: i64) -> Result<Prices> {
    direct_prices(&currency_exchange::parse(bytes, end)?, league)
}

fn direct_prices(digest: &Digest, league: &str) -> Result<Prices> {
    let mut prices = Prices::new();
    for m in &digest.markets {
        if !m.league.eq_ignore_ascii_case(league) {
            continue;
        }
        let [a, b] = m.market_pair.as_slice() else {
            continue;
        };
        let other = if a == EX {
            b
        } else if b == EX {
            a
        } else {
            continue;
        };
        let Some(name) = other
            .strip_prefix("Metadata/Items/")
            .and_then(|k| names().get(k))
        else {
            continue;
        };
        let (Some(&ex), Some(&items)) = (m.volume_traded.get(EX), m.volume_traded.get(other))
        else {
            continue;
        };
        // Use volumes of completed trades in this pair. Stock and highest_ratio
        // are not sale prices. Never infer an Exalted price via chaos or divines here.
        if items == 0 || ex == 0 {
            continue;
        }
        let rate = ex as f64 / items as f64;
        if rate < crate::poe2_pricing::MAX_SANE_POE2_EXALTED_PRICE {
            prices.insert(name.to_string(), rate);
        }
    }
    ensure!(!prices.is_empty(), "No direct exchange trades for league");
    Ok(prices)
}

fn fetch(league: &str, end: i64) -> Result<Prices> {
    direct_prices(&currency_exchange::load_hour(end)?.digest, league)
}

#[derive(Default)]
pub(super) struct Rates {
    league: String,
    // (time of observation in UTC seconds, unit price)
    observed: Observed,
    hourly: Prices,
    end: i64,
    pending: Option<(i64, mpsc::Receiver<Result<Prices>>)>,
    retry: i64,
    pub revision: u64,
}

impl Rates {
    pub fn restore(&mut self, dir: &Path, now: i64) {
        let Ok(bytes) = fs::read(dir.join("prices.json")) else {
            return;
        };
        let Ok(saved) = serde_json::from_slice::<Saved>(&bytes) else {
            return;
        };
        if saved.league != self.league {
            return;
        }
        for (name, (at, price)) in saved.items {
            if now
                .checked_sub(at)
                .is_some_and(|age| (0..ALVA_TTL).contains(&age))
                && price.is_finite()
                && (0.0001..=1_000_000.).contains(&price)
            {
                self.observe(name, price, at);
            }
        }
    }
    pub fn checkpoint(&self, dir: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(&Saved {
            league: self.league.clone(),
            items: self.observed.clone(),
        })?;
        crate::config::atomic_write_cache_bytes(&dir.join("prices.json"), &bytes)
    }
    pub fn remember(&mut self, name: &str, rate: f64, now: i64) -> Result<()> {
        let save = self
            .observed
            .get(name)
            .is_none_or(|(ts, last)| now - *ts >= 60 || rate != *last);
        if save {
            self.observe(name.to_owned(), rate, now);
            self.checkpoint(&directory(&self.league))?;
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn load_fixture(&mut self, bytes: &[u8], end: i64) {
        self.hourly = parse(bytes, &self.league, end).unwrap();
        self.end = end;
    }
    pub fn switch(&mut self, league: &str) {
        if self.league != league {
            *self = Self {
                league: league.to_owned(),
                revision: self.revision.wrapping_add(1),
                ..Self::default()
            };
        }
    }

    pub fn poll(&mut self, now: i64) {
        let before = self.observed.len();
        self.observed
            .retain(|_, (at, _)| (0..ALVA_TTL).contains(&(now - *at)));
        if before != self.observed.len() {
            self.revision = self.revision.wrapping_add(1);
        }
        if self.end != 0 && !(0..HOUR + 90).contains(&(now - self.end)) {
            self.hourly.clear();
            self.end = 0;
            self.revision = self.revision.wrapping_add(1);
        }
        if let Some((end, rx)) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(prices)) => {
                    self.hourly = prices;
                    self.end = *end;
                    self.revision = self.revision.wrapping_add(1);
                }
                Err(mpsc::TryRecvError::Empty) => return,
                _ => self.retry = now + 300,
            }
            self.pending = None;
        }
        let end = now.div_euclid(HOUR) * HOUR;
        if self.end == end || self.retry > now || self.league.is_empty() {
            return;
        }
        // GGG publishes just after the hour. Avoid requesting an unfinished digest.
        if now - end < 90 {
            return;
        }
        let league = self.league.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some((end, rx));
        let _ = std::thread::Builder::new()
            .name("rune-exchange".into())
            .spawn(move || {
                let _ = tx.send(fetch(&league, end));
            });
    }

    pub fn observe(&mut self, name: String, rate: f64, now: i64) {
        self.observed.insert(name, (now, rate));
        self.revision = self.revision.wrapping_add(1);
    }
    pub fn no_stock(&mut self, name: &str, dir: &Path) -> Result<()> {
        if self.observed.remove(name).is_some() {
            self.revision = self.revision.wrapping_add(1);
            self.checkpoint(dir)?;
        }
        Ok(())
    }

    pub fn apply(&self, q: &mut Quote, now: i64) {
        if q.name == "Exalted Orb" {
            q.total = q.amount as f64;
            q.source = Source::Face;
            return;
        }
        if let Some(&(at, rate)) = self.observed.get(&q.name) {
            let age = now - at;
            if (0..ALVA_TTL).contains(&age) {
                q.total = rate * q.amount as f64;
                q.source = Source::Alva(age / 60);
                return;
            }
        }
        if (0..HOUR + 90).contains(&(now - self.end)) {
            if let Some(rate) = self.hourly.get(&q.name) {
                q.total = rate * q.amount as f64;
                q.source = Source::Hour;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const R: &str = "Metadata/Items/Currency/CurrencyVerisiumAlloy1";
    const D: &str = "Metadata/Items/Currency/CurrencyModValues";
    fn fixture() -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
        "next_change_id":7200,
        "markets":[
            {"league":"L","market_pair":[R,EX],"volume_traded":{(EX):241,(R):10}},
            {"league":"L","market_pair":[D,EX],"volume_traded":{(EX):900,(D):3}},
            {"league":"L","market_pair":[R,D],"volume_traded":{(D):200,(R):10}},
            {"league":"L","market_pair":[EX,R],"volume_traded":{(EX):90,(R):0}},
            {"league":"HC L","market_pair":[EX,R],"volume_traded":{(EX):9999,(R):1}}
        ]}))
        .unwrap()
    }
    #[test]
    fn direct_only_and_same_league() {
        let f = fixture();
        assert!(parse(&f, "L", 3600).is_err());
        assert!(parse(&f, "Wrong", 7200).is_err());
        let rates = parse(&f, "L", 7200).unwrap();
        assert_eq!(rates["Runic Alloy"], 24.1);
        assert_eq!(rates["Divine Orb"], 300.);
        assert_eq!(rates.len(), 2);
    }
    #[test]
    fn cache_round_trip() {
        let dir = std::env::temp_dir().join(format!(
            "rune-roundtrip-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        let mut rates = Rates::default();
        rates.switch("test");
        rates.observe("Runic Alloy".into(), 30., 7200);
        rates.checkpoint(&dir).unwrap();
        let load = |league: &str, now| {
            let mut r = Rates::default();
            r.switch(league);
            r.restore(&dir, now);
            r.observed
        };
        assert!(load("other", 7201).is_empty());
        assert!(load("test", 7199).is_empty());
        assert!(load("test", 10800).is_empty());
        assert_eq!(load("test", 10799)["Runic Alloy"], (7200, 30.));
        rates.no_stock("Runic Alloy", &dir).unwrap();
        assert!(load("test", 7201).is_empty());
        fs::remove_file(dir.join("prices.json")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn expire_and_switch() {
        let mut rates = Rates::default();
        rates.switch("L");
        rates.load_fixture(&fixture(), 7200);
        rates.observe("Runic Alloy".to_string(), 30., 7200);
        let sample = |rates: &Rates, now| {
            let mut q = Quote {
                name: "Runic Alloy".into(),
                amount: 2,
                total: 132.69,
                source: Source::Estimate,
                uncertain: false,
            };
            rates.apply(&mut q, now);
            (q.total, q.source)
        };
        assert_eq!(sample(&rates, 7200), (60., Source::Alva(0)));
        assert_eq!(sample(&rates, 8099), (60., Source::Alva(14)));
        assert_eq!(sample(&rates, 8100), (60., Source::Alva(15)));
        assert_eq!(sample(&rates, 10800), (48.2, Source::Hour));
        assert_eq!(sample(&rates, 11000), (132.69, Source::Estimate));
        rates.switch("HC L");
        assert_eq!(sample(&rates, 7200), (132.69, Source::Estimate));
    }
    #[test]
    #[ignore = "public GGG previous-hour download"]
    fn ggg_hour() {
        let now = chrono::Utc::now().timestamp();
        let p = fetch(
            "Conquerors of Wraeclast",
            (now - 90).div_euclid(HOUR) * HOUR,
        )
        .unwrap();
        println!(
            "GGG: {} direct pairs, Runic Alloy {:?} ex",
            p.len(),
            p.get("Runic Alloy")
        );
        assert!(p.contains_key("Divine Orb"));
    }
}

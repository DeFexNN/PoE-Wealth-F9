//! F8 reads one public Merchant listing and comparable buyouts, never the clipboard.
use super::*;
use crate::{
    http_util::trade_get_json,
    poe2_screenshot::four_tabs::{
        details::{self, Item},
        market,
    },
    rate_limit::GggRateLimiter,
};
use serde_json::{json, Value};
use std::collections::HashSet;
#[cfg(test)]
mod tests;

#[derive(Debug, PartialEq, Eq, Clone)]
pub(in super::super) struct Card {
    pub title: String,
    pub action: String,
    pub detail: String,
    pub color: u32,
}
impl Card {
    pub(super) fn note(title: String, action: &str, detail: &str) -> Self {
        Self {
            title,
            action: action.into(),
            detail: detail.into(),
            color: 0xf1c47c,
        }
    }
}

pub(super) fn cell(x: i32, y: i32) -> Option<usize> {
    let (left, top, w, h) = view::GRID;
    if !(left..left + w).contains(&x) || !(top..top + h).contains(&y) {
        return None;
    }
    Some(((y - top) * 12 / h * 12 + (x - left) * 12 / w) as usize)
}

fn short(cur: &str) -> &str {
    match cur {
        "exalted" => "ex",
        "divine" => "div",
        _ => cur,
    }
}

fn fmt(n: f64) -> String {
    format!("{n:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

pub(super) fn title(lot: &Lot, t: i64) -> String {
    let (amt, cur) = lot.price.split_once(' ').unwrap_or((&lot.price, ""));
    format!(
        "{}  ·  {}  ·  {}  ·  {} {}",
        details::coord(12 * lot.y + lot.x),
        lot.name,
        view::age(t - lot.since()).0,
        amt,
        short(cur)
    )
}

// Trade2 descriptions may be plain text or contain [tag|display name].
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut tail = s;
    while let Some((prefix, rest)) = tail.split_once('[') {
        let Some((tag, after)) = rest.split_once(']') else {
            break;
        };
        out.push_str(prefix);
        out.push_str(tag.rsplit('|').next().unwrap_or(tag));
        tail = after;
    }
    out.push_str(tail);
    out
}

fn rule(m: &Value, loose: bool) -> Option<(u32, Value)> {
    let text = plain(m["description"].as_str().or_else(|| m.as_str())?);
    let known = market::stat(&text);
    let id = m["hash"]
        .as_str()
        .and_then(|s| s.trim_start_matches("stat.").strip_prefix("explicit.stat_"))
        .filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
        .or_else(|| known.map(|v| v.1))?;
    let mut filter = json!({"id":format!("explicit.stat_{id}")});
    let rank = if let Some((rank, _, v)) = known {
        let min = if rank == 10 {
            v
        } else {
            (v * if loose { 0.73 } else { 0.86 } * 100.).floor() / 100.
        };
        filter["value"] = if v < 0. {
            json!({"max":min})
        } else {
            json!({"min":min})
        };
        rank
    } else {
        2
    };
    Some((rank, filter))
}

fn search_for(i: &Value, loose: bool) -> Option<Value> {
    let base = i["baseType"]
        .as_str()
        .or_else(|| i["typeLine"].as_str())
        .filter(|s| !s.is_empty())?;
    let rarity = i["rarity"].as_str()?;
    let mut it = Item {
        base: base.into(),
        name: i["name"].as_str().unwrap_or_default().into(),
        rarity: rarity.into(),
        ..Default::default()
    };
    if i["corrupted"] == true {
        it.raw.push_str("Corrupted\n");
    }
    if let Some(lvl) = i["ilvl"].as_u64() {
        let _ = writeln!(it.raw, "Item Level: {lvl}");
    }
    for p in i["properties"].as_array().into_iter().flatten() {
        let Some(name) = p["name"].as_str() else {
            continue;
        };
        let key = plain(name);
        if let Some(value) = p.pointer("/values/0/0").and_then(Value::as_str) {
            let _ = writeln!(it.raw, "{key}: {value}");
            if key == "Uses Remaining" {
                let _ = writeln!(it.raw, "{value} uses remaining");
            }
        }
        if key.ends_with(" uses remaining") || key.ends_with(" use remaining") {
            let _ = writeln!(it.raw, "{key}");
        }
    }
    let mut body = market::query(&it, false)?;
    let q = &mut body["query"];
    q["filters"]["misc_filters"]["filters"]["corrupted"] =
        json!({"option":if i["corrupted"]==true{"true"}else{"false"}});
    if it.map_tier().is_some() {
        return (!loose).then_some(body);
    }
    if rarity == "Unique" && (it.name.is_empty() || it.name == base) {
        return None;
    }
    if it.is_tablet() && it.tablet_uses().is_none() {
        return None;
    }
    let ext = &i["extended"];
    let mut dps = false;
    for (key, threshold) in [("dps", 1.), ("ar", 350.), ("ev", 350.), ("es", 120.)] {
        if let Some(v) = ext[key].as_f64().filter(|v| *v >= threshold) {
            if key == "dps" {
                dps = true
            }
            q["filters"]["equipment_filters"]["filters"][key] =
                json!({"min":(v*if loose{0.8}else{0.90}).floor()});
        }
    }
    let mut mods = i["explicitMods"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| rule(m, loose))
        .collect::<Vec<_>>();
    mods.sort_by_key(|m| std::cmp::Reverse(m.0));
    let mut ids = HashSet::new();
    mods.retain(|(_, v)| ids.insert(v["id"].to_string()));
    let take = if rarity == "Unique" {
        if loose {
            0
        } else {
            1
        }
    } else if dps || loose {
        2
    } else {
        3
    };
    // Even a relaxed rare search keeps the base, rarity and two mods (or weapon DPS).
    if matches!(rarity, "Rare" | "Magic") && !dps && mods.is_empty() {
        return None;
    }
    let rules: Vec<_> = mods.into_iter().take(take).map(|m| m.1).collect();
    if !rules.is_empty() {
        if let Some(existing) = q
            .pointer_mut("/stats/0/filters")
            .and_then(Value::as_array_mut)
        {
            existing.extend(rules);
        } else {
            q["stats"] = json!([{"type":"and","filters":rules}]);
        }
    }
    Some(body)
}

struct Currency<'a> {
    own: &'a str,
    prices: &'a Poe2PriceTable,
    fresh: bool,
}
impl Currency<'_> {
    fn in_ex(&self, cur: &str) -> Option<f64> {
        if cur != "exalted" && !self.fresh {
            return None;
        }
        let rate = market::exchange(cur, self.prices);
        (rate.is_finite() && rate > 0.).then_some(rate)
    }
    fn convert(&self, v: f64, cur: &str) -> Option<f64> {
        let value = if cur == self.own {
            v
        } else {
            v * self.in_ex(cur)? / self.in_ex(self.own)?
        };
        (value > 0. && value.is_finite()).then_some(value)
    }
    fn target(&self, ask: f64, floor: f64) -> Option<String> {
        let n = floor.ceil();
        if n >= 1. && n < ask {
            return Some(format!("{} {}", fmt(n), short(self.own)));
        }
        // Keep cheap one-chaos or one-divine offers tradable in whole orbs.
        let rate = self.in_ex(self.own)?;
        let ex = (floor * rate).ceil();
        (ex >= 1. && ex < ask * rate).then(|| format!("{} ex", fmt(ex)))
    }
}

fn samples(page: &Value, b: &Currency<'_>, seller: &str, league: &str, id: &str) -> Vec<f64> {
    let mut seen = HashSet::new();
    let mut values = Vec::new();
    for row in page["result"].as_array().into_iter().flatten() {
        let l = &row["listing"];
        let i = &row["item"];
        let Some(who) = l["account"]["name"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        if who.eq_ignore_ascii_case(seller)
            || i["id"] == id
            || i["league"] != league
            || i["stackSize"].as_u64().unwrap_or(1) > 1
        {
            continue;
        }
        let p = &l["price"];
        let (Some(amt), Some(cur)) = (p["amount"].as_f64(), p["currency"].as_str()) else {
            continue;
        };
        if let Some(v) = b.convert(amt, cur) {
            if seen.insert(who.to_lowercase()) {
                values.push(v)
            }
        }
    }
    values.sort_by(f64::total_cmp);
    values
}

fn advise(lot: &Lot, t: i64, ask: f64, b: &Currency<'_>, values: &[f64], loose: bool) -> Card {
    let n = values.len();
    let age = (t - lot.since()).max(0) / 3600;
    let step = match age {
        0..=3 => 0.05,
        4..=11 => 0.10,
        12..=23 => 0.15,
        _ => 0.20,
    };
    let unit = short(b.own);
    let mut card = Card {
        title: title(lot, t),
        action: format!("Залишити {} {unit}", fmt(ask)),
        detail: String::new(),
        color: 0x96e9cd,
    };
    let floor = if n >= 3 {
        let median = (values[(n - 1) / 2] + values[n / 2]) / 2.;
        let mark = if loose {
            "Ширший пошук"
        } else {
            "Trade"
        };
        card.detail = format!(
            "{mark} · {n} продавців · медіана {} {unit} · від {} {unit}",
            fmt(median),
            fmt(values[0])
        );
        if ask <= median * 1.05 || (age < 4 && ask < median * 1.25) {
            return card;
        }
        (ask * (1. - step)).max(median)
    } else {
        card.detail = format!("Замало аналогів ({n}) · орієнтир лише за часом");
        card.color = 0xffcc72;
        if age < 4 || values.first().is_some_and(|v| ask <= *v) {
            return card;
        }
        ask * 0.90
    };
    if let Some(price) = b.target(ask, floor) {
        card.action = format!("Знизити до {price}");
        card.color = 0xffcc72;
    } else if age >= 4
        && ask >= 3.
        && n >= 3
        && ask - 1. >= (values[(n - 1) / 2] + values[n / 2]) / 2.
    {
        // For a 3–9 ex listing a 10% step rounds back to the original price.
        card.action = format!("Знизити до {} {unit}", fmt(ask - 1.));
        card.color = 0xffcc72;
    }
    card
}

pub(super) fn paused(lot: &Lot, time: i64, wait: u64) -> Card {
    let reason = format!("Ліміт Trade · пауза {wait} с · лише за часом, без порівняння");
    if let Some((amt, cur)) = lot.price.split_once(' ') {
        if let Ok(v) = amt.parse::<f64>() {
            if v.is_finite()
                && v >= 1.
                && !cur.is_empty()
                && lot
                    .recent
                    .as_ref()
                    .is_some_and(|(_, i)| i["stackSize"].as_u64().unwrap_or(1) == 1)
            {
                let empty = Poe2PriceTable::default();
                let b = Currency {
                    own: cur,
                    prices: &empty,
                    fresh: false,
                };
                let mut card = advise(lot, time, v, &b, &[], false);
                card.detail = reason;
                return card;
            }
        }
    }
    Card::note(
        title(lot, time),
        "Без ринкової оцінки",
        &format!("Ліміт Trade · повтори F8 через {wait} с"),
    )
}

pub(super) async fn check(
    lot: &Lot,
    seller: &str,
    league: &str,
    prices: &Poe2PriceTable,
    search: &GggRateLimiter,
    fetch: &GggRateLimiter,
    cancel: &AtomicBool,
) -> Result<Card> {
    ensure!(
        !lot.id.is_empty()
            && lot.id.len() <= 128
            && lot
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')),
        "Trade ID"
    );
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let row: Value;
    let i = if let Some((_, recent)) = lot
        .recent
        .as_ref()
        .filter(|(at, _)| at.elapsed() < Duration::from_secs(45))
    {
        recent.as_ref()
    } else {
        let url = format!("{}/fetch/{}?realm=poe2", trade::API, lot.id);
        row = trade_get_json(
            &client,
            fetch,
            &url,
            trade::TIMEOUT,
            Some(cancel),
            "Merchant F8",
        )
        .await?;
        let record = &row["result"][0];
        let live = trade::listing(record, seller, league).ok().flatten();
        ensure!(live.is_some_and(|l| lot.same_listing(&l)), "Лот змінився");
        &record["item"]
    };
    ensure!(i["stackSize"].as_u64().unwrap_or(1) == 1, "Стос предметів");
    let (amount, cur) = lot
        .price
        .split_once(' ')
        .filter(|(_, c)| !c.is_empty())
        .context("Немає валюти")?;
    let ask = amount
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .filter(|n| *n > 0.)
        .context("Немає ціни")?;
    let b = Currency {
        own: cur,
        prices,
        fresh: prices.league == league
            && (0..3600).contains(&(now() - prices.fetched_at.timestamp())),
    };
    let body = search_for(i, false).context("Без надійних фільтрів")?;
    let mut values = samples(
        &market::offers(&client, search, fetch, league, &body, Some(cancel))
            .await?
            .1,
        &b,
        seller,
        league,
        &lot.id,
    );
    let mut loose = false;
    if values.len() < 3 {
        if let Some(wider) = search_for(i, true).filter(|v| v != &body) {
            let page = market::offers(&client, search, fetch, league, &wider, Some(cancel))
                .await?
                .1;
            let more = samples(&page, &b, seller, league, &lot.id);
            if more.len() > values.len() {
                values = more;
                loose = true;
            }
        }
    }
    if !b.fresh && values.len() < 3 {
        bail!("Курс застарів")
    }
    Ok(advise(lot, now(), ask, &b, &values, loose))
}

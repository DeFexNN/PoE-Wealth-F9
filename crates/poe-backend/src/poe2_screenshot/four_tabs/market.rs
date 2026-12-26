#[cfg(test)]
mod tests;
use super::{
    details::{field, number, Item, Report},
    *,
};
use crate::{
    http_util::{trade_get_json, trade_post_json},
    rate_limit::GggRateLimiter,
    tracker::{TrackerCommand, TrackerHandle},
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, OnceLock},
};

fn dps(raw: &str) -> f64 {
    let aps = field(raw, "Attacks per Second:")
        .and_then(number)
        .unwrap_or_default();
    let damage = [
        "Physical Damage:",
        "Elemental Damage:",
        "Chaos Damage:",
        "Fire Damage:",
        "Lightning Damage:",
        "Cold Damage:",
    ];
    aps * damage
        .iter()
        .filter_map(|k| field(raw, k))
        .flat_map(|v| v.split(','))
        .filter_map(|p| {
            let (lo, hi) = p.split_once('-')?;
            Some((number(lo)? + number(hi)?) / 2.)
        })
        .sum::<f64>()
}
pub(super) fn stat(line: &str) -> Option<(u32, &'static str, f64)> {
    static IDS: OnceLock<HashMap<&str, &str>> = OnceLock::new();
    let ids = IDS.get_or_init(|| {
        include_str!("stats.tsv")
            .lines()
            .filter_map(|l| l.split_once('\t'))
            .collect()
    });
    let mut line = line.trim().trim_start_matches('+').to_ascii_lowercase();
    if line.starts_with('{')
        || line.contains(':')
        || line.starts_with('-')
        || line.contains("(implicit)")
        || line.contains("(rune)")
    {
        return None;
    }
    // Advanced descriptions give rolled values like +158(150-164).
    while let Some(start) = line.find('(') {
        let end = start + line[start..].find(')')?;
        let range = &line[start + 1..end];
        if !range.contains('-')
            || !range
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | ' ' | '+' | '%'))
        {
            return None;
        }
        line.replace_range(start..=end, "");
    }
    let pos = line.find(|c: char| c.is_ascii_digit())?;
    let end = pos
        + line[pos..]
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(line.len() - pos);
    let mut v = line[pos..end].parse::<f64>().ok()?;
    let mut pat = format!("{}#{}", &line[..pos], &line[end..]);
    if let Some(rest) = pat.strip_prefix("adds # to ") {
        let (hi, tail) = rest.split_once(' ')?;
        v = (v + hi.parse::<f64>().ok()?) / 2.;
        pat = format!("adds # to # {tail}");
    }
    if pat == "#% reduced attribute requirements" {
        pat = "#% increased attribute requirements".into();
        v = -v;
    }
    let id = ids.get(pat.as_str())?;
    let rank = if pat.contains("to level of") {
        10
    } else if pat.contains("movement speed")
        || pat.contains("maximum life")
        || pat.contains("to spirit")
    {
        9
    } else if pat.contains("resistance")
        || pat.contains("pack size")
        || pat.contains("quantity of items")
        || pat.contains("critical damage")
        || pat.contains("attack speed")
    {
        8
    } else if pat.contains("damage") || pat.contains("rarity") || pat.contains("maximum mana") {
        6
    } else {
        3
    };
    Some((rank, id, v))
}
fn category(c: &str) -> Option<&'static str> {
    Some(match c {
        "Helmets" => "armour.helmet",
        "Boots" => "armour.boots",
        "Gloves" => "armour.gloves",
        "Body Armours" => "armour.chest",
        "Shields" => "armour.shield",
        "Quivers" => "armour.quiver",
        "Rings" => "accessory.ring",
        "Belts" => "accessory.belt",
        "Amulets" => "accessory.amulet",
        "Crossbows" => "weapon.crossbow",
        "Bows" => "weapon.bow",
        "Traps" => "weapon.trap",
        "Wands" => "weapon.wand",
        "Sceptres" => "weapon.sceptre",
        "Daggers" => "weapon.dagger",
        "Staves" => "weapon.staff",
        "Quarterstaves" => "weapon.warstaff",
        "Spears" => "weapon.spear",
        "One Hand Maces" => "weapon.onemace",
        "Two Hand Maces" => "weapon.twomace",
        "Life Flasks" => "flask.life",
        "Mana Flasks" => "flask.mana",
        "Charms" => "flask.charm",
        "Jewels" => "jewel",
        "Tablets" => "map.tablet",
        _ => return None,
    })
}
pub fn query(it: &Item, broad: bool) -> Option<Value> {
    let mut q = json!({"status":{"option":"securable"},"stats":[]});
    let mut tf = json!({});
    let mut eq = json!({});
    let mut misc = json!({});
    let rare = it.rarity.to_ascii_lowercase();
    let raw = &it.raw;
    if raw
        .lines()
        .any(|l| l == "Untradeable" || l == "Account Bound" || l == "Quest Item")
        || it.class.contains("Quest")
    {
        return None;
    }
    let tier = it.map_tier();
    if matches!(rare.as_str(), "rare" | "normal" | "magic" | "unique") {
        tf["rarity"] = json!({"option":rare});
    }
    if let Some(t) = tier {
        tf["category"] = json!({"option":"map.waystone"});
        q["filters"]["map_filters"]["filters"]["map_tier"] = json!({"min":t,"max":t});
        misc["corrupted"] =
            json!({"option":if raw.lines().any(|s|s=="Corrupted"){"true"}else{"false"}});
        if !broad && t >= 14 {
            for (l, f) in [("Item Rarity:", "map_iir"), ("Pack Size:", "map_packsize")] {
                if let Some(v) = field(raw, l).and_then(number).filter(|v| *v >= 10.) {
                    q["filters"]["map_filters"]["filters"][f] = json!({"min":(v*0.8).floor()});
                }
            }
        }
    } else if rare == "unique" && it.base != it.name {
        q["name"] = json!(it.name);
        q["type"] = json!(it.base);
    } else if it.is_tablet() {
        tf["category"] = json!({"option":"map.tablet"});
        let b = it.base.split(" of ").next()?;
        if let Some(pair) = b
            .split_whitespace()
            .collect::<Vec<_>>()
            .windows(2)
            .find(|p| p[1] == "Tablet")
        {
            q["type"] = json!(pair.join(" "));
        }
    } else if rare == "magic" && it.base == it.name && category(&it.class).is_some() {
        tf["category"] = json!({"option":category(&it.class)});
    } else {
        q["type"] = json!(it.base);
    }
    if !matches!(rare.as_str(), "unique") && tier.is_none() {
        let d = dps(raw);
        if d > 0. {
            eq["dps"] = json!({"min":(d*if broad{0.77}else{0.90}).floor()});
            if let Some(v) = field(raw, "Critical Hit Chance:")
                .and_then(number)
                .filter(|v| !broad && *v >= 8.)
            {
                eq["crit"] = json!({"min":(v*9.).floor()/10.});
            }
        }
        for (l, f) in [
            ("Armour:", "ar"),
            ("Evasion Rating:", "ev"),
            ("Energy Shield:", "es"),
        ] {
            if let Some(v) = field(raw, l)
                .and_then(number)
                .filter(|v| *v >= if f == "es" { 120. } else { 350. })
            {
                eq[f] = json!({"min":(v*if broad{0.65}else{0.83}).floor()});
            }
        }
        if rare == "normal" || it.class == "Wombgifts" {
            if let Some(v) = field(raw, "Item Level:")
                .and_then(number)
                .filter(|v| *v >= 80.)
            {
                tf["ilvl"] = json!({"min":v});
            }
        }
        if matches!(rare.as_str(), "rare" | "magic") {
            let mut implicit = false;
            let mut stats = raw
                .lines()
                .filter_map(|line| {
                    if line.starts_with("{ ") || line == "--------" {
                        implicit = line.contains("Implicit Modifier");
                        None
                    } else if implicit {
                        None
                    } else {
                        stat(line)
                    }
                })
                .collect::<Vec<_>>();
            stats.sort_by_key(|(rank, _, v)| std::cmp::Reverse((*rank, *v as u32)));
            let mut ids = HashSet::new();
            let take = if broad {
                if eq == json!({}) && !it.is_tablet() && rare != "magic" {
                    1
                } else {
                    0
                }
            } else if d > 0. {
                2
            } else {
                3
            };
            let filters = stats
                .into_iter()
                .filter(|(_, id, _)| ids.insert(*id))
                .take(take)
                .map(|(rank, id, v)| {
                    let min = if rank == 10 {
                        v
                    } else {
                        (v * if broad { 0.68 } else { 0.85 } * 100.).floor() / 100.
                    };
                    let limit = if v < 0. {
                        json!({"max":min})
                    } else {
                        json!({"min":min})
                    };
                    json!({"id":format!("explicit.stat_{id}"),"value":limit})
                })
                .collect::<Vec<_>>();
            if !filters.is_empty() {
                q["stats"] = json!([{"type":"and","filters":filters}]);
            }
        }
    }
    if let Some(v) = field(raw, "Area Level:").and_then(number) {
        let range = match v as u32 {
            0..=44 => (1, 44),
            45..=59 => (45, 59),
            60..=74 => (60, 74),
            75..=79 => (75, 79),
            _ => (80, 100),
        };
        misc["area_level"] = json!({"min":range.0,"max":range.1});
        if it.class == "Inscribed Ultimatum" {
            if let Some(hint) = raw
                .lines()
                .find(|l| matches!(*l, "Victorious" | "Cowardly" | "Deadly"))
            {
                q["filters"]["map_filters"]["filters"]["ultimatum_hint"] = json!({"option":hint});
            }
        }
    }
    // A partly spent tablet should never be compared with a full tablet,
    // even on a broad search with the explicit modifiers relaxed.
    if let Some(v) = it.tablet_uses() {
        let rule = json!({"id":"pseudo.pseudo_number_of_uses_remaining","value":{"min":v,"max":v}});
        if let Some(filters) = q
            .pointer_mut("/stats/0/filters")
            .and_then(Value::as_array_mut)
        {
            filters.push(rule);
        } else {
            q["stats"] = json!([{"type":"and","filters":[rule]}]);
        }
    }
    if it.class.contains("Gem") {
        if let Some(v) = field(raw, "Level:").and_then(number) {
            misc["gem_level"] = json!({"min":v,"max":v});
        }
    }
    if raw.lines().any(|l| l == "Corrupted") {
        misc["corrupted"] = json!({"option":"true"});
    }
    for (group, v) in [
        ("type_filters", tf),
        ("equipment_filters", eq),
        ("misc_filters", misc),
    ] {
        if v != json!({}) {
            q["filters"][group]["filters"] = v;
        }
    }
    if q.get("type").is_none()
        && tier.is_none()
        && !it.is_tablet()
        && q["stats"] == json!([])
        && q["filters"]["equipment_filters"].is_null()
    {
        return None;
    }
    Some(json!({"query":q,"sort":{"price":"asc"}}))
}
pub(super) fn exchange(cur: &str, prices: &Poe2PriceTable) -> f64 {
    match cur {
        "exalted" => 1.,
        "divine" => prices.divine_exalted,
        "chaos" if prices.divine_chaos > 0. => prices.divine_exalted / prices.divine_chaos,
        _ => prices
            .by_name
            .values()
            .find(|v| v.id == cur)
            .map_or(0., |v| v.exalted_value),
    }
}
fn estimate(data: &Value, prices: &Poe2PriceTable) -> (f64, usize) {
    let mut sellers = HashSet::new();
    let mut all = Vec::new();
    for row in data["result"].as_array().into_iter().flatten() {
        let l = &row["listing"];
        let p = &l["price"];
        let Some(cur) = p["currency"].as_str() else {
            continue;
        };
        let Some(amt) = p["amount"].as_f64() else {
            continue;
        };
        let rate = exchange(cur, prices);
        let v = amt * rate;
        if v <= 0. || !v.is_finite() {
            continue;
        }
        if let Some(name) = l["account"]["name"].as_str() {
            if !sellers.insert(name) {
                continue;
            }
        }
        all.push(v)
    }
    all.sort_by(f64::total_cmp);
    let n = all.len();
    (
        if n == 0 {
            0.
        } else {
            (all[(n - 1) / 2] + all[n / 2]) / 2.
        },
        n,
    )
}
async fn fetch_once(
    h: &TrackerHandle,
    client: &reqwest::Client,
    p: &Poe2PriceTable,
    league: &str,
    body: &Value,
) -> Result<(u32, f64, usize, String)> {
    let (total, resp, id) = offers(
        client,
        &h.trade_search_limiter,
        &h.trade_fetch_limiter,
        league,
        body,
        None,
    )
    .await?;
    let (ex, n) = estimate(&resp, p);
    Ok((total, ex, n, id))
}

pub(super) async fn offers(
    client: &reqwest::Client,
    search: &GggRateLimiter,
    fetch: &GggRateLimiter,
    league: &str,
    body: &Value,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(u32, Value, String)> {
    let api = "https://www.pathofexile.com/api/trade2";
    let url = format!("{api}/search/poe2/{}", urlencoding::encode(league));
    let wait = Duration::from_secs(12);
    let v: Value = trade_post_json(client, search, &url, body, wait, cancel, "Trade").await?;
    let total = v["total"].as_u64().unwrap_or(0) as u32;
    let ids = v["result"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| {
            s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .take(10)
        .collect::<Vec<_>>();
    let query_id = v["id"].as_str().context("Trade ID")?;
    if ids.is_empty() {
        return Ok((total, json!({"result":[]}), query_id.to_string()));
    }
    let url = format!(
        "{api}/fetch/{}?query={}&realm=poe2",
        ids.join(","),
        urlencoding::encode(query_id)
    );
    let resp: Value = trade_get_json(client, fetch, &url, wait, cancel, "Trade").await?;
    Ok((total, resp, query_id.to_string()))
}
// Transient errors must not strand every remaining item. The shared
// limiter enforces Retry-After for both search and fetch on every attempt.
async fn fetch(
    h: &TrackerHandle,
    client: &reqwest::Client,
    p: &Poe2PriceTable,
    league: &str,
    body: &Value,
) -> Result<(u32, f64, usize, String)> {
    for delay in [5, 20] {
        let res = fetch_once(h, client, p, league, body).await;
        if !res.as_ref().err().is_some_and(|e| {
            ["429", "request failed", "HTTP 50", "Invalid JSON"]
                .iter()
                .any(|k| e.to_string().contains(k))
        }) {
            return res;
        }
        tokio::time::sleep(Duration::from_secs(delay)).await;
    }
    fetch_once(h, client, p, league, body).await
}
fn cooldown_path() -> PathBuf {
    folder().join(".trade-resume")
}
static RESTORED_UNTIL: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
pub fn restored_wait() -> f32 {
    let until = RESTORED_UNTIL.load(std::sync::atomic::Ordering::Relaxed);
    (until - chrono::Utc::now().timestamp()).max(0) as f32
}
fn next_search() -> i64 {
    fs::read_to_string(cooldown_path())
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or_default()
}
pub fn start(
    h: TrackerHandle,
    client: reqwest::Client,
    prices: Arc<Poe2PriceTable>,
    mut report: Report,
    snap: Option<i64>,
) {
    tokio::spawn(async move {
        let (league, stamp) = (report.league.clone(), report.stamp.clone());
        let active = || {
            let s = h.state.lock();
            s.config.poe2_league == league
                && s.screenshot_consent
                    .as_ref()
                    .is_some_and(|c| c.screen_capture_allowed)
                && s.f9_report.as_ref().is_some_and(|r| r.stamp == stamp)
        };
        if !active() {
            return;
        }
        let dir = folder().join(&report.stamp);
        // Restore a previous run that was still in the queue when the app closed.
        // Old builds included full-stack listings for almost spent tablets.
        for row in &mut report.rows {
            if row.tablet_uses().is_some_and(|n| n < 10) && row.query.is_some() {
                let new_query = query(row, false);
                if new_query != row.query {
                    row.query = new_query;
                    row.price = 0.;
                    row.samples = 0;
                    row.listings = 0;
                    row.checked = 0;
                    row.broad = false;
                    row.trade_id.clear();
                    row.source = "У черзі Trade".into();
                }
            }
        }
        report.refresh_catalog(&prices);
        let mut queue: Vec<_> = report
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.query.is_some() && r.samples == 0)
            .map(|(i, _)| i)
            .collect();
        queue.sort_by_key(|&i| {
            let r = &report.rows[i];
            if r.tab == 3 {
                0
            } else if r.map_tier().is_some_and(|x| x >= 14) {
                1
            } else if r.is_tablet() {
                2
            } else if r.map_tier().is_some() {
                4
            } else {
                3
            }
        });
        if !queue.is_empty() {
            let saved = report.write(&dir).is_ok();
            let _ = h.cmd_tx.send(TrackerCommand::FourQuotes(
                Arc::new(report.clone()),
                snap,
                saved,
            ));
        }
        let mut seen = HashSet::new();
        let progress = |msg: String| {
            let _ = fs::write(
                dir.join("trade-status.txt"),
                format!("{} · {msg}\n", chrono::Local::now().format("%H:%M:%S")),
            );
            h.request_repaint();
        };
        let mut last_resume = 0;
        let mut previous_search = None::<std::time::Instant>;
        for i in queue {
            if !active() {
                return;
            }
            let Some(q) = report.rows[i].query.clone() else {
                continue;
            };
            if !seen.insert(q.to_string()) {
                continue;
            }
            let subject = format!(
                "{} {} · {}",
                NAMES[report.rows[i].tab],
                details::coord(report.rows[i].cell),
                report.rows[i].base
            );
            let resume = next_search();
            if resume > chrono::Utc::now().timestamp()
                && resume <= chrono::Utc::now().timestamp() + 3605
            {
                RESTORED_UNTIL.store(resume, std::sync::atomic::Ordering::Relaxed);
                progress(format!(
                    "{subject} · пауза Trade до {}",
                    chrono::DateTime::from_timestamp(resume, 0)
                        .unwrap_or_default()
                        .with_timezone(&chrono::Local)
                        .format("%H:%M:%S")
                ));
                while active() && chrono::Utc::now().timestamp() < resume {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                if !active() {
                    return;
                }
            }
            // Leave room for manual checks by the player. Price equipment first,
            // pace the larger background map queue more conservatively.
            let delay = if report.rows[i].tab == 3 { 3 } else { 11 };
            let mut request = async |body: &Value| {
                while previous_search.is_some_and(|t| t.elapsed() < Duration::from_secs(delay)) {
                    if !active() {
                        return Err(anyhow::anyhow!("Cancelled"));
                    }
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                previous_search = Some(std::time::Instant::now());
                progress(format!("{subject} · запит Trade"));
                let task = fetch(&h, &client, &prices, &report.league, body);
                tokio::pin!(task);
                loop {
                    tokio::select! {
                        result=&mut task => break result,
                        _=tokio::time::sleep(Duration::from_secs(1)) => {
                            if !active(){break Err(anyhow::anyhow!("Cancelled"));}
                            let search=h.trade_search_limiter.snapshot();
                            let fetch=h.trade_fetch_limiter.snapshot();
                            let wait=search.waiting_secs.max(fetch.waiting_secs).ceil() as i64;
                            if wait>3 {
                                let now=chrono::Utc::now().timestamp();
                                let until=now+wait+1;
                                if (last_resume-until).abs()>2 {
                                    last_resume=until;
                                    let _=fs::write(cooldown_path(),until.to_string());
                                    let time=chrono::DateTime::from_timestamp(until,0).unwrap_or_default().with_timezone(&chrono::Local);
                                    progress(format!("{subject} · ліміт Trade до {} · відповідей 429 за сеанс {}",time.format("%H:%M:%S"),search.total_429s+fetch.total_429s));
                                }
                            }
                        }
                    }
                }
            };
            let mut result = request(&q).await;
            let mut broad = false;
            if matches!(result, Ok((0, ..))) && active() {
                if let Some(q2) = query(&report.rows[i], true).filter(|q2| *q2 != q) {
                    result = request(&q2).await;
                    broad = true;
                }
            }
            if !active() {
                return;
            }
            let stop = result.as_ref().err().is_some_and(|e| {
                ["429", "403", "401"]
                    .iter()
                    .any(|k| e.to_string().contains(k))
            });
            for r in &mut report.rows {
                if r.query.as_ref() != Some(&q) {
                    continue;
                }
                r.checked = chrono::Utc::now().timestamp();
                match &result {
                    Ok((total, ex, n, query_id)) => {
                        r.trade_id = query_id.clone();
                        r.listings = *total;
                        r.samples = *n;
                        r.broad = broad;
                        if *ex > 0. {
                            r.price = *ex;
                            r.source = if broad {
                                "Trade · ширше"
                            } else if *n < 4 {
                                "Trade · мало лотів"
                            } else {
                                "Trade"
                            }
                            .into()
                        } else if r.price <= 0. {
                            r.source = if *total > 0 {
                                "Немає курсу"
                            } else {
                                "Немає лотів"
                            }
                            .into()
                        }
                    }
                    Err(_) if r.price == 0. => r.source = "Trade недоступний".into(),
                    _ => {}
                }
            }
            if stop {
                for r in &mut report.rows {
                    if r.source == "У черзі Trade" {
                        r.source = "Пауза Trade".into()
                    }
                }
            }
            let current = h.state.lock().poe2_prices.clone();
            report.refresh_catalog(&current);
            let saved = report.write(&dir).is_ok();
            let _ = h.cmd_tx.send(TrackerCommand::FourQuotes(
                Arc::new(report.clone()),
                snap,
                saved,
            ));
            if stop {
                progress(format!(
                    "{subject} · Trade призупинено через обмеження доступу або ліміт"
                ));
                return;
            }
        }
        progress(format!(
            "Чергу завершено · є ціна для {}/{}",
            report.rows.iter().filter(|r| r.price > 0.).count(),
            report.rows.len()
        ));
    });
}

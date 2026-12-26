//! Read only public, instant-buy listings. No login, cookies or screenshot uploads.
use super::*;
use crate::{
    http_util::{trade_get_json, trade_post_json},
    rate_limit::GggRateLimiter,
};
use serde_json::{json, Value};
use std::collections::HashSet;

pub(super) const API: &str = "https://www.pathofexile.com/api/trade2";
pub(super) const TIMEOUT: Duration = Duration::from_secs(12);

pub(super) fn listing(row: &Value, seller: &str, league: &str) -> Result<Option<Lot>> {
    let l = &row["listing"];
    let i = &row["item"];
    ensure!(
        l["account"]["name"]
            .as_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(seller))
            && i["league"].as_str() == Some(league),
        "Невірний продавець або ліга"
    );
    let stash = &l["stash"];
    if stash["name"]
        .as_str()
        .context("Trade не повернув вкладку")?
        != TAB
    {
        return Ok(None);
    }
    let number = |v: &Value| -> Result<u8> {
        Ok(v.as_u64().context("Немає координат Trade")?.try_into()?)
    };
    let indexed =
        chrono::DateTime::parse_from_rfc3339(l["indexed"].as_str().context("Немає часу Trade")?)?
            .timestamp();
    let name = i["name"]
        .as_str()
        .filter(|n| !n.is_empty())
        .or_else(|| i["typeLine"].as_str())
        .unwrap_or("Item");
    let price = &l["price"];
    Ok(Some(Lot {
        recent: Some((Instant::now(), Arc::new(i.clone()))),
        id: i["id"].as_str().context("Trade item ID")?.to_string(),
        first_index: None,
        x: number(&stash["x"])?,
        y: number(&stash["y"])?,
        w: number(&i["w"])?,
        h: number(&i["h"])?,
        indexed,
        name: name.to_string(),
        price: format!(
            "{} {}",
            price["amount"],
            price["currency"].as_str().unwrap_or("")
        ),
    }))
}

pub(super) async fn fetch(
    seller: &str,
    league: &str,
    search: &GggRateLimiter,
    fetch: &GggRateLimiter,
    cancel: &AtomicBool,
) -> Result<Book> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let url = format!("{API}/search/poe2/{}", urlencoding::encode(league));
    let mut lots = vec![];
    let mut seen = HashSet::<String>::new();
    // A 12x12 tab may have more than Trade's first 100 search hits.
    for order in ["asc", "desc"] {
        let body = json!({"query":{"status":{"option":"securable"},"stats":[],
            "filters":{"trade_filters":{"filters":{"account":{"input":seller}}}}},
            "sort":{"indexed":order}});
        let v: Value = trade_post_json(
            &client,
            search,
            &url,
            &body,
            TIMEOUT,
            Some(cancel),
            "Merchant",
        )
        .await?;
        let total = v["total"].as_u64().context("Trade total")? as usize;
        let id = urlencoding::encode(v["id"].as_str().context("Trade search")?);
        let mut ids = vec![];
        for item in v["result"].as_array().context("Trade result")? {
            let key = item.as_str().context("Trade ID")?;
            ensure!(
                (1..=128).contains(&key.len())
                    && key
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
                "Trade ID"
            );
            if !seen.contains(key) {
                ids.push(key);
            }
        }
        ensure!(ids.len() <= 144, "Забагато результатів Trade");
        for batch in ids.chunks(10) {
            let url = format!("{API}/fetch/{}?query={id}&realm=poe2", batch.join(","));
            let page: Value =
                trade_get_json(&client, fetch, &url, TIMEOUT, Some(cancel), "Merchant").await?;
            for row in page["result"].as_array().context("Trade listings")? {
                if row.is_null() {
                    continue;
                }
                let key = row["item"]["id"].as_str().context("Trade item ID")?;
                ensure!(batch.contains(&key), "Невідповідність Trade ID");
                if seen.insert(key.to_string()) {
                    if let Some(lot) = listing(row, seller, league)? {
                        lots.push(lot);
                    }
                }
            }
        }
        if seen.len() >= total || v["result"].as_array().is_some_and(|a| a.len() >= total) {
            break;
        }
        ensure!(order == "asc", "Trade повернув неповний список");
    }
    lots.sort_by_key(|l| l.indexed);
    let book = Book {
        seller: seller.into(),
        league: league.into(),
        updated: now(),
        lots,
    };
    book.validate(seller, league)?;
    Ok(book)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_and_timestamp() {
        let mut v = json!({"item":{"id":"abc","name":"A","league":"L","w":2,"h":4},
          "listing":{"account":{"name":"Player#0001"},"indexed":"2026-12-21T04:19:29Z",
          "stash":{"name":"5","x":2,"y":4},"price":{"amount":2,"currency":"chaos"}}});
        let lot = listing(&v, "player#0001", "L").unwrap().unwrap();
        assert_eq!((lot.x, lot.y, lot.w, lot.h), (2, 4, 2, 4));
        assert_eq!(lot.price, "2 chaos");
        assert_eq!(
            lot.indexed,
            chrono::DateTime::parse_from_rfc3339("2026-12-21T06:19:29+02:00")
                .unwrap()
                .timestamp()
        );
        assert!(listing(&v, "other", "L").is_err());
        assert!(listing(&v, "Player#0001", "Other").is_err());
        v["listing"]["stash"]["name"] = json!("6");
        assert!(listing(&v, "Player#0001", "L").unwrap().is_none());
    }

    #[test]
    #[ignore = "Opt-in public Trade integration using MERCHANT_SELLER and MERCHANT_LEAGUE"]
    fn live() {
        let seller = std::env::var("MERCHANT_SELLER").unwrap();
        let league = std::env::var("MERCHANT_LEAGUE").unwrap();
        let book = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(fetch(
                &seller,
                &league,
                &GggRateLimiter::new_trade_search(),
                &GggRateLimiter::new_trade_fetch(),
                &AtomicBool::new(false),
            ))
            .unwrap();
        let path =
            PathBuf::from(std::env::var_os("RUNE_QA").unwrap()).join("merchant-qa/live.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, serde_json::to_vec_pretty(&book).unwrap()).unwrap();
        println!("Live Trade · {} listings in tab {}", book.lots.len(), TAB);
    }
}

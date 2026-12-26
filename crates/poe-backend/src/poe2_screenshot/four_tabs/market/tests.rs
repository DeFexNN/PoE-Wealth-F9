use super::*;
use crate::poe2_screenshot::four_tabs::details::{coord, occupied};
const TRAP:&str="Item Class: Traps\r\nRarity: Rare\r\nCorruption Gear\r\nMechanised Trap\r\n--------\r\nPhysical Damage: 41-75\r\nFire Damage: 7-13 (augmented)\r\nCritical Hit Chance: 11.60% (augmented)\r\nAttacks per Second: 1.75\r\n--------\r\nItem Level: 80\r\n--------\r\nAdds 7 to 13 Fire Damage\r\n35% reduced Attribute Requirements\r\nLeeches 5.04% of Physical Damage as Mana\r\n16% increased Critical Hit Chance";
const STACK:&str="Item Class: Stackable Currency\nRarity: Currency\nExalted Orb\n--------\nStack Size: 20/20\n--------\nAugments a rare item";
#[test]
fn parse_items_and_group_cells() {
    let mut r = Report::default();
    for cell in [130, 131, 142, 143] {
        r.add(Item::parse(3, cell, TRAP).unwrap());
    }
    for cell in [10, 11] {
        r.add(Item::parse(0, cell, STACK).unwrap());
    }
    assert_eq!(r.rows.len(), 3);
    assert_eq!(r.rows[1].quantity + r.rows[2].quantity, 40);
    assert_eq!(coord(r.rows[0].cell), "K11");
    assert!(Item::parse(1, 0, "private clipboard text").is_none());
    assert!(Item::parse(1, 0, "Rarity: Rare\n").is_none());
    let q = query(&r.rows[0], false).unwrap();
    assert_eq!(q["query"]["type"], "Mechanised Trap");
    assert_eq!(dps(TRAP), 119.);
    assert_eq!(
        q["query"]["filters"]["equipment_filters"]["filters"]["crit"]["min"],
        10.4
    );
    assert!(q["query"]["stats"][0]["filters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["id"] == "explicit.stat_669069897"));
}
#[test]
fn tower_shields_and_adjacent_items() {
    let raw =
        "Item Class: Tower Shields\nRarity: Normal\nTawhoan Tower Shield\n--------\nArmour: 260";
    let mut r = Report::default();
    // Two identical 2x4 shields side by side and one in another tab.
    for y in 7..11 {
        for x in 1..5 {
            r.add(Item::parse(3, y * 12 + x, raw).unwrap());
        }
    }
    r.add(Item::parse(2, 85, raw).unwrap());
    assert_eq!(
        r.rows.iter().map(|x| (x.tab, x.cell)).collect::<Vec<_>>(),
        [(3, 85), (3, 87), (2, 85)]
    );
    let spear = raw
        .replace("Tower Shields", "Spears")
        .replace("Tawhoan Tower Shield", "Spear");
    for x in 0..2 {
        r.add(Item::parse(0, x, &spear).unwrap());
    }
    assert_eq!(r.rows.len(), 5);
}
#[test]
#[ignore = "local unmodified F9 report and matching 634px grid screenshots"]
fn coverage_of_saved_grids() {
    let src = PathBuf::from(std::env::var_os("F9_TEST_GRID").unwrap());
    let report = Report::load(&src).unwrap();
    for tab in 0..4 {
        let img = image::open(src.join(format!("{}.png", tab + 1)))
            .unwrap()
            .into_rgba8();
        let cells = occupied(&img);
        assert_eq!(cells.len(), report.visited[tab]);
        let mut covered = vec![];
        let mut count = 0;
        for row in report.rows.iter().filter(|r| r.tab == tab) {
            let parsed = Item::parse(tab, row.cell, &row.raw).unwrap();
            assert_eq!((&parsed.name, parsed.quantity), (&row.name, row.quantity));
            let (w, h) = parsed.size();
            assert!(row.cell % 12 + w <= 12 && row.cell / 12 + h <= 12);
            for y in 0..h {
                for x in 0..w {
                    covered.push(row.cell + y * 12 + x);
                }
            }
            count += 1;
        }
        covered.sort_unstable();
        assert_eq!(covered, cells, "coverage of tab {}", tab + 1);
        println!("{}: {} items in {} cells", NAMES[tab], count, covered.len());
    }
}
#[test]
fn advanced_descriptions_and_stack_grouping() {
    for sep in ["\u{a0}", "\u{202f}", " ", ","] {
        let text = STACK.replace("20/20", &format!("1{sep}000/1{sep}000"));
        assert_eq!(Item::parse(1, 67, &text).unwrap().quantity, 1000);
    }
    let text="Item Class: Sceptres\nRarity: Magic\nBlue Clasped Sceptre of Renown\n--------\n{ Implicit Modifier }\n+32(30-34) to maximum Life\n--------\n{ Prefix Modifier \"Blue\" (Tier: 1) — Mana }\n+158(150-164) to maximum Mana\n{ Suffix Modifier \"of Renown\" (Tier: 1) }\nAllies in your Presence have 16(14-16)% increased Attack Speed";
    let r = Item::parse(3, 2, text).unwrap();
    let a = query(&r, false).unwrap();
    assert_eq!(a["query"]["type"], "Clasped Sceptre");
    assert_eq!(
        a["query"]["stats"][0]["filters"].as_array().unwrap().len(),
        2
    );
    assert_eq!(query(&r, true).unwrap()["query"]["stats"], json!([]));
    assert_eq!(
        stat("Adds 19(16-20) to 28(25-31) Cold damage to Attacks"),
        Some((6, "4067062424", 23.5))
    );
    assert_eq!(stat("Adds 19 to 28 Cold Damage (rune)"), None);
    let s = "Item Class: Trial Coins\nRarity: Currency\nDjinn Barya\n--------\nArea Level: 80";
    let coin = Item::parse(2, 1, s).unwrap();
    assert!(coin.title().contains("B1"));
    assert_eq!(
        query(&coin, false).unwrap()["query"]["filters"]["misc_filters"]["filters"]["area_level"]
            ["min"],
        80
    );
}
#[test]
#[ignore = "offline replay of an existing local capture into a fresh directory"]
fn reprocess_snapshot() {
    let Some(path) = std::env::var_os("F9_REPROCESS_SOURCE") else {
        return;
    };
    let src = PathBuf::from(path);
    let dest = PathBuf::from(std::env::var_os("F9_REPROCESS_OUT").unwrap());
    let old = Report::load(&src).unwrap();
    let prices = Poe2PriceTable::load_any_cached(&old.league).unwrap();
    let mut out = Report {
        stamp: dest.file_name().unwrap().to_str().unwrap().into(),
        rows: vec![],
        ..old.clone()
    };
    for item in &old.rows {
        let mut row = Item::parse(item.tab, item.cell, &item.raw).unwrap();
        assert_eq!(row.quantity, item.quantity);
        row.from_image = item.from_image;
        out.add(row);
    }
    assert_eq!(out.rows.len(), old.rows.len());
    out.plan(&prices, Some(&old));
    fs::create_dir(&dest).unwrap();
    for n in 1..=4 {
        let file = format!("{n}.png");
        fs::copy(src.join(&file), dest.join(file)).unwrap();
    }
    out.write(&dest).unwrap();
    let b = restore(&dest, &prices).unwrap();
    assert_eq!(b.report.unwrap().rows.len(), old.rows.len());
    for r in out.rows.iter().filter(|r| r.tab == 3) {
        assert!(r.query.is_some(), "{}", r.name);
        println!("{} {} {}", coord(r.cell), r.base, r.source);
    }
}
#[test]
fn waystone_tier_and_mods() {
    let raw="Item Class: Waystones\nRarity: Rare\nBlood Progression\nWaystone (Tier 15)\n--------\nPack Size: +23%\nItem Rarity: +48%\n--------\nCorrupted";
    let r = Item::parse(2, 3, raw).unwrap();
    let x = query(&r, false).unwrap();
    let f = &x["query"]["filters"];
    assert_eq!(
        f["map_filters"]["filters"]["map_tier"],
        json!({"min":15,"max":15})
    );
    assert_eq!(f["misc_filters"]["filters"]["corrupted"]["option"], "true");
    assert_eq!(f["map_filters"]["filters"]["map_packsize"]["min"], 18.);
    let mut r = Item::parse(3, 130, TRAP).unwrap();
    r.query = query(&r, false);
    assert!(r
        .url("Conquerors of Wraeclast")
        .unwrap()
        .contains("/Conquerors%20of%20Wraeclast/H4sI"));
    use base64::Engine;
    for relaxed in [false, true] {
        r.broad = relaxed;
        let url = r.url("Conquerors of Wraeclast").unwrap();
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(url.rsplit('/').next().unwrap())
            .unwrap();
        let decoded: Value =
            serde_json::from_reader(flate2::read::GzDecoder::new(&bytes[..])).unwrap();
        assert_eq!(decoded, query(&r, relaxed).unwrap()["query"]);
    }
    r.trade_id = "ABcd9".into();
    assert!(r
        .url("Conquerors of Wraeclast")
        .unwrap()
        .ends_with("/Conquerors%20of%20Wraeclast/ABcd9"));
}
#[test]
fn tablets_match_remaining_uses_even_on_relaxed_query() {
    for count in ["1 use remaining", "6 uses remaining", "10 uses remaining"] {
        let raw=format!("Item Class: Tablet\nRarity: Magic\nDelirium Tablet\n--------\n{{ Implicit Modifier }}\nAdds a Mirror of Delirium to a Map\n{count}\n--------\n{{ Prefix Modifier }}\n6(5-7)% increased Pack Size in Map");
        let r = Item::parse(2, 86, &raw).unwrap();
        for broad in [true, false] {
            let q = query(&r, broad).unwrap();
            let filters = q["query"]["stats"][0]["filters"].as_array().unwrap();
            let n = count
                .split_whitespace()
                .next()
                .unwrap()
                .parse::<u32>()
                .unwrap();
            assert!(filters
                .iter()
                .any(|s| s["id"] == "pseudo.pseudo_number_of_uses_remaining"
                    && s["value"] == json!({"min":n,"max":n})));
            assert_eq!(filters.len(), if broad { 1 } else { 2 });
        }
    }
}
#[test]
fn different_sellers_median() {
    let listings = json!({"result":[
        {"listing":{"account":{"name":"a"},"price":{"currency":"exalted","amount":1}}},
        {"listing":{"account":{"name":"a"},"price":{"currency":"exalted","amount":1}}},
        {"listing":{"account":{"name":"b"},"price":{"currency":"divine","amount":1}}},
        {"listing":{"account":{"name":"c"},"price":{"currency":"chaos","amount":2}}},
        {"listing":{"account":{"name":"d"},"price":{"currency":"not-real","amount":500}}}
    ]});
    let p = Poe2PriceTable {
        divine_exalted: 300.,
        divine_chaos: 30.,
        ..Default::default()
    };
    assert_eq!(estimate(&listings, &p), (20., 3));
}
#[test]
fn report_roundtrip() {
    let p = Poe2PriceTable::default();
    let dir =
        std::env::temp_dir().join(format!("f9-unit-{}", chrono::Utc::now().timestamp_micros()));
    fs::create_dir(&dir).unwrap();
    let mut r = Report {
        league: p.league.clone(),
        stamp: dir.file_name().unwrap().to_str().unwrap().into(),
        ..Default::default()
    };
    r.add(Item::parse(3, 130, TRAP).unwrap());
    r.add(Item::parse(0, 10, STACK).unwrap());
    r.rows[0].price = 32.5;
    r.write(&dir).unwrap();
    r.write(&dir).unwrap();
    let b = restore(&dir, &p).unwrap();
    assert_eq!(b.grids[3].0.len(), 1);
    assert_eq!(b.grids[0].0[0].quantity, 20);
    assert_eq!(b.report.unwrap().rows[0].price, 32.5);
    assert!(fs::read_to_string(dir.join("items.tsv"))
        .unwrap()
        .contains("Fire Damage: 7-13"));
    for name in ["summary.txt", "details.json", "items.tsv"] {
        fs::remove_file(dir.join(name)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
#[test]
#[ignore = "local screenshot fixture directory"]
fn real_grids() {
    let dir = PathBuf::from(std::env::var_os("F9_TEST_GRID").unwrap());
    for (n, expected) in [49, 94, 39, 31].into_iter().enumerate() {
        let image = image::open(dir.join(format!("{}.png", n + 1)))
            .unwrap()
            .into_rgba8();
        let cells = occupied(&image);
        println!("{} {}", n + 1, cells.len());
        assert_eq!(cells.len(), expected);
    }
}
#[tokio::test]
#[ignore = "opt-in live public Trade search"]
async fn public_listings() {
    let h = TrackerHandle::dummy_for_test();
    let client = reqwest::Client::new();
    let league = "Conquerors of Wraeclast";
    let table = Poe2PriceTable::load_any_cached(league).unwrap();
    let r = Item::parse(3, 130, TRAP).unwrap();
    let q = query(&r, false).unwrap();
    let (n, ex, k, id) = fetch(&h, &client, &table, league, &q).await.unwrap();
    println!("Filtered Trade test · {n} listings, {k} sellers, {ex:.3} ex");
    assert!(n > 0 && k > 0 && ex > 0. && !id.is_empty());
}

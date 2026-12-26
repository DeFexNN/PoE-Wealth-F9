use super::*;
fn lot() -> Lot {
    Lot {
        recent: None,
        id: "a".into(),
        x: 10,
        y: 5,
        w: 2,
        h: 2,
        first_index: Some(300),
        indexed: 500,
        name: "Thing".into(),
        price: "20 exalted".into(),
    }
}
#[test]
fn all_cells_and_edges() {
    for n in 0..144 {
        let x = 17 + n % 12 * 105 / 2 + 26;
        let y = 161 + n / 12 * 105 / 2 + 26;
        assert_eq!(cell(x, y), Some(n as usize));
    }
    for (x, y) in [(16, 161), (647, 175), (576, 160), (300, 791), (-15, 12)] {
        assert_eq!(cell(x, y), None)
    }
    assert_eq!(cell(646, 790), Some(143));
    let l = lot();
    for slot in [70, 71, 82, 83] {
        assert!(l.cells().any(|c| c == slot))
    }
    for other in [
        Lot {
            id: "b".into(),
            ..lot()
        },
        Lot { x: 0, ..lot() },
        Lot {
            price: "10 exalted".into(),
            ..lot()
        },
    ] {
        assert!(!l.same_listing(&other));
    }
}
#[test]
fn own_and_duplicate_sellers_out_currency_in() {
    let p = Poe2PriceTable {
        divine_exalted: 300.,
        divine_chaos: 30.,
        ..Default::default()
    };
    let mut b = Currency {
        own: "exalted",
        prices: &p,
        fresh: true,
    };
    let row = |name: &str, amount: f64, currency: &str| json!({"listing":{"price":{"currency":currency,"amount":amount},"account":{"name":name}},"item":{"league":"L","id":"other"}});
    let page = json!({"result":[row("Me",1.,"exalted"),row("one",2.,"chaos"),row("One",3.,"chaos"),row("two",1.,"divine"),row("three",14.,"exalted"),row("four",1.,"unknown"),row("five",-2.,"chaos"),null]});
    assert_eq!(samples(&page, &b, "me", "L", "a"), vec![14., 20., 300.]);
    b.fresh = false;
    assert_eq!(samples(&page, &b, "me", "L", "a"), vec![14.]);
    assert!(samples(&page, &b, "me", "L2", "a").is_empty());
}
#[test]
fn four_hour_threshold_median_and_minimum() {
    let p = Poe2PriceTable {
        divine_exalted: 300.,
        divine_chaos: 30.,
        ..Default::default()
    };
    let b = Currency {
        own: "exalted",
        prices: &p,
        fresh: true,
    };
    let t = lot().since() + 4 * 3600;
    let peers = [1., 16., 18., 40.];
    let draft = |at, amt, v: &[f64]| advise(&lot(), at, amt, &b, v, false).action;
    assert_eq!(draft(t - 1, 20., &peers), "Залишити 20 ex");
    assert_eq!(draft(t, 20., &peers), "Знизити до 18 ex");
    assert_eq!(draft(t, 17., &peers), "Залишити 17 ex");
    assert_eq!(draft(t, 3., &[1., 2., 2.]), "Знизити до 2 ex");
    assert_eq!(draft(t, 1., &[]), "Залишити 1 ex");
    assert_eq!(draft(t + 24 * 3600, 100., &peers), "Знизити до 80 ex");
    assert!(advise(&lot(), t, 20., &b, &[], false)
        .detail
        .contains("лише за часом"));
    let d = Currency { own: "divine", ..b };
    assert_eq!(
        advise(&lot(), t, 1., &d, &[0.4, 0.5, 0.7], true).action,
        "Знизити до 270 ex"
    );
}
#[test]
fn real_mod_shapes() {
    let item = json!({"rarity":"Rare","baseType":"Flexed Crossbow","name":"Miracle Core","extended":{"dps":377.6},
    "explicitMods":[{"description":"+3 to Level of all [Projectile] Skills","hash":"stat.explicit.stat_1202301673"},"+149 to maximum Life",{"description":"33% increased Other","hash":"invalid"}]});
    for loose in [true, false] {
        let q = search_for(&item, loose).unwrap();
        let q = &q["query"];
        assert_eq!(q["type"], "Flexed Crossbow");
        let rules = q["stats"][0]["filters"].as_array().unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0]["id"], "explicit.stat_1202301673");
        assert_eq!(rules[0]["value"]["min"], 3.);
        assert!(
            q["filters"]["equipment_filters"]["filters"]["dps"]["min"]
                .as_f64()
                .unwrap()
                >= 300.
        );
    }
    let q = search_for(
        &json!({"rarity":"Unique","baseType":"Double Belt","name":"Bijouborne","corrupted":true}),
        false,
    )
    .unwrap();
    assert_eq!(q["query"]["name"], "Bijouborne");
    assert_eq!(
        q["query"]["filters"]["misc_filters"]["filters"]["corrupted"]["option"],
        "true"
    );
    let waystone = json!({"rarity":"Rare","baseType":"Waystone (Tier 15)","properties":[{"name":"[Pack|Pack Size]","values":[["+17%",1]]}]});
    let q = search_for(&waystone, false).unwrap();
    assert_eq!(
        q["query"]["filters"]["map_filters"]["filters"]["map_tier"]["min"],
        15
    );
    assert_eq!(
        q["query"]["filters"]["map_filters"]["filters"]["map_packsize"]["min"],
        13.
    );
}
#[test]
fn limit_and_recent_data() {
    let mut l = lot();
    assert!(paused(&l, 16000, 115)
        .action
        .contains("Без ринкової оцінки"));
    l.recent = Some((Instant::now(), Arc::new(json!({"name":"TestItem"}))));
    let card = paused(&l, 16000, 115);
    assert!(card.detail.contains("лише за часом"));
    assert_eq!(card.action, "Знизити до 18 ex");
    assert!(!serde_json::to_string(&l).unwrap().contains("TestItem"));
}

#[test]
#[ignore = "Manual smoke test against owner's public listings"]
fn current_shop() {
    let dir = PathBuf::from(std::env::var_os("MERCHANT_DATA").unwrap());
    let book: Book =
        serde_json::from_slice(&fs::read(dir.join("Merchant/shop-5.json")).unwrap()).unwrap();
    let table: Poe2PriceTable = serde_json::from_slice(
        &fs::read(dir.join(format!(
            "poe2_prices_{}.json",
            book.league.replace(' ', "_")
        )))
        .unwrap(),
    )
    .unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (search, fetch) = (
        GggRateLimiter::new_trade_search(),
        GggRateLimiter::new_trade_fetch(),
    );
    let names = std::env::var("F8_LOTS").unwrap();
    let mut checks = 0;
    for name in names.split('|') {
        let Some(l) = book.lots.iter().find(|l| l.name == name) else {
            continue;
        };
        let card = rt
            .block_on(check(
                l,
                &book.seller,
                &book.league,
                &table,
                &search,
                &fetch,
                &AtomicBool::new(false),
            ))
            .unwrap();
        println!("{} / {} / {}", card.title, card.action, card.detail);
        checks += 1;
    }
    assert!(checks > 0);
}

use super::*;

#[test]
fn separate_levels_and_supports() {
    for &name in ACTIVE {
        let (a, partial) = Gem::parse(&format!("Skill Level 20: {name}")).unwrap();
        let b = Gem::parse(&format!("Skill: {name}")).unwrap().0;
        assert!(!partial);
        assert_ne!(a.key(), b.key());
        let get_level =
            |g: Gem| g.query()["query"]["filters"]["misc_filters"]["filters"]["gem_level"].clone();
        assert_eq!(get_level(a), json!({"min":20,"max":20}));
        assert_eq!(get_level(b), json!({"max":19}));
        assert!(Gem::parse(&format!("Support: {name}")).is_none());
    }
    for &name in SUPPORT {
        let (g, _) = Gem::parse(&format!("Support: {name}")).unwrap();
        assert!(g.query()["query"]["filters"]["misc_filters"]["filters"]["gem_level"].is_null());
        assert_eq!(
            g.query()["query"]["filters"]["type_filters"]["filters"]["category"]["option"],
            "gem.supportgem"
        );
    }
    assert_eq!(
        Gem::parse("ill Level 20: Detonate Living").unwrap().0.kind,
        Kind::Level20
    );
    for other in [
        "Skill Level 19: Repulsion",
        "Verisium Pile",
        "1x Exalted Orb",
        "Skill: Unrelated",
        "Skill: Concussive Runes",
    ] {
        assert!(Gem::parse(other).is_none());
    }
}

#[test]
fn price_filters_duplicates_and_reconverts() {
    let gem = Gem::parse("Skill Level 20: Repulsion").unwrap().0;
    let row = |who: &str, level: u8, amt: f64, cur: &str| {
        json!({
        "item":{"league":"league","baseType":"Repulsion","properties":[{"name":"Level","values":[[format!("{level} (Max)"),0]]}]},
        "listing":{"account":{"name":who},"price":{"currency":cur,"amount":amt}}})
    };
    let page = json!({"result":[null,row("a",20,2.,"exalted"),row("a",20,4.,"exalted"),row("b",20,1.,"divine"),
        row("c",20,30.,"exalted"),row("d",19,1.,"exalted"),row("me",20,1.,"exalted")]});
    let sample = Sample::from_page(gem, "league", "ME", &page, 50);
    assert_eq!(sample.asks.len(), 3);
    assert!(Sample::from_page(gem, "other", "ME", &page, 50)
        .asks
        .is_empty());
    assert!(!sample.fresh(49) && sample.fresh(51) && !sample.fresh(3650));
    let mut prices = Poe2PriceTable {
        divine_exalted: 10.,
        ..Default::default()
    };
    assert_eq!(sample.quote(gem, &prices, false).unwrap().total, 10.);
    prices.divine_exalted = 50.;
    assert_eq!(sample.quote(gem, &prices, false).unwrap().total, 30.);
    assert!(!sample.quote(gem, &prices, false).unwrap().uncertain);
}

#[test]
fn cached_rows_stay_aligned() {
    let mut m = Market::default();
    m.cache.league = "test".into();
    let lines = [
        "Skill: Repulsion",
        "Verisium Pile",
        "Support: Concussive Runes",
        "Skill Level 20: Repulsion",
    ]
    .map(String::from);
    for (i, line) in lines.iter().enumerate() {
        if let Some((g, _)) = Gem::parse(line) {
            m.cache.items.insert(
                g.key(),
                Sample {
                    at: 0,
                    asks: vec![("exalted".into(), (i + 1) as f64)],
                },
            );
        }
    }
    let mut values = vec![None; 4];
    let markers = m.apply(
        &lines,
        &mut values,
        &Poe2PriceTable::default(),
        1,
        "",
        &GggRateLimiter::new_trade_search(),
        &GggRateLimiter::new_trade_fetch(),
    );
    assert_eq!(markers[1], "—");
    assert!(m.job.is_none());
    assert_eq!(
        values
            .iter()
            .map(|q| q.as_ref().map(|v| v.total))
            .collect::<Vec<_>>(),
        vec![Some(1.), None, Some(3.), Some(4.)]
    );
}

#[test]
fn trade_wait_repaints_without_a_job_or_stale_winner() {
    let mut m = Market::default();
    m.cache.league = "test".into();
    let lines = [
        "Skill: Skyfall",
        "Skill: Leylines",
        "Support: Healing Runes",
    ]
    .map(String::from);
    let key = |i: usize| Gem::parse(&lines[i]).unwrap().0.key();
    m.cache.items.insert(
        key(0),
        Sample {
            at: 0,
            asks: vec![("exalted".into(), 5.)],
        },
    );
    m.cache.items.insert(
        key(1),
        Sample {
            at: 4990,
            asks: vec![],
        },
    );
    let mut values = vec![None; lines.len()];
    let search = GggRateLimiter::new_trade_search();
    search.record_response_headers(&reqwest::header::HeaderMap::new(), 429);
    let labels = m.apply(
        &lines,
        &mut values,
        &Poe2PriceTable::default(),
        5000,
        "",
        &search,
        &GggRateLimiter::new_trade_fetch(),
    );
    assert_eq!(labels[0], "Кеш 5.00 ex");
    assert_eq!(labels[1], "Немає лотів");
    assert!(labels[2].starts_with("Ліміт "));
    assert!(values.iter().all(Option::is_none));
    assert!(m.job.is_none());
    assert_eq!(m.revision, 0);
    m.poll(5001);
    assert_eq!(m.revision, 1);
    assert!(!m.cache.items[&key(0)].usable(86400));
}

#[test]
#[ignore = "Local Windows OCR fixture, no network"]
fn pending_menu_ocr() {
    let frame = image::open(
        PathBuf::from(std::env::var_os("RUNE_FIXTURES").unwrap())
            .join("codex-clipboard-JBygRa.png"),
    )
    .unwrap()
    .into_rgba8();
    assert!(watch::title(
        &imageops::crop_imm(&frame, 202, 96, 183, 56).to_image()
    ));
    let rs = rows(&imageops::crop_imm(&frame, 0, 0, RIGHT, 752).to_image());
    let _apartment = Apartment::init().unwrap();
    let lines = recognize(&engine().unwrap(), &rs).unwrap();
    println!("lines={lines:?}");
    let expected = [
        "Skill Level 20: Runic Reprieve",
        "Skill Level 20: Leylines",
        "Skill Level 20: Animus Exchange",
        "Support: Healing Runes",
        "Skill: Skyfall",
        "Skill: Triskelion Cascade",
        "Skill: Runic Reprieve",
        "Skill: Leylines",
        "Skill: Animus Exchange",
    ];
    assert_eq!(lines.len(), expected.len());
    for (line, want) in lines.iter().zip(expected) {
        assert_eq!(
            Gem::parse(line).map(|(g, _)| g),
            Some(Gem::parse(want).unwrap().0)
        );
    }
}

#[test]
#[ignore = "Local Windows OCR fixture and real Trade 2 requests, fills the league gem cache"]
fn real_runeshape_gems() {
    live_menu("codex-clipboard-ZFaJwt.png", "Runeshape-skills.png", 11, 6);
}

#[test]
#[ignore = "Local Windows OCR fixture and real Trade 2 requests, fills the league gem cache"]
fn real_pending_menu() {
    live_menu("codex-clipboard-JBygRa.png", "Runeshape-pending.png", 9, 3);
}

fn live_menu(fixture: &str, preview: &str, size: usize, max_level: usize) {
    let league = "Conquerors of Wraeclast";
    let input = PathBuf::from(std::env::var_os("RUNE_FIXTURES").unwrap()).join(fixture);
    let frame = image::open(input).unwrap().into_rgba8();
    assert!(watch::title(
        &imageops::crop_imm(&frame, 202, 96, 183, 56).to_image()
    ));
    let rs = rows(&imageops::crop_imm(&frame, 0, 0, RIGHT, 752).to_image());
    let _apartment = Apartment::init().unwrap();
    let lines = recognize(&engine().unwrap(), &rs).unwrap();
    println!("lines={lines:?}");
    assert_eq!(rs.len(), size);
    let gems: Vec<_> = lines
        .iter()
        .filter_map(|s| Gem::parse(s).map(|(g, _)| g))
        .collect();
    assert_eq!(
        gems.iter().filter(|g| g.kind == Kind::Level20).count(),
        max_level
    );
    assert_eq!(gems.iter().filter(|g| g.kind == Kind::Support).count(), 1);
    assert_eq!(
        gems.iter().filter(|g| g.kind == Kind::Ordinary).count(),
        8 - max_level
    );
    let prices = Poe2PriceTable::load_any_cached(league).unwrap();
    let now = || chrono::Utc::now().timestamp();
    let mut m = Market::default();
    m.switch(league, now());
    let seller = merchant::Settings::default().seller;
    let search = GggRateLimiter::new_trade_search();
    let fetch = GggRateLimiter::new_trade_fetch();
    let mut rates = exchange::Rates::default();
    rates.switch(league);
    rates.restore(&exchange::directory(league), now());
    let mut canvas = draw::Canvas::create().unwrap();
    let start = std::time::Instant::now();
    let mut values = evaluate(&lines, &prices, &rates, now());
    loop {
        let markers = m.apply(
            &lines,
            &mut values,
            &prices,
            now(),
            &seller,
            &search,
            &fetch,
        );
        canvas.paint(&rs, &values, false, &markers);
        canvas.transfers(&rs, &expedition::choices(&frame, &rs));
        println!("markers={markers:?}");
        if m.job.is_none() {
            break;
        }
        while m.job.is_some() {
            assert!(start.elapsed() < Duration::from_secs(160));
            sleep(Duration::from_millis(100));
            m.poll(now());
        }
    }
    let out = PathBuf::from(std::env::var_os("RUNE_QA").unwrap());
    canvas.snapshot(&frame).save(out.join(preview)).unwrap();
    for (s, q) in lines.iter().zip(&values) {
        println!("{s} -> {:?}", q.as_ref().map(|p| p.total));
    }
    if size == 11 {
        assert!(values[7].is_none());
        assert_eq!(values.iter().flatten().count(), 10);
    }
    assert_eq!(
        values
            .iter()
            .flatten()
            .filter(|p| p.source == exchange::Source::Trade)
            .count(),
        9
    );
    let restored = Cache::load(league, now());
    assert!(gems.iter().all(|g| restored.items.contains_key(&g.key())));
}

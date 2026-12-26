use super::*;

const T: i64 = 1_798_239_600;
const ITEM: Name = "Omen of Whittling";
fn row(from: Name, to: Name, give: u64, want: u64, stock: u64) -> Manual {
    Manual {
        from,
        to,
        give,
        want,
        stock,
        time: T,
    }
}
fn query() -> Query {
    Query {
        amount: 3,
        ..Default::default()
    }
}
fn pick(b: &Snapshot, p: &Query, m: &[Manual], now: i64) -> Item {
    screen(b, p, m, now)
        .into_iter()
        .find(|i| i.name == ITEM)
        .unwrap()
}
fn trade() -> [Manual; 3] {
    [
        row(DIV, ITEM, 3, 1, 1),
        row(ITEM, CHAOS, 1, 300, 300),
        row(CHAOS, DIV, 25, 1, 12),
    ]
}
#[test]
fn one_cheap_omen_selling_for_chaos_closes_once() {
    let mut q = query();
    q.amount = 9;
    let item = pick(&Snapshot::default(), &q, &trade(), T);
    let r = item.best.unwrap();
    assert_eq!(r.steps[0].left, 6);
    assert_eq!(r.steps[0].received, 1);
    assert_eq!(r.profit, 9);
    assert_eq!(r.returned, 18);
    assert_eq!(r.gold, currencies()[ITEM] + 300 * 160 + 12 * 800);
    assert!(item.markets[0].sell.price().is_none());
    assert_eq!(r.steps.len(), 3);
    for p in [
        Query {
            amount: 2,
            ..query()
        },
        Query {
            free_slots: 0,
            ..query()
        },
        Query {
            max_gold: Some(50),
            ..query()
        },
        Query {
            max_steps: 2,
            ..query()
        },
    ] {
        assert!(pick(&Snapshot::default(), &p, &trade(), T).best.is_none());
    }
}
#[test]
fn no_reverse_missing_exit_or_invented_depth() {
    let b = Snapshot::default();
    let mut m = trade();
    std::mem::swap(&mut m[1].from, &mut m[1].to);
    assert!(pick(&b, &query(), &m, T).best.is_none());
    let mut m = trade();
    m[1].stock = 110;
    let r = pick(&b, &query(), &m, T).best.unwrap();
    assert_eq!((r.returned, r.profit, r.steps[2].left), (4, 1, 10));
    m[1].stock = 0;
    assert!(pick(&b, &query(), &m, T).best.is_none());
    assert!(pick(&b, &query(), &trade(), T + MANUAL_TTL).best.is_none());
}
#[test]
fn thin_history_is_a_lead_never_a_trade() {
    let mut h = Snapshot {
        end: T,
        ..Default::default()
    };
    h.history.insert((DIV, ITEM), History { paid: 5, units: 1 });
    h.history.insert(
        (CHAOS, ITEM),
        History {
            paid: 300,
            units: 1,
        },
    );
    h.history
        .insert((DIV, CHAOS), History { paid: 1, units: 25 });
    let item = pick(&h, &query(), &trade()[..1], T);
    assert_eq!(item.difference, Some((DIV, CHAOS, 140.)));
    assert!(matches!(item.discount, Some((DIV, v)) if (v - 40.).abs()<1e-9));
    assert!(item.best.is_none());
    assert_eq!(item.units, 2);
    assert!(pick(&h, &query(), &[], T + HOUR + 100).difference.is_none());
}
#[test]
fn digest_includes_new_catalogue_and_zero_minimum() {
    let id = "Metadata/Items/SoulCores/IdolBat";
    let market = feed::Market {
        league: "Test".into(),
        market_pair: vec![id.into(), feed::EX.into()],
        volume_traded: [(id.into(), 1), (feed::EX.into(), 5570)].into(),
        lowest_stock: Default::default(),
    };
    let h = feed::Hour {
        digest: feed::Digest {
            next_change_id: T,
            markets: vec![market],
        },
        fetched_at: T,
    };
    let book = Snapshot::from_hour(&h, "Test");
    assert!(book.sides.is_empty());
    let rows = screen(&book, &query(), &[], T);
    assert_eq!(rows.len(), currencies().len() - 3);
    let bat = rows.iter().find(|r| r.name == "Bat Idol").unwrap();
    assert_eq!(bat.category, "Idols");
    assert_eq!(bat.markets[2].history.unwrap().unit(), 5570.);
    assert_eq!(bat.available, 0);
    assert!(bat.best.is_none());
}
#[test]
#[ignore = "reads the cached or published GGG hour for the selected league"]
fn smoke_item_coverage() {
    let league = std::env::var("ALVA_LEAGUE").unwrap();
    let b = load(&league);
    let now = chrono::Utc::now().timestamp();
    let rows = screen(&b, &query(), &[], now);
    println!(
        "{} pairs, {} skipped, {} items, {} hourly, {} multiple bases, {} fallback, {} closed",
        b.traded_pairs,
        b.skipped,
        rows.len(),
        rows.iter().filter(|r| r.units > 0).count(),
        rows.iter().filter(|r| r.difference.is_some()).count(),
        rows.iter().filter(|r| r.fallback.is_some()).count(),
        rows.iter().filter(|r| r.best.is_some()).count()
    );
    for group in &classes::CATEGORIES[..4] {
        let items: Vec<_> = rows.iter().filter(|r| r.category == *group).collect();
        println!(
            "{} {}/{} with hourly volumes",
            group,
            items.iter().filter(|r| r.units > 0).count(),
            items.len()
        );
        assert!(items.iter().any(|r| r.units > 0));
    }
    assert!(rows.len() > 650);
    for r in rows.iter().filter_map(|r| r.best.as_ref()) {
        assert!(r
            .steps
            .iter()
            .all(|s| matches!(s.quote.source, Source::Book(_) | Source::Manual(_))));
    }
}

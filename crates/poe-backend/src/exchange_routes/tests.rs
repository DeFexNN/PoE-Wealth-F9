use super::*;
const T: i64 = 1_798_239_600;
fn m(from: Name, to: Name, give: u64, want: u64, stock: u64) -> Manual {
    Manual {
        from,
        to,
        give,
        want,
        stock,
        time: T,
    }
}
// Synthetic examples only. No example prices are part of the app.
fn cycle() -> [Manual; 3] {
    [
        m(DIV, EX, 1, 351, 351),
        m(EX, ANNUL, 300, 3, 3),
        m(ANNUL, DIV, 3, 1, 1),
    ]
}
fn manual(p: Query, quotes: &[Manual]) -> Report {
    analyse(&Snapshot::default(), &p, quotes, T)
}

#[test]
fn divine_ex_annul_divine_preserves_surplus_and_creation_fees() {
    let report = manual(Query::default(), &cycle());
    assert_eq!(report.positive, 1);
    let r = &report.routes[0];
    assert_eq!((r.returned, r.profit, r.gold), (1, 0, 45_920));
    assert_eq!(
        r.steps
            .iter()
            .map(|s| (s.spent, s.received, s.left, s.gold))
            .collect::<Vec<_>>(),
        [(1, 351, 0, 42_120), (300, 3, 51, 3_000), (3, 1, 0, 800)]
    );
    assert!(r.surplus());
    assert!(report.direct.is_none());
    let smaller = manual(
        Query {
            max_gold: Some(45_919),
            ..Query::default()
        },
        &cycle(),
    );
    assert_eq!(
        (smaller.routes[0].steps[1].left, smaller.routes[0].gold),
        (50, 45_800)
    );
    assert!(smaller.routes[0].gold_limited);
    assert!(manual(
        Query {
            max_gold: Some(39_799),
            ..Query::default()
        },
        &cycle()
    )
    .routes
    .is_empty());
}
#[test]
fn four_legs_sweep_each_level_once_respect_direction_and_slots() {
    let chaos = "Chaos Orb";
    let quotes = [
        m(DIV, chaos, 1, 24, 24),
        m(chaos, EX, 13, 185, 185),
        m(chaos, EX, 10, 150, 150),
        m(EX, ANNUL, 110, 1, 2),
        m(EX, ANNUL, 100, 1, 1),
        m(ANNUL, DIV, 3, 1, 1),
    ];
    let p = Query {
        amount: 3,
        ..Query::default()
    };
    let result = manual(p.clone(), &quotes);
    assert_eq!(result.positive, 1);
    let r = &result.routes[0];
    assert_eq!(r.steps.len(), 4);
    assert_eq!((r.profit, r.returned, r.gold), (0, 3, 47840));
    assert_eq!(
        (r.steps[1].spent, r.steps[1].received, r.steps[1].left),
        (23, 335, 1)
    );
    assert_eq!(
        (r.steps[2].spent, r.steps[2].received, r.steps[2].left),
        (320, 3, 15)
    );
    assert_eq!(r.steps[1].fills[0].received, 150);
    assert_eq!(r.steps[2].fills[1].spent, 220);
    let economical = manual(
        Query {
            sweep_intermediate: false,
            ..p.clone()
        },
        &quotes,
    );
    let e = &economical.routes[0];
    assert_eq!((e.gold, e.steps[1].left, e.steps[2].left), (46040, 2, 0));
    assert!(manual(
        Query {
            free_slots: 0,
            ..p.clone()
        },
        &quotes
    )
    .routes
    .is_empty());
    assert!(manual(
        Query {
            max_steps: 3,
            ..p.clone()
        },
        &quotes
    )
    .routes
    .is_empty());
    assert!(manual(
        Query {
            to: ANNUL,
            from: DIV,
            ..p
        },
        &quotes
    )
    .direct
    .is_none());
}
#[test]
fn no_double_count_when_budget_or_later_stock_binds() {
    let mut quotes = cycle();
    quotes[0].stock = 35100;
    quotes[1].stock = 300;
    let r = &manual(
        Query {
            amount: 100,
            ..Query::default()
        },
        &quotes,
    )
    .routes[0];
    assert!(r.depth_limited);
    assert_eq!(
        (r.steps[0].left, r.steps[1].left, r.returned, r.gold),
        (99, 51, 100, 45920)
    );
    quotes[1].stock = 2;
    assert!(manual(Query::default(), &quotes).routes.is_empty());
    quotes[1].stock = 0;
    assert_eq!(manual(Query::default(), &quotes).directions, 2);
}
#[test]
fn creation_price_for_full_request_is_separate_from_downsized_plan() {
    let r = manual(
        Query {
            to: EX,
            amount: 6,
            ..Query::default()
        },
        &[m(DIV, EX, 1, 10, 14)],
    )
    .direct
    .unwrap();
    let s = &r.steps[0];
    assert_eq!((s.spent, s.received, s.left, s.gold), (2, 14, 4, 1680));
    assert!(s.depth_limited);
    assert_eq!(s.full_request(), (60, 7200));
}
#[test]
fn tiny_first_stock_does_not_consume_an_indivisible_input() {
    for (stock, amount, expected) in [(10, 1, 350), (352, 2, 701), (352, 3, 702)] {
        let quotes = [m(DIV, EX, 1, 351, stock), m(DIV, EX, 1, 350, 350)];
        let r = manual(
            Query {
                amount,
                to: EX,
                ..Query::default()
            },
            &quotes,
        )
        .direct
        .unwrap();
        assert_eq!((r.output, r.gold), (expected, expected * 120));
    }
}
#[test]
fn direct_vs_two_hops_rounding_gold_and_filter() {
    let quotes = [
        m(DIV, EX, 2, 5, 100),
        m(DIV, ANNUL, 1, 3, 100),
        m(ANNUL, EX, 3, 4, 100),
    ];
    let mut p = Query {
        to: EX,
        amount: 3,
        ..Query::default()
    };
    let result = manual(p.clone(), &quotes);
    assert_eq!(result.direct.unwrap().output, 7);
    assert_eq!(result.routes[0].output, 12);
    p.max_gold = Some(3480);
    let r = &manual(p.clone(), &quotes).routes[0];
    assert_eq!((r.output, r.gold, r.steps[0].left), (4, 3480, 2));
    assert!(r.gold_limited);
    p.via = Some("Chaos Orb");
    assert!(manual(p, &quotes).routes.is_empty());
}
#[test]
fn smaller_lot_can_earn_more_and_the_best_cycle_is_first() {
    let p = Query {
        amount: 3,
        ..Query::default()
    };
    let quotes = [
        m(DIV, EX, 2, 3, 999),
        m(EX, DIV, 3, 4, 999),
        m(DIV, ANNUL, 1, 2, 999),
        m(ANNUL, DIV, 1, 1, 999),
    ];
    let result = manual(p, &quotes);
    assert_eq!(result.positive, 2);
    assert_eq!((result.routes[0].profit, result.routes[1].profit), (3, 2));
    assert_eq!(result.routes[0].steps[0].quote.to, ANNUL);
    let r = &manual(
        Query {
            amount: 3,
            ..Query::default()
        },
        &[m(DIV, EX, 2, 1, 99), m(EX, DIV, 1, 3, 100)],
    )
    .routes[0];
    assert_eq!((r.profit, r.steps[0].spent), (1, 2));
}
fn digest() -> Snapshot {
    let a = "Metadata/Items/Currency/CurrencyModValues";
    let b = feed::EX;
    let pair = |league: &str, stock, volume| feed::Market {
        league: league.into(),
        market_pair: vec![a.into(), b.into()],
        volume_traded: [(a.into(), 100), (b.into(), volume)].into(),
        lowest_stock: [(a.into(), 50), (b.into(), stock)].into(),
    };
    let h = feed::Hour {
        digest: feed::Digest {
            next_change_id: T,
            markets: vec![
                pair("Test", 4000, 30000),
                pair("Else", 1, 1),
                pair("Test", 1, 0),
            ],
        },
        fetched_at: T + 20,
    };
    Snapshot::from_hour(&h, "Test")
}
#[test]
fn hourly_spread_is_per_side_volume_is_not_depth_or_bid() {
    let h = digest();
    assert_eq!(h.traded_pairs, 1);
    let mut p = Query {
        to: EX,
        amount: 20,
        ..Query::default()
    };
    let r = analyse(&h, &p, &[], T + 100).direct.unwrap();
    assert_eq!(r.output, 3000);
    assert_eq!(r.steps[0].quote.stock, 4000);
    p.amount = 1;
    assert_eq!(analyse(&h, &p, &[], T + 100).direct.unwrap().output, 297);
    p.from = EX;
    p.to = DIV;
    p.amount = 300;
    assert!(analyse(&h, &p, &[], T + 100).direct.is_none());
    assert_eq!(
        analyse(
            &h,
            &Query {
                amount: 100,
                ..Query::default()
            },
            &[],
            T + 100
        )
        .positive,
        0
    );
}
#[test]
fn stale_or_no_stock_manual_disables_only_one_side_and_stale_hour_is_not_reused() {
    let h = digest();
    let p = Query {
        to: EX,
        ..Query::default()
    };
    assert_eq!(
        analyse(&h, &p, &[m(DIV, EX, 1, 1, 0)], T + 100).directions,
        1
    );
    assert!(analyse(&h, &p, &cycle(), T + MANUAL_TTL).direct.is_none());
    assert!(analyse(&h, &p, &[], T + HOUR + 91).direct.is_none());
    assert_eq!(
        analyse(&h, &p, &[m(DIV, EX, 1, 10, 10)], T + 100)
            .direct
            .unwrap()
            .output,
        10
    );
    assert_eq!(
        analyse(
            &h,
            &Query {
                manual_only: true,
                ..p
            },
            &cycle(),
            T + 100
        )
        .directions,
        3
    );
}
#[test]
fn alva_only_towards_ex_and_expires() {
    let mut h = digest();
    h.alva.insert(DIV.into(), (T - 500, 321.));
    let p = Query {
        to: EX,
        ..Query::default()
    };
    let result = analyse(&h, &p, &[], T + 100);
    assert_eq!(result.observed, 1);
    assert_eq!(result.direct.unwrap().output, 321);
    assert!(analyse(
        &h,
        &Query {
            from: EX,
            to: DIV,
            amount: 303,
            ..p.clone()
        },
        &[],
        T + 100
    )
    .direct
    .is_none());
    assert_eq!(analyse(&h, &p, &[], T + 3200).direct.unwrap().output, 297);
}

#[test]
fn f7_stock_is_directional_and_manual_overrules_it() {
    let mut h = digest();
    h.scans.push(f7::Pair {
        have: DIV.into(),
        want: EX.into(),
        at: T,
        top: Some(305.),
        levels: vec![[1, 305, 305], [1, 300, 300]],
    });
    let p = Query {
        amount: 2,
        to: EX,
        stock_only: true,
        ..Query::default()
    };
    let r = analyse(&h, &p, &[], T + 1);
    assert_eq!(r.directions, 1);
    assert_eq!(r.direct.unwrap().output, 605);
    assert!(analyse(&h, &p, &[], T + MANUAL_TTL).direct.is_none());
    assert!(analyse(&h, &p, &[m(DIV, EX, 1, 1, 0)], T + 1)
        .direct
        .is_none());
    assert_eq!(
        analyse(&h, &p, &[m(DIV, EX, 1, 321, 642)], T + 1)
            .direct
            .unwrap()
            .output,
        642
    );
    h.scans[0].levels.clear();
    h.scans[0].top = None;
    assert!(analyse(
        &h,
        &Query {
            stock_only: false,
            ..p
        },
        &[],
        T + 1
    )
    .direct
    .is_none());
}

#[test]
#[ignore = "requires a fresh manual F7 scan of Alva in the specified league"]
fn replay_current_f7_book() {
    let league = std::env::var("ALVA_LEAGUE").unwrap();
    let book = Snapshot {
        scans: f7::read(&league),
        ..Default::default()
    };
    let now = chrono::Utc::now().timestamp();
    let result = analyse(
        &book,
        &Query {
            amount: 3,
            stock_only: true,
            ..Query::default()
        },
        &[],
        now,
    );
    println!(
        "{} scanned directions, {} paths, {} unfilled, {} with surplus",
        result.observed, result.checked, result.excluded, result.positive
    );
    assert!(result.observed > 0);
    assert!(!result.routes.is_empty());
    for r in &result.routes {
        println!(
            "{} gold, returned {}, change {} Divine",
            r.gold, r.returned, r.profit
        );
        let mut available = 3;
        let mut total = 0;
        for s in &r.steps {
            println!(
                "{} {} → {} {} left {} gold {}",
                s.spent, s.quote.from, s.received, s.quote.to, s.left, s.gold
            );
            assert!(matches!(s.quote.source, Source::Book(_)));
            assert_eq!(available, s.spent + s.left);
            assert!(s.received <= s.capacity);
            assert_eq!(s.gold, currencies()[s.quote.to] * s.received);
            total += s.gold;
            available = s.received;
        }
        assert_eq!(total, r.gold);
        assert_eq!(r.returned, r.steps[0].left + available);
    }
}
#[test]
#[ignore = "network test with the public GGG hourly digest"]
fn smoke_public_hour() {
    let book = load("Conquerors of Wraeclast");
    let now = chrono::Utc::now().timestamp();
    assert!(book.warning.is_none(), "{:?}", book.warning);
    assert!(!book.stale(now));
    let start = std::time::Instant::now();
    let r = analyse(
        &book,
        &Query {
            amount: 10,
            ..Query::default()
        },
        &[],
        now,
    );
    println!(
        "hour {} pairs {} unknown {} directions {} checked {} eligible {} in {:?}",
        book.end,
        book.traded_pairs,
        book.skipped,
        r.directions,
        r.checked,
        r.positive,
        start.elapsed()
    );
    assert!(r.checked > 0);
    assert!(analyse(
        &book,
        &Query {
            to: EX,
            ..Query::default()
        },
        &[],
        now
    )
    .direct
    .is_some());
}

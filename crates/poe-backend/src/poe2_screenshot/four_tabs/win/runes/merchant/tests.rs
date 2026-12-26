use super::*;

#[test]
fn clock_and_colors() {
    assert_eq!(view::age(-1).0, "<1хв");
    assert_eq!(view::age(59 * 60).0, "59хв");
    assert_eq!(view::age(3600 + 5 * 60).0, "1г05");
    assert_ne!(view::age(12 * 3600 - 1).1, view::age(12 * 3600).1);
    assert_ne!(view::age(24 * 3600 - 1).1, view::age(24 * 3600).1);
    assert_eq!(view::age(25 * 3600).0, "1д01г");
}
#[test]
fn validate_cache_and_sales() {
    let lot = || Lot {
        recent: None,
        id: "one".into(),
        first_index: None,
        x: 10,
        y: 8,
        w: 2,
        h: 4,
        indexed: 100,
        name: "test".into(),
        price: "1 ex".into(),
    };
    let mut book = Book {
        seller: "A".into(),
        league: "L".into(),
        lots: vec![lot()],
        updated: 100,
    };
    assert!(book.validate("A", "L").is_ok());
    assert!(book.validate("B", "L").is_err());
    assert!(book.validate("A", "Other").is_err());
    assert!(!book.fresh(99));
    assert!(!book.fresh(100 + TTL));
    assert!(book.fresh(101));
    let reindexed = |id: &str, price: &str| {
        let mut newer = Book {
            seller: "A".into(),
            league: "L".into(),
            updated: 5000,
            lots: vec![Lot {
                id: id.into(),
                price: price.into(),
                indexed: 4999,
                x: 1,
                ..lot()
            }],
        };
        newer.continue_from(&book);
        newer.lots[0].since()
    };
    assert_eq!(reindexed("one", "1 ex"), 100);
    assert_eq!(reindexed("one", "2 ex"), 4999);
    assert_eq!(reindexed("two", "1 ex"), 4999);
    let mut cells = [true; 144];
    assert_eq!(view::paint(Some(&book), &cells, 110, false, false).len(), 2);
    cells[143] = false;
    assert_eq!(view::paint(Some(&book), &cells, 110, false, false).len(), 1);
    book.lots.push(lot());
    assert!(book.validate("A", "L").is_err());
    book.lots.pop();
    book.lots[0].x = 255;
    assert!(book.validate("A", "L").is_err());
}
#[test]
#[ignore = "Local Merchant Shop screenshot and corresponding sanitized Trade data"]
fn shop_screenshot() {
    let fixtures = PathBuf::from(std::env::var_os("RUNE_FIXTURES").unwrap());
    let qa = PathBuf::from(std::env::var_os("RUNE_QA").unwrap()).join("merchant-qa");
    let book: Book = serde_json::from_slice(&fs::read(qa.join("original.json")).unwrap()).unwrap();
    book.validate("test#0001", "fixture").unwrap();
    let mut f = image::open(fixtures.join("codex-clipboard-CD7r3o.png"))
        .unwrap()
        .into_rgba8();
    let crop = |img: &RgbaImage, (x, y, w, h): (i32, i32, i32, i32)| {
        imageops::crop_imm(img, x as u32, y as u32, w as u32, h as u32).to_image()
    };
    let mut probe = crop(&f, view::PROBE);
    assert!(view::matches(&probe));
    for p in probe.rows_mut().skip(40).take(24).flatten() {
        p.0 = [200, 180, 115, 255];
    }
    assert!(!view::matches(&probe), "inactive Shop");
    let mut probe = crop(&f, view::PROBE);
    for p in probe.rows_mut().skip(75).flatten() {
        p.0 = [0, 0, 0, 255];
    }
    assert!(!view::matches(&probe), "wrong tab");
    let cells = view::grid(&crop(&f, view::GRID));
    let mut expected = [false; 144];
    for l in &book.lots {
        for i in l.cells() {
            expected[i] = true;
        }
    }
    assert_eq!(cells, expected);
    assert_eq!(cells.iter().filter(|x| **x).count(), 121);
    let mut labels = view::paint(Some(&book), &cells, book.updated, false, false);
    assert_eq!(labels.len(), 51);
    let mut canvas = draw::Canvas::shop().unwrap();
    canvas.shop_paint(&labels, None);
    canvas.composite(&mut f, 0, view::TOP);
    assert_eq!(
        cells,
        view::grid(&crop(&f, view::GRID)),
        "no self detection"
    );
    assert!(view::matches(&crop(&f, view::PROBE)));
    f.save(qa.join("Merchant-preview.png")).unwrap();
    labels.push(view::hint(true));
    let card = Card {
        title: "K8  ·  Wrath Strap  ·  4г12  ·  20 ex".into(),
        action: "Знизити до 18 ex".into(),
        detail: "Trade · 8 продавців · медіана 17 ex · від 12 ex".into(),
        color: 0xffcc72,
    };
    canvas.shop_paint(&labels, Some(&card));
    canvas.composite(&mut f, 0, view::TOP);
    assert_eq!(cells, view::grid(&crop(&f, view::GRID)));
    assert!(view::matches(&crop(&f, view::PROBE)));
    f.save(qa.join("F8-preview.png")).unwrap();
    println!(
        "{} listings fit 121 cells. Labels and header round-trip OK.",
        labels.len() - 2
    );
}

use super::*;

#[test]
fn face_value_paints_with_no_source_text() {
    let rows = [Row {
        y: 60,
        left: 0,
        mask: Vec::new(),
    }];
    let mut canvas = draw::Canvas::create().unwrap();
    let table = Poe2PriceTable::default();
    let rates = exchange::Rates::default();
    for amount in [3, 2, 1] {
        let values = evaluate(&[format!("{amount}x Exalted Orb")], &table, &rates, 0);
        let q = values[0].as_ref().unwrap();
        assert_eq!(q.total, amount as f64);
        assert_eq!(q.source, exchange::Source::Face);
        assert!(q.source.label().is_empty());
        canvas.paint(&rows, &values, false, &[]);
        let mut actual = RgbaImage::new(160, 96);
        canvas.composite(&mut actual, 0, 0);
        assert!((51..70).any(|y| (55..154).any(|x| actual.get_pixel(x, y)[0] > 200)));
    }
}

#[test]
#[ignore = "Local mixed rewards screenshot, Windows English OCR and league price cache"]
fn mixed_currency_menu() {
    let input = PathBuf::from(std::env::var_os("RUNE_FIXTURES").unwrap())
        .join("codex-clipboard-ZwBHgE.png");
    let frame = image::open(input).unwrap().into_rgba8();
    assert!(watch::title(
        &imageops::crop_imm(&frame, 202, 96, 183, 56).to_image()
    ));
    let rs = rows(&imageops::crop_imm(&frame, 0, 0, RIGHT, 752).to_image());
    assert_eq!(rs.len(), 10);
    let _apartment = Apartment::init().unwrap();
    let lines = recognize(&engine().unwrap(), &rs).unwrap();
    let prices = Poe2PriceTable::load_any_cached("Conquerors of Wraeclast").unwrap();
    let values = evaluate(
        &lines,
        &prices,
        &exchange::Rates::default(),
        chrono::Utc::now().timestamp(),
    );
    let mut canvas = draw::Canvas::create().unwrap();
    canvas.paint(&rs, &values, false, &[]);
    let win = draw::Window::create().unwrap();
    win.update(POINT { x: 0, y: 0 }, &canvas).unwrap();
    let out = PathBuf::from(std::env::var_os("RUNE_QA").unwrap());
    canvas
        .snapshot(&frame)
        .save(out.join("rune-face-preview.png"))
        .unwrap();
    let expected = [
        ("Swift Alloy", 1),
        ("Chaos Orb", 2),
        ("Orb of Alchemy", 3),
        ("Exalted Orb", 3),
        ("Orb of Alchemy", 1),
        ("Chaos Orb", 1),
        ("Exalted Orb", 2),
        ("Runic Alloy", 1),
        ("Regal Orb", 1),
        ("Exalted Orb", 1),
    ];
    for (line, v) in lines.iter().zip(&values) {
        println!(
            "{line:?} -> {:?}",
            v.as_ref().map(|q| (&q.name, q.amount, q.source))
        );
    }
    for ((name, count), value) in expected.iter().zip(&values) {
        let q = value.as_ref().unwrap();
        assert_eq!((q.name.as_str(), q.amount), (*name, *count));
        if *name == "Exalted Orb" {
            assert_eq!(q.source, exchange::Source::Face);
            assert_eq!(q.total, *count as f64);
        }
    }
}

#[test]
#[ignore = "local Runeshape captures and Windows English OCR"]
fn real_menus() {
    let fixtures = PathBuf::from(std::env::var_os("RUNE_FIXTURES").unwrap());
    let _apartment = Apartment::init().unwrap();
    let ocr = engine().unwrap();
    let prices = Poe2PriceTable::load_any_cached("Conquerors of Wraeclast").unwrap();
    for prefix in [
        "3r81VN", "03fe79", "3c8ed9", "9919ad", "a370ad", "cce9be", "b979a5", "8269a8",
    ] {
        let name = format!("codex-clipboard-{prefix}");
        let path = fs::read_dir(&fixtures)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.file_name().unwrap().to_string_lossy().starts_with(&name));
        let Some(path) = path else {
            assert_ne!(prefix, "3r81VN");
            continue;
        };
        let img = image::open(path).unwrap().into_rgba8();
        let rs = rows(&img);
        if prefix == "3r81VN" {
            let panel = imageops::crop_imm(&img, 0, 0, RIGHT, 752).to_image();
            assert_eq!(rows(&panel), rs);
            let single = rows(&imageops::crop_imm(&img, 0, 0, RIGHT, 194).to_image());
            assert_eq!(single, rs[..1]);
            assert_eq!(quote("Exalted Orb", &prices).unwrap().amount, 1);
            assert!(quote("0x Mind Rune", &prices).is_none());
            assert!(quote("Unique Helmet", &prices).is_none());
            assert!(quote("Unknown Rune of Nothing", &prices).is_none());
        }
        let raw = recognize(&ocr, &rs).unwrap();
        if prefix != "8269a8" {
            assert!(
                watch::title(&imageops::crop_imm(&img, 202, 96, 183, 56).to_image()),
                "header {prefix}"
            );
        }
        let values = raw.iter().map(|s| quote(s, &prices)).collect::<Vec<_>>();
        let expected = match prefix {
            "3r81VN" => 10,
            "03fe79" => 10,
            "3c8ed9" => 8,
            "9919ad" => 5,
            "a370ad" => 5,
            "cce9be" => 2,
            "b979a5" => 3,
            _ => 0,
        };
        assert_eq!(
            values.iter().flatten().count(),
            expected,
            "{prefix} {raw:?}"
        );
        if prefix == "3r81VN" {
            for other in ["669c6bc3", "c9334961", "f54cea19", "51aee4c0", "9ab6f010"] {
                let p = fs::read_dir(&fixtures).unwrap().flatten().find(|f| {
                    f.file_name()
                        .to_string_lossy()
                        .starts_with(&format!("codex-clipboard-{other}"))
                });
                if let Some(p) = p {
                    let neg = image::open(p.path()).unwrap().into_rgba8();
                    assert!(
                        !watch::title(&imageops::crop_imm(&neg, 202, 96, 183, 56).to_image()),
                        "unexpected header {other}"
                    );
                }
            }
            let mut canvas = draw::Canvas::create().unwrap();
            canvas.paint(&rs, &values, false, &[]);
            let w = draw::Window::create().unwrap();
            w.update(POINT { x: 0, y: 0 }, &canvas).unwrap();
            unsafe {
                let styles = GetWindowLongW(w.0, GWL_EXSTYLE) as u32;
                let flags = WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOOLWINDOW;
                assert_eq!(styles & flags, flags);
                assert_eq!(IsWindowVisible(w.0), 0);
            }
            let dir = PathBuf::from(std::env::var_os("RUNE_QA").unwrap());
            canvas
                .snapshot(&img)
                .save(dir.join("runes-preview.png"))
                .unwrap();
            assert_eq!(
                values[5].as_ref().unwrap().name,
                "Ancient Rune of Animosity"
            );
            let art = values[7].as_ref().unwrap();
            assert_eq!(art.name, "Artificer's Orb");
            assert_eq!(art.amount, 2);
            assert_eq!(
                art.total,
                prices.by_name["artificer's orb"].exalted_value * 2.
            );
        }
        println!("menu {prefix} {}", rs.len());
        for (r, s) in rs.iter().zip(&raw) {
            let q = quote(s, &prices);
            println!(
                "{:3} {:3} {s:?} -> {}",
                r.y,
                r.left,
                q.map(|q| format!("{} x {} {:.2} {}", q.amount, q.name, q.total, q.uncertain))
                    .unwrap_or_default()
            );
        }
    }
}
#[test]
fn distance_basics() {
    assert_eq!(distance("desert", "dessert"), 1);
    assert_eq!(distance("ward", "ward"), 0);
}

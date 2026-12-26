use super::*;

// English, 1080p. Anchor on the icy lettering and gold Market Ratio title,
// not on the screen origin (the Exchange and inventory can be repositioned).
// The reference point is the left stroke of the C in Currency Exchange.
fn ice([r, g, b, _]: [u8; 4]) -> bool {
    r > 95
        && (9..=48).contains(&b.saturating_sub(r))
        && g.saturating_sub(r) > 8
        && b.abs_diff(g) < 14
}

fn find_title(strip: &RgbaImage) -> Option<(u32, u32)> {
    for y in 6..strip.height().saturating_sub(48) {
        let line = strip.as_raw();
        let start = y as usize * strip.width() as usize * 4;
        let count = strip.width().saturating_sub(230) as usize;
        for (i, p) in line[start..start + count * 4].chunks_exact(4).enumerate() {
            if !ice([p[0], p[1], p[2], 0]) {
                continue;
            }
            let x = i as u32;
            let mark = |dx, dy| ice(strip.get_pixel(x + dx, y + dy).0);
            if !mark(228, 0)
                || !mark(55, 0)
                || !mark(110, 0)
                || !mark(49, 1)
                || !ice(strip.get_pixel(x + 2, y - 5).0)
                || !mark(4, 7)
            {
                continue;
            }
            let letters = |l, r, dy| (l..r).filter(|&dx| mark(dx, dy)).count();
            if !(59..=109).contains(&letters(0, 229, 0))
                || !(82..=150).contains(&letters(0, 229, 7))
            {
                continue;
            }
            let gold = (40..190)
                .filter(|dx| {
                    let [r, g, b, _] = strip.get_pixel(x + dx, y + 44).0;
                    r > 135 && r.saturating_sub(b) > 33 && r > g && g > b
                })
                .count();
            if (33..=85).contains(&gold) {
                return Some((x, y));
            }
        }
    }
    None
}

// Coordinates relative to the title. Never use the editable order ratio
// underneath the quote or the quantities typed by the player.
pub(super) fn fields(frame: &RgbaImage, x: u32, y: u32) -> Option<Vec<Row>> {
    if x < 208 || x + 458 > frame.width() || y + 125 > frame.height() {
        return None;
    }
    let row = |left: u32, top: u32, width: u32, height: u32| {
        let mut mask = vec![255; (ROW_H * width) as usize];
        for dy in 0..height {
            for dx in 0..width {
                let [r, g, _, _] = frame.get_pixel(left + dx, top + dy).0;
                mask[(((ROW_H - height) / 2 + dy) * width + dx) as usize] =
                    255 - g.min(r).saturating_sub(64).saturating_mul(2);
            }
        }
        Row {
            y: top,
            left: RIGHT - width,
            mask,
        }
    };
    Some(vec![
        row(x - 202, y + 94, 171, 31),
        row(x + 298, y + 94, 159, 31),
        row(x + 51, y + 56, 130, 20),
    ])
}

pub(super) fn capture(w: HWND) -> Option<(POINT, Vec<Row>)> {
    let base = origin(w).ok()?;
    let mut rc: RECT = unsafe { zeroed() };
    if unsafe { GetClientRect(w, &mut rc) } == 0 || rc.bottom != 1080 || rc.right < 900 {
        return None;
    }
    let offset = POINT {
        x: base.x + 235,
        y: base.y + 25,
    };
    let strip = grab_rect(offset, rc.right.min(1700) - 235, 365).ok()?;
    let (x, y) = find_title(&strip)?;
    let anchor = POINT {
        x: offset.x + x as i32,
        y: offset.y + y as i32,
    };
    if anchor.x + 458 > base.x + rc.right
        || foreground() != Some(w)
        || [(-175, 108), (110, 65), (350, 108)]
            .iter()
            .any(|(dx, dy)| unsafe {
                WindowFromPoint(POINT {
                    x: anchor.x + dx,
                    y: anchor.y + dy,
                }) != w
            })
    {
        return None;
    }
    let frame = grab_rect(
        POINT {
            x: anchor.x - 208,
            y: anchor.y - 8,
        },
        666,
        136,
    )
    .ok()?;
    if find_title(&frame) != Some((208, 8)) || foreground() != Some(w) {
        return None;
    }
    Some((anchor, fields(&frame, 208, 8)?))
}

pub(super) fn ratio(s: &str) -> Option<f64> {
    let (a, b) = s.split_once(':')?;
    let number = |s: &str| {
        let s = s.trim().replace(',', ".");
        if !s.as_bytes().first()?.is_ascii_digit()
            || !s.as_bytes().last()?.is_ascii_digit()
            || !s.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        {
            return None;
        }
        s.parse::<f64>()
            .ok()
            .filter(|n| (0.0001..=1_000_000.).contains(n))
    };
    let rate = number(a)? / number(b)?;
    (0.0001..=1_000_000.).contains(&rate).then_some(rate)
}

// If OCR dropped the colon, restore it only when two isolated dots are
// visible between the numbers in the actual Market Ratio strip.
pub(super) fn colon_at(row: &Row) -> Option<usize> {
    let w = (RIGHT - row.left) as usize;
    if w != 130 || row.mask.len() != w * ROW_H as usize {
        return None;
    }
    let ink = |x: usize, y: usize| row.mask[y * w + x] < 145;
    (30..100).find(|&x| {
        (14..=15).any(|y| ink(x, y))
            && (19..=20).any(|y| ink(x, y))
            && (10..=23).all(|y| {
                !ink(x - 4, y)
                    && !ink(x + 4, y)
                    && ((13..=15).contains(&y) || (18..=21).contains(&y) || !ink(x, y))
            })
            && [x - 28..x - 4, x + 4..x + 28]
                .into_iter()
                .all(|mut part| part.any(|i| (10..=13).any(|y| ink(i, y))))
    })
}
pub(super) fn market_text(row: &Row, word: &str) -> String {
    let parts: Vec<_> = word.split_whitespace().collect();
    if let [a, b] = parts.as_slice() {
        if (*a == "1" || *b == "1") && colon_at(row).is_some() {
            let fixed = format!("{a}:{b}");
            if ratio(&fixed).is_some() {
                return fixed;
            }
        }
    }
    word.to_string()
}

pub(super) fn read(words: &[String], prices: &Poe2PriceTable) -> Option<(String, f64)> {
    let [want, have, market] = words else {
        return None;
    };
    if normalize(want) != "exaltedorb" {
        return None;
    }
    let key = normalize(have);
    if key.is_empty() || key == "exaltedorb" {
        return None;
    }
    if let Some(name) = exchange::canonical(&key) {
        return Some((name.to_owned(), ratio(market)?));
    }
    let mut candidates = prices
        .by_name
        .values()
        .filter(|p| !p.category.starts_with("Unique") && normalize(&p.name) == key);
    let name = candidates.next()?.name.clone();
    if candidates.next().is_some() {
        return None;
    }
    Some((name, ratio(market)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ratio_validation() {
        assert_eq!(ratio("30 : 1"), Some(30.));
        assert_eq!(ratio("1: 4"), Some(0.25));
        assert_eq!(ratio("12.5 : 2"), Some(6.25));
        for s in [
            "0:1", "10:0", "30:1:2", "30 1", "3O : 1", "-1:1", "1:2e3", "1:",
        ] {
            assert_eq!(ratio(s), None);
        }
    }
    #[test]
    #[ignore = "local Currency Exchange screenshot and Windows English OCR"]
    fn exchange_image() {
        let f = PathBuf::from(std::env::var_os("RUNE_FIXTURES").unwrap());
        let img = image::open(f.join("codex-clipboard-1b2178bf-a648-4fbb-b501-d0c18a5f876e.png"))
            .unwrap()
            .into_rgba8();
        let _apt = Apartment::init().unwrap();
        let ocr = engine().unwrap();
        let rs = fields(&img, 372, 70).unwrap();
        assert_eq!(market_text(&rs[2], "30 1"), "30:1");
        assert_eq!(market_text(&rs[2], "No Stock"), "No Stock");
        let mut no_colon = rs[2].clone();
        no_colon.mask.fill(255);
        assert_eq!(market_text(&no_colon, "30 1"), "30 1");
        let raw = recognize(&ocr, &rs).unwrap();
        println!("Currency Exchange: {raw:?} anchor {:?}", find_title(&img));
        assert_eq!(find_title(&img), Some((372, 70)));
        let panel = imageops::crop_imm(&img, 164, 62, 666, 136).to_image();
        assert_eq!(find_title(&panel), Some((208, 8)));
        assert_eq!(
            recognize(&ocr, &fields(&panel, 208, 8).unwrap()).unwrap(),
            raw
        );
        // Cropped screenshot has a different origin from the game window.
        let mut game = RgbaImage::new(1920, 1080);
        imageops::overlay(&mut game, &img, 127, 114);
        let probe = imageops::crop_imm(&game, 235, 25, 1465, 365).to_image();
        assert_eq!(find_title(&probe), Some((372 + 127 - 235, 70 + 114 - 25)));
        let table = Poe2PriceTable::load_any_cached("Conquerors of Wraeclast").unwrap();
        assert_eq!(read(&raw, &table), Some(("Runic Alloy".to_owned(), 30.)));
        assert!(read(&[raw[1].clone(), raw[0].clone(), raw[2].clone()], &table).is_none());
        let (name, unit) = read(&raw, &table).unwrap();
        let menu = image::open(f.join("codex-clipboard-74cf05f8-68c7-43cd-9dec-8b506563f981.png"))
            .unwrap()
            .into_rgba8();
        assert!(find_title(&menu).is_none());
        let rs = rows(&menu);
        let lines = recognize(&ocr, &rs).unwrap();
        assert_eq!(lines.len(), 9, "{lines:?}");
        let mut rates = exchange::Rates::default();
        rates.switch(&table.league);
        let qa = PathBuf::from(std::env::var_os("RUNE_QA").unwrap());
        let epoch = 1797897600;
        let digest = qa.join("exchange-qa.json");
        if digest.exists() {
            rates.load_fixture(&fs::read(digest).unwrap(), epoch);
            let hourly = evaluate(&lines, &table, &rates, epoch + 5);
            let q = hourly[8].as_ref().unwrap();
            println!("GGG: {q:?}");
            assert_eq!(q.source, exchange::Source::Hour);
        }
        rates.observe(name, unit, epoch);
        let values = evaluate(&lines, &table, &rates, epoch + 5);
        assert_eq!(
            evaluate(&lines, &Poe2PriceTable::default(), &rates, epoch + 5)[8]
                .as_ref()
                .unwrap()
                .total,
            60.
        );
        let q = values[8].as_ref().unwrap();
        println!("Alva: {q:?} {lines:?}");
        assert_eq!(
            (q.amount, q.total, q.source),
            (2, 60., exchange::Source::Alva(0))
        );
        assert!(values.iter().flatten().all(|v| v.total <= 60.));
        let mut canvas = draw::Canvas::create().unwrap();
        canvas.paint(&rs, &values, false, &[]);
        canvas
            .snapshot(&imageops::crop_imm(&menu, 0, 0, 562, 611).to_image())
            .save(qa.join("runes-exchange-preview.png"))
            .unwrap();
    }
}

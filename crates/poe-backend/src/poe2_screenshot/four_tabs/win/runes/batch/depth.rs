//! Read just the first five priced rows of the English Market Ratio tooltip.
//! The sixth "<" aggregate has no executable price. Do not include it.
use super::*;
use crate::exchange_routes::f7::{self, Pair};

fn decimal(s: &str) -> Option<u64> {
    let (whole, fraction) = s.split_once('.').unwrap_or((s, ""));
    if whole.is_empty()
        || fraction.len() > 2
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let v = whole.parse::<u64>().ok()?;
    if v > 1_000_000 {
        return None;
    }
    let n = v * 100 + format!("{fraction:0<2}").parse::<u64>().ok()?;
    (n > 0).then_some(n)
}

fn ratio_parts(price: &str) -> Option<(u64, u64)> {
    let price = price.replace(',', ".");
    let mut parts = price
        .split(|c: char| c == ':' || c.is_whitespace())
        .filter(|p| !p.is_empty());
    let want = decimal(parts.next()?)?;
    let give = decimal(parts.next()?)?;
    if parts.next().is_some() || want.min(give) != 100 {
        return None;
    }
    let mut a = want;
    let mut b = give;
    while b != 0 {
        (a, b) = (b, a % b)
    }
    Some((give / a, want / a))
}

fn stock_amount(stock: &str) -> Option<u64> {
    let n = stock
        .replace([' ', ',', '\u{a0}'], "")
        .parse::<u64>()
        .ok()?;
    (1..=1_000_000_000).contains(&n).then_some(n)
}

fn parse(words: &[String], rate: f64) -> Vec<[u64; 3]> {
    let mut prev = rate;
    let mut levels = vec![];
    for (index, row) in words.chunks_exact(2).take(5).enumerate() {
        // Windows OCR may drop the isolated "1". The independently read
        // top price fixes the scale. Never infer a price in the reverse pair.
        // Short first prices such as "19 : 1" can be missing entirely.
        // Use the actual Market Ratio only on row 1, never invent a Stock.
        // Both samples must agree, and depth() rechecks the header afterwards.
        let parsed = ratio_parts(&row[0]).or_else(|| {
            if index == 0 && row[0].trim().is_empty() && rate.is_finite() && rate > 0. {
                let price = if rate >= 1. {
                    format!("{rate:.2}:1")
                } else {
                    format!("1:{:.2}", rate.recip())
                };
                return ratio_parts(&price);
            }
            let n = row[0].trim().trim_matches(':').trim().replace(',', ".");
            // The first row sometimes loses its colon entirely. Only accept
            // joined digits if the independently checked header agrees.
            if index == 0 && n.len() == 2 && n.bytes().all(|c| c.is_ascii_digit()) {
                if let Some((g, w)) = ratio_parts(&format!("{}:{}", &n[..1], &n[1..])) {
                    if (w as f64 / g as f64 - rate).abs() < 0.0000001 {
                        return Some((g, w));
                    }
                }
            }
            if decimal(&n)? <= 100 {
                return None;
            }
            if prev > 1.0 {
                ratio_parts(&format!("{n}:1"))
            } else {
                ratio_parts(&format!("1:{n}"))
            }
        });
        let Some((give, want)) = parsed else {
            break;
        };
        let value = want as f64 / give as f64;
        if (index == 0 && (value - rate).abs() > 0.0000001) || (index > 0 && value >= prev) {
            break;
        }
        prev = value;
        // A missing quantity never contributes units. Subsequent worse
        // prices still provide a conservative, independently checked depth.
        if let Some(stock) = stock_amount(&row[1]) {
            levels.push([give, want, stock]);
        }
    }
    levels
}

fn repeated_digits(s: &str) -> Option<String> {
    let compact = s.replace([' ', ',', '\u{a0}'], "");
    if compact.len() < 3 || compact.len() % 3 != 0 || !compact.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let first = &compact[..compact.len() / 3];
    (first.repeat(3) == compact).then(|| first.to_owned())
}

// A short market header like "1 : 2" can be dropped altogether. Split
// on the actual dot pattern; each side must fit a single digit.
pub(super) fn short_rate(row: &Row, ocr: &OcrEngine) -> Result<Option<f64>> {
    let Some(colon) = alva::colon_at(row) else {
        return Ok(None);
    };
    let mut digits = vec![];
    for range in [0..colon - 3, colon + 4..130] {
        let ink = |x: &usize| row.mask.chunks_exact(130).any(|line| line[*x] < 128);
        let Some(start) = range.clone().find(ink) else {
            return Ok(None);
        };
        let end = range.clone().rfind(ink).unwrap() + 1;
        if !(3..=10).contains(&(end - start)) {
            return Ok(None);
        }
        let mask = row
            .mask
            .chunks_exact(130)
            .flat_map(|line| {
                let mut part = line[start..end].to_vec();
                part.extend_from_slice(&[255; 3]);
                part.repeat(3)
            })
            .collect();
        digits.push(Row {
            y: 0,
            left: RIGHT - 3 * (end - start + 3) as u32,
            mask,
        });
    }
    let words = recognize(ocr, &digits)?;
    let (Some(a), Some(b)) = (repeated_digits(&words[0]), repeated_digits(&words[1])) else {
        return Ok(None);
    };
    if a.len() != 1 || b.len() != 1 || (a != "1" && b != "1") {
        return Ok(None);
    }
    Ok(alva::ratio(&format!("{a}:{b}")))
}

fn tooltip(pt: POINT, ocr: &OcrEngine) -> Result<Vec<String>> {
    // Anchor is the first lit pixel of the title, not the screen origin.
    let img = grab_rect(
        POINT {
            x: pt.x + 18,
            y: pt.y + 108,
        },
        206,
        116,
    )?;
    let mut rows = vec![];
    for i in 0..5 {
        let y = i * 23;
        for (left, width) in [(0, 99), (101, 102)] {
            let mut mask = vec![255; (ROW_H * width) as usize];
            for dy in 0..20 {
                for x in 0..width {
                    let [r, g, _, _] = img.get_pixel(left + x, y + dy).0;
                    mask[((6 + dy) * width + x) as usize] =
                        255 - r.min(g).saturating_sub(117).saturating_mul(3);
                }
            }
            rows.push(Row {
                y,
                left: RIGHT - width,
                mask,
            });
        }
    }
    // Require actual ink in both top cells. If the popup has disappeared,
    // the editable ratio below the title must never be treated as Stock.
    if rows[..2]
        .iter()
        .any(|r| r.mask.iter().filter(|&&v| v < 158).count() < 9)
    {
        return Ok(vec![]);
    }
    let mut words = recognize(ocr, &rows)?;
    // Small numbers can vanish when Windows treats them as stray glyphs.
    // Try a higher-contrast print of the same cells, never an adjacent row.
    if words.iter().any(|w| w.trim().is_empty()) {
        for (index, row) in rows.iter_mut().enumerate() {
            for v in &mut row.mask {
                *v = if *v < 158 { 0 } else { 255 };
            }
            // OCR often drops a single digit in a large empty field. Repeat
            // exactly the same stock cell and require three matching readings.
            if index % 2 == 1 {
                let width = (RIGHT - row.left) as usize;
                let ink = |x: &usize| row.mask.chunks_exact(width).any(|line| line[*x] == 0);
                let Some(start) = (0..width).find(ink) else {
                    continue;
                };
                let end = (0..width).rfind(ink).unwrap() + 1;
                // Trailing whitespace must be short enough for OCR to see a word.
                row.mask = row
                    .mask
                    .chunks_exact(width)
                    .flat_map(|line| {
                        let mut ink = line[start..end].to_vec();
                        ink.extend_from_slice(&[255; 3]);
                        ink.repeat(3)
                    })
                    .collect();
                row.left = RIGHT - 3 * (end - start + 3) as u32;
            }
        }
        for (index, (word, retry)) in words.iter_mut().zip(recognize(ocr, &rows)?).enumerate() {
            if word.trim().is_empty() {
                *word = if index % 2 == 0 {
                    retry
                } else {
                    repeated_digits(&retry).unwrap_or_default()
                };
            }
        }
    }
    Ok(words)
}
impl Scan<'_> {
    pub(super) fn depth(&mut self, have: &str, want: &str, rate: Option<f64>) -> Result<bool> {
        self.guard()?;
        let mut levels = vec![];
        if let Some(top) = rate {
            let pt = self.panel.context("Alva")?;
            self.live.move_to(
                (pt.x - self.live.base.x + 56).try_into()?,
                (pt.y - self.live.base.y + 38).try_into()?,
            )?;
            self.wait(200)?;
            let mut previous = vec![];
            for _ in 0..3 {
                self.guard()?;
                let words = tooltip(pt, self.ocr)?;
                let current = parse(&words, top);
                if !current.is_empty() && previous.first() == current.first() {
                    levels = previous
                        .iter()
                        .zip(&current)
                        .take_while(|(a, b)| a == b)
                        .map(|(a, _)| *a)
                        .collect();
                    break;
                }
                previous = current;
                self.wait(90)?;
            }
            self.live
                .move_to(picker::PARK.0 as u32, picker::PARK.1 as u32)?;
            self.wait(120)?;
            let fields = self.main()?.context("Вікно Alva закрито")?;
            let raw = recognize(self.ocr, &fields)?;
            let final_rate = self.market_rate(&fields[2], &raw[2])?;
            if !picker::matches(&raw[0], want, self.names)
                || !picker::matches(&raw[1], have, self.names)
                || final_rate != rate
            {
                levels.clear();
            }
        }
        self.guard()?;
        let confirmed = !levels.is_empty();
        f7::record(
            self.league,
            Pair {
                have: have.into(),
                want: want.into(),
                at: chrono::Utc::now().timestamp(),
                top: rate,
                levels,
            },
        )?;
        Ok(confirmed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn level(price: &str, stock: &str) -> Option<[u64; 3]> {
        let (give, want) = ratio_parts(price)?;
        Some([give, want, stock_amount(stock)?])
    }
    #[test]
    fn unreadable_stock_is_not_borrowed_from_next_price() {
        let words = [
            "1 83", "", "1 84", "", "1 85", "31", "1 86", "15", "1 87", "29",
        ]
        .map(str::to_owned);
        assert_eq!(
            parse(&words, 1. / 83.),
            vec![[85, 1, 31], [86, 1, 15], [87, 1, 29]]
        );
        assert!(parse(&words, 1. / 82.).is_empty());
    }
    #[test]
    fn short_stock_requires_agreement() {
        assert_eq!(
            parse(&["12", "598", "1 4", "1"].map(str::to_owned), 0.5),
            vec![[2, 1, 598], [4, 1, 1]]
        );
        assert_eq!(
            parse(&["12", "598"].map(str::to_owned), 12.),
            vec![[1, 12, 598]]
        );
        assert_eq!(repeated_digits("1 1 1").as_deref(), Some("1"));
        assert_eq!(
            repeated_digits("1 836 1 836 1 836").as_deref(),
            Some("1836")
        );
        for invalid in ["", "1 2 1", "2 2", "1 . 1"] {
            assert_eq!(repeated_digits(invalid), None);
        }
    }
    #[test]
    fn directional_ratio_and_stock() {
        assert_eq!(level("22.50 : 1", "1 836"), Some([2, 45, 1836]));
        assert_eq!(level("1 : 351", "19"), Some([351, 1, 19]));
        let words = [
            "22.50 : 1",
            "225",
            "18.50 : 1",
            "333",
            "< 18.50 : 1",
            "1 893",
        ]
        .map(str::to_owned);
        assert_eq!(parse(&words, 22.5), vec![[2, 45, 225], [2, 37, 333]]);
        assert!(parse(&words, 14.).is_empty());
        assert!(level("1 : 0", "4").is_none());
        assert_eq!(
            parse(
                &["", "114", "18.50", "333", "", "273"].map(str::to_owned),
                19.
            ),
            vec![[1, 19, 114], [2, 37, 333]]
        );
        assert_eq!(
            parse(&["", "3"].map(str::to_owned), 1. / 383.),
            vec![[383, 1, 3]]
        );
        assert!(parse(&["", ""].map(str::to_owned), 19.).is_empty());
        assert!(parse(&["", "No Stock"].map(str::to_owned), 19.).is_empty());
        assert_eq!(
            parse(&["22.50", "405", "18.50", "333"].map(str::to_owned), 22.5),
            vec![[2, 45, 405], [2, 37, 333]]
        );
        assert_eq!(
            parse(&["310", "18", "315", "4"].map(str::to_owned), 1. / 310.),
            vec![[310, 1, 18], [315, 1, 4]]
        );
    }
    #[test]
    #[ignore = "read-only test, hover Market Ratio in the foreground game"]
    fn hovered_exchange() {
        let _apartment = Apartment::init().unwrap();
        let ocr = engine().unwrap();
        let w = foreground().expect("PoE 2 foreground");
        let (pt, fields) = alva::capture(w).unwrap_or_else(|| {
            // Hover can tint the anchor used for normal capture. Test only
            // the English 1920x1080 layout after checking the foreground.
            let base = origin(w).unwrap();
            let pt = POINT {
                x: base.x + 510,
                y: base.y + 130,
            };
            let frame = grab_rect(
                POINT {
                    x: pt.x - 208,
                    y: pt.y - 8,
                },
                666,
                136,
            )
            .unwrap();
            (pt, alva::fields(&frame, 208, 8).unwrap())
        });
        let raw = recognize(&ocr, &fields).unwrap();
        let words = tooltip(pt, &ocr).unwrap();
        println!("market {raw:?}, tooltip {words:?}");
        let rate = alva::ratio(&alva::market_text(&fields[2], &raw[2]))
            .or_else(|| short_rate(&fields[2], &ocr).unwrap());
        // Hover tints the title. F7 reads it before and after the hover.
        // For an independent check of the open tooltip, accept a separately
        // supplied I Want:I Have ratio only with an exact Stock comparison.
        let expected = std::env::var("ALVA_EXPECT_LEVELS").ok().map(|text| {
            serde_json::from_str::<Vec<[u64; 3]>>(&text).expect("expected [[have,want,stock],...]")
        });
        let top = rate
            .or_else(|| {
                let &[give, want, _] = expected.as_ref()?.first()?;
                assert_ne!(give, 0);
                assert!(!words[0].trim().is_empty(), "missing first tooltip price");
                Some(want as f64 / give as f64)
            })
            .expect("Market Ratio or independent ALVA_EXPECT_LEVELS");
        let levels = parse(&words, top);
        println!("header {rate:?}, parsed {levels:?}");
        assert!(!levels.is_empty());
        if let Some(expected) = expected {
            assert_eq!(levels, expected);
        }
    }
}

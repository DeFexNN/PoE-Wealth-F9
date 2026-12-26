//! Layout of Alva's English 1920x1080 selector. Offsets are relative to
//! the client's top left. Revalidate the search frame before each input.
use super::*;
pub(super) const ALL: (i32, i32) = (258, 164);
pub(super) const SEARCH: (i32, i32) = (690, 940);
pub(super) const PARK: (i32, i32) = (370, 111);

pub(super) fn visible(img: &RgbaImage) -> bool {
    if img.width() < 1086 || img.height() < 959 {
        return false;
    }
    let gold = |x, y| {
        let [r, g, b, _] = img.get_pixel(x, y).0;
        r > 85 && r.saturating_sub(b) > 30 && r > g && g > b
    };
    let line = |y| (576..842).step_by(4).filter(|&x| gold(x, y)).count() > 50;
    let dark = (578..811)
        .step_by(3)
        .filter(|&x| img.get_pixel(x, 928)[1] < 38)
        .count();
    let close = (1058..1074)
        .flat_map(|x| (108..122).map(move |y| (x, y)))
        .filter(|&(x, y)| {
            let [r, g, b, _] = img.get_pixel(x, y).0;
            r > 60 && r > g.saturating_add(30) && g >= b
        })
        .count();
    let search = (923..=927).any(line) && (952..=956).any(line);
    let sidebar = [166, 205, 247, 286]
        .into_iter()
        .filter(|&y| {
            (197..289)
                .filter(|&x| {
                    let [r, g, b, _] = img.get_pixel(x, y).0;
                    g > 142 && r >= g && g > b && r.saturating_sub(b) > 15
                })
                .count()
                > 3
        })
        .count();
    search && (dark > 45 || close > 16) && (close > 16 || sidebar >= 2)
}
fn label(img: &RgbaImage, x: u32, y: u32, w: u32, h: u32, cut: u8) -> Row {
    let mut mask = vec![255; (w * ROW_H) as usize];
    for j in 0..h {
        for i in 0..w {
            let [r, g, _, _] = img.get_pixel(x + i, y + j).0;
            mask[(((ROW_H - h) / 2 + j) * w + i) as usize] =
                255 - r.min(g).saturating_sub(cut).saturating_mul(3);
        }
    }
    Row {
        y,
        left: RIGHT - w,
        mask,
    }
}
pub(super) fn confirm(img: &RgbaImage, ocr: &OcrEngine) -> Result<bool> {
    if !visible(img) {
        return Ok(false);
    }
    let rows = [
        label(img, 198, 151, 83, 27, 135),
        label(img, 198, 192, 126, 27, 135),
        label(img, 198, 232, 148, 28, 132),
        label(img, 198, 273, 150, 28, 128),
        label(img, 198, 516, 135, 28, 128),
    ];
    let words = recognize(ocr, &rows)?;
    Ok(words
        .iter()
        .filter(|s| {
            matches!(
                normalize(s).as_str(),
                "all" | "owned" | "popular" | "currency" | "essences" | "runes" | "fragments"
            )
        })
        .count()
        >= 2)
}
pub(super) fn wants(img: &RgbaImage) -> bool {
    // The "I Want" panel uses olive paint. "I Have" uses bronze.
    (512..564)
        .filter(|&x| {
            let [r, g, b, _] = img.get_pixel(x, 114).0;
            r.abs_diff(g) < 18 && g.saturating_sub(b) > 14
        })
        .count()
        > 28
}
pub(super) fn results(img: &RgbaImage, ocr: &OcrEngine) -> Result<Vec<((i32, i32), String)>> {
    ensure!(visible(img), "Не видно пошук Alva");
    let mut cells = vec![];
    let mut labels = vec![];
    for y in [179, 226, 260] {
        for x in [405, 628, 850] {
            // Read the name only. Inventory counts overlap the icon.
            let start = x + 40;
            let ink =
                |a, b| (a..b).any(|j| (start..start + 172).any(|i| img.get_pixel(i, j)[1] > 165));
            if !ink(y + 2, y + 38) {
                continue;
            }
            cells.push(((x + 94) as i32, (y + 19) as i32));
            if ink(y + 2, y + 8) && ink(y + 32, y + 38) {
                labels.push(label(img, start, y, 174, 20, 100));
                labels.push(label(img, start, y + 20, 174, 20, 100));
            } else {
                labels.push(label(img, start, y + 4, 174, 32, 100));
                labels.push(Row {
                    y,
                    left: RIGHT - 8,
                    mask: vec![255; 8 * 32],
                });
            }
        }
    }
    if cells.is_empty() {
        return Ok(vec![]);
    }
    let words = recognize(ocr, &labels)?;
    Ok(cells
        .into_iter()
        .zip(words.chunks_exact(2).map(|a| a.join(" ").trim().to_owned()))
        .collect())
}

pub(super) fn choose(
    candidates: &[((i32, i32), String)],
    target: &str,
    names: &[String],
) -> Option<(i32, i32)> {
    // Popular and Currency can list the same exact item. Never prefer a
    // fuzzy match over an exact label, or choose between ambiguous OCR rows.
    let key = normalize(target);
    if let Some((point, _)) = candidates.iter().find(|(_, label)| normalize(label) == key) {
        return Some(*point);
    }
    let mut hits = candidates.iter().filter(|(_, s)| matches(s, target, names));
    let point = hits.next()?.0;
    hits.next().is_none().then_some(point)
}

pub(super) fn matches(label: &str, target: &str, names: &[String]) -> bool {
    let k = normalize(label);
    let t = normalize(target);
    if k == t {
        return true;
    }
    // OCR sometimes misreads the last letter of Rune or clips it at
    // the right edge. Only allow one error on a long, unambiguous label.
    if k.len() >= 11 && distance(&k, &t) == 1 {
        return !names
            .iter()
            .any(|n| n != target && distance(&normalize(n), &k) <= 1);
    }
    // Long labels can be clipped with an ellipsis. Never fuzzy-match two
    // different items, especially a normal, Lesser, Greater or Perfect Rune.
    if k.len() < 10 || !t.starts_with(&k) || !label.trim_end().ends_with(['.', '…']) {
        return false;
    }
    !names
        .iter()
        .any(|n| n != target && normalize(n).starts_with(&k))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_first_across_popular_and_currency() {
        let rows = [
            ((1, 1), "Greater Exalted Orb".into()),
            ((2, 2), "Exalted Orb".into()),
            ((3, 3), "Exalted Orb".into()),
        ];
        assert_eq!(choose(&rows, "Exalted Orb", &[]), Some((2, 2)));
    }
    #[test]
    fn variants() {
        let names = vec![
            "Greater Iron Rune".to_string(),
            "Iron Rune".into(),
            "Lesser Iron Rune".into(),
        ];
        assert!(!matches("Greater Iron Rune", "Iron Rune", &names));
        assert!(matches("Iron rune", "Iron Rune", &names));
        assert!(!matches("Iron", "Iron Rune", &names));
        assert!(matches("Lesser Iron Runc", "Lesser Iron Rune", &names));
        assert!(!matches("Lesser Iron Runc", "Greater Iron Rune", &names));
    }
    #[test]
    #[ignore = "Windows OCR with 1080p selector reference"]
    fn selector() {
        let _apt = Apartment::init().unwrap();
        let ocr = engine().unwrap();
        let qa = PathBuf::from(std::env::var_os("RUNE_QA").unwrap());
        let reference = image::open(qa.join("alva-I-have.png"))
            .unwrap()
            .into_rgba8();
        let img = imageops::resize(&reference, 932, 859, imageops::FilterType::Triangle);
        let mut screen = RgbaImage::new(1920, 1080);
        imageops::overlay(&mut screen, &img, 162, 104);
        // The native one-pixel frame cannot survive antialiasing at 75%.
        for x in 571..850 {
            for y in [925, 954] {
                screen.put_pixel(x, y, image::Rgba([135, 97, 57, 255]));
            }
        }
        assert!(confirm(&screen, &ocr).unwrap());
        let read = results(&screen, &ocr).unwrap();
        println!("Selector: {read:?}");
        assert!(read
            .iter()
            .any(|(p, n)| p.0 == 722 && normalize(n) == "exaltedorb"));
        assert!(!visible(&RgbaImage::new(1920, 1080)));
    }
}

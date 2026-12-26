use super::*;
use std::sync::LazyLock;

fn red(im: &RgbaImage, x: i32, y: i32) -> u8 {
    im.get_pixel(x as u32, y as u32)[0]
}

// Use the Act buttons, which are still visible when the parchment covers
// WORLD. Avoid reading the map area during combat, in stash or at the merchant.
pub(super) fn world(strip: &RgbaImage) -> bool {
    if strip.dimensions() != (575, 24) {
        return false;
    }
    let tabs = [42, 126, 206, 286, 366, 446, 535];
    tabs.iter()
        .filter(|&&x| {
            let mut text = 0;
            let mut dark = 0;
            for dx in -28..28 {
                for y in 6..21 {
                    let [r, g, b, _] = strip.get_pixel((x + dx) as u32, y).0;
                    if r > 105 && g > 83 && r.saturating_sub(b) > 15 {
                        text += 1;
                    }
                    if r < 83 {
                        dark += 1;
                    }
                }
            }
            (62..=330).contains(&text) && dark > 420
        })
        .take(2)
        .count()
        == 2
}

fn heading(im: &RgbaImage, x: i32, y: i32) -> bool {
    // Check light glyph strokes, dark gaps and the blue-grey header ground.
    // The search loop has already checked bounds.
    let r = |i, j| red(im, x + i, y + j);
    // A pointer or one compression artefact can obscure part of the title.
    // Keep the colour and stroke checks below even when one anchor is missing.
    if (r(-78, -6) < 165 && r(45, -1) < 165)
        || [
            r(-78, -6) < 165,
            r(-78, 4) < 165,
            r(-62, -1) < 165,
            r(45, -1) < 165,
            r(-58, 0) > 159,
            r(10, 9) > 153,
        ]
        .into_iter()
        .filter(|v| *v)
        .count()
            > 1
    {
        return false;
    }
    let bright = [
        (-39, -1),
        (27, -1),
        (63, 4),
        (75, -1),
        (-3, -8),
        (-28, 3),
        (-43, 0),
        (-8, 0),
        (57, -5),
        (77, 5),
    ];
    let dark = [
        (-72, 0),
        (-45, 3),
        (-29, -8),
        (40, 10),
        (85, -2),
        (-18, 3),
        (-38, 3),
        (-48, 5),
        (22, 5),
        (32, 5),
    ];
    bright.iter().filter(|&&(i, j)| r(i, j) > 160).count() >= 8
        && dark.iter().filter(|&&(i, j)| r(i, j) < 155).count() >= 8
        && [-85, -65, -45, -25, 0, 25, 45, 65, 85]
            .iter()
            .filter(|&&i| {
                let [r, g, b, _] = im.get_pixel((x + i) as u32, (y + 9) as u32).0;
                g > r && (65..170).contains(&b) && g >= b
            })
            .count()
            >= 6
}

const W: usize = 212;
const H: usize = 28;
const N: usize = W * H / 16;
type Feature = [f32; N];
fn normalize_feature(mut v: Feature) -> Feature {
    let avg = v.iter().sum::<f32>() / N as f32;
    for n in &mut v {
        *n -= avg;
    }
    let norm = v.iter().map(|p| p * p).sum::<f32>().sqrt().max(0.01);
    for n in &mut v {
        *n /= norm;
    }
    v
}

// Coarse ink density in 4×4 cells, derived from observed English title
// lines. Keep a margin against the runner-up, then fall back to local OCR.
static REFERENCES: LazyLock<Vec<(&'static Island, Feature)>> = LazyLock::new(|| {
    include_str!("signatures.txt")
        .lines()
        .filter_map(|s| {
            let (key, ink) = s.split_once(' ')?;
            let island = ISLANDS.iter().find(|i| normalize(i.clue) == key)?;
            let digits = ink
                .chars()
                .map(|c| c.to_digit(16).map(|n| n as f32))
                .collect::<Option<Vec<_>>>()?;
            Some((island, normalize_feature(digits.try_into().ok()?)))
        })
        .collect()
});

struct Line {
    ink: Vec<u8>,
}
impl Line {
    fn sample(im: &RgbaImage, x: i32, y: i32) -> Self {
        let mut ink = Vec::with_capacity(W * H);
        for j in 0..H {
            for i in 0..W {
                let r = red(im, x + i as i32 - W as i32 / 2, y + j as i32 - H as i32 / 2);
                ink.push(r);
            }
        }
        Self { ink }
    }
    fn shifted(&self, dx: isize, dy: isize) -> Feature {
        let mut feature = [0.; N];
        for (j, line) in self.ink.chunks_exact(W).enumerate() {
            let y = j.wrapping_add_signed(dy);
            if y >= H {
                continue;
            }
            for (i, &r) in line.iter().enumerate() {
                let x = i.wrapping_add_signed(dx);
                if x < W {
                    feature[(y / 4) * (W / 4) + x / 4] += 120u8.saturating_sub(r) as f32;
                }
            }
        }
        normalize_feature(feature)
    }
    fn blank(&self) -> bool {
        self.ink.iter().filter(|&&r| r < 80).take(85).count() < 85
    }
    fn template(&self) -> Option<&'static Island> {
        if self.blank() {
            return None;
        }
        // The title and the handwritten text are rasterised separately.
        // Rank different clues, not two alignments of the same clue.
        let mut scores = vec![0f32; REFERENCES.len()];
        for dy in -2..=2 {
            for dx in -1..=1 {
                let f = self.shifted(dx, dy);
                for (score, (_, sig)) in scores.iter_mut().zip(REFERENCES.iter()) {
                    let similarity = f.iter().zip(sig).map(|(a, b)| a * b).sum::<f32>();
                    *score = score.max(similarity);
                }
            }
        }
        let mut best = (0., None);
        let mut next = 0f32;
        for (score, (island, _)) in scores.into_iter().zip(REFERENCES.iter()) {
            if score > best.0 {
                next = best.0;
                best = (score, Some(*island));
            } else {
                next = next.max(score);
            }
        }
        if best.0 >= 0.84 && best.0 - next > 0.09 {
            best.1
        } else {
            None
        }
    }
    fn row(&self, threshold: u8) -> Row {
        let mut mask = vec![255; W * ROW_H as usize];
        for (dst, src) in mask[W * 2..].iter_mut().zip(&self.ink) {
            *dst = src.saturating_sub(threshold).saturating_mul(4);
        }
        Row {
            left: RIGHT - W as u32,
            y: 0,
            mask,
        }
    }
}
fn from_text(text: &str) -> Option<&'static Island> {
    let needle = normalize(text);
    if !(5..=24).contains(&needle.len()) {
        return None;
    }
    let mut best = (usize::MAX, None);
    let mut next = usize::MAX;
    for item in &ISLANDS {
        let key = normalize(item.clue);
        let d = distance(&needle, &key);
        if d < best.0 {
            next = best.0;
            best = (d, Some(item));
        } else {
            next = next.min(d);
        }
    }
    let island = best.1?;
    if best.0 * 3 <= normalize(island.clue).len() && next >= best.0 + 2 {
        Some(island)
    } else {
        None
    }
}

pub(super) struct Panel {
    pub origin: (i32, i32),
    lines: Vec<Line>,
}
impl Panel {
    pub fn same(&self, other: &Self) -> bool {
        self.lines.len() == other.lines.len()
            && self.lines.iter().zip(&other.lines).all(|(a, b)| {
                a.ink
                    .iter()
                    .zip(&b.ink)
                    .filter(|(x, y)| (**x < 80) != (**y < 80))
                    .take(50)
                    .count()
                    < 50
            })
    }
    pub fn identify(&self, ocr: &mut Option<OcrEngine>, attempt: u8) -> List {
        let mut result: List = self.lines.iter().map(Line::template).collect();
        if result.iter().all(Option::is_some) {
            return result;
        }
        if ocr.is_none() {
            *ocr = engine().ok();
        }
        let Some(engine) = ocr.as_ref() else {
            return result;
        };
        // Read both high-contrast variants in a single call to the Windows OCR
        // engine. A disagreement is left unresolved instead of guessing a tier.
        let thresholds = match attempt {
            0 => [35, 61],
            1 => [18, 77],
            _ => [45, 90],
        };
        let rows: Vec<_> = self
            .lines
            .iter()
            .flat_map(|l| thresholds.map(|t| l.row(t)))
            .collect();
        if let Ok(labels) = recognize(engine, &rows) {
            for (entry, variants) in result.iter_mut().zip(labels.chunks_exact(2)) {
                if entry.is_some() {
                    continue;
                }
                let a = from_text(&variants[0]);
                let b = from_text(&variants[1]);
                *entry = match (a, b) {
                    (Some(u), Some(v)) if u.clue != v.clue => None,
                    _ => a.or(b),
                };
            }
        }
        result
    }
}

pub(super) fn panel(im: &RgbaImage, x: i32, y: i32) -> Option<Panel> {
    if x < 106
        || y < 12
        || x + 106 > im.width() as i32
        || y + 133 > im.height() as i32
        || !heading(im, x, y)
    {
        return None;
    }
    let mut lines: Vec<_> = ROW_Y.iter().map(|dy| Line::sample(im, x, y + dy)).collect();
    while lines.last().is_some_and(Line::blank) {
        lines.pop();
    }
    (!lines.is_empty()).then_some(Panel {
        origin: (0, 0),
        lines,
    })
}
pub(super) fn locate(im: &RgbaImage) -> Option<(i32, i32, Panel)> {
    for y in 12..=im.height() as i32 - 133 {
        for x in 106..=im.width() as i32 - 106 {
            if red(im, x - 78, y - 6) < 165 && red(im, x + 45, y - 1) < 165 {
                continue;
            }
            if let Some(p) = panel(im, x, y) {
                return Some((x, y, p));
            }
        }
    }
    None
}

#[test]
fn dictionary_and_fuzzy_matching() {
    assert_eq!(REFERENCES.len(), 15);
    for v in ISLANDS {
        let s = v.clue.to_uppercase();
        assert_eq!(from_text(&s).unwrap().name, v.name);
        assert_eq!(from_text(&s[1..]).unwrap().name, v.name);
    }
    assert_eq!(
        from_text("Origln of the faIl").unwrap().name,
        "Obscure Island"
    );
    for noise in [
        "",
        "Olroth's Logbook",
        "Uncharted Waters",
        "Island Rumours",
        "fall",
        "the circle",
    ] {
        assert!(from_text(noise).is_none(), "{noise}");
    }
}

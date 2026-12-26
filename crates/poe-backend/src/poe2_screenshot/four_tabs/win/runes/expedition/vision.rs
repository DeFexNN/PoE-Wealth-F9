use super::*;
use std::sync::LazyLock;

// Compact visual fingerprints, NOT read from the game. Two frame anchors sampled
// at stride 2, then 15×15 alpha-weighted luminance descriptors for all 33 runes
// (PoE2DB Runeshape Combinations). Non-priority runes are essential negatives.
const DIM: usize = 15;
const N: usize = DIM * DIM;
type Feature = [f32; N];
fn normalize(mut a: Feature) -> Option<Feature> {
    let avg = a.iter().sum::<f32>() / N as f32;
    for v in &mut a {
        *v -= avg;
    }
    let norm = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm < 120. {
        return None;
    }
    for v in &mut a {
        *v /= norm;
    }
    Some(a)
}
struct Patterns {
    page: Vec<u8>,
    edge: Vec<u8>,
    runes: Vec<(&'static str, Feature)>,
}
static DATA: LazyLock<Patterns> = LazyLock::new(|| {
    let mut rows = include_str!("patterns.txt").lines().map(|s| {
        let (key, data) = s.split_once(' ').unwrap();
        (
            key,
            data.chars()
                .map(|c| c.to_digit(16).unwrap() as u8 * 17)
                .collect::<Vec<_>>(),
        )
    });
    let page = rows.next().unwrap().1;
    let edge = rows.next().unwrap().1;
    let runes = rows
        .map(|(key, data)| {
            (
                key,
                normalize(std::array::from_fn(|i| data[i] as f32)).unwrap(),
            )
        })
        .collect();
    Patterns { page, edge, runes }
});

pub(super) fn identify(frame: &RgbaImage, x: i32, y: i32, paper: bool) -> Option<&'static str> {
    let r = if paper { 16 } else { 20 };
    if x < r + 2
        || y < r + 2
        || x + r + 2 >= frame.width() as i32
        || y + r + 2 >= frame.height() as i32
    {
        return None;
    }
    // Inverted ink on parchment, glowing strokes on a dark circular socket.
    // Opulent has gold ink with a dark outline and needs chroma instead.
    let side = (2 * r + 5) as u32;
    let mut gold = 0;
    let mut raw = GrayImage::from_fn(side, side, |i, j| {
        let [red, g, b, _] = frame
            .get_pixel((x - r - 2) as u32 + i, (y - r - 2) as u32 + j)
            .0;
        if paper
            && (4..=32).contains(&i)
            && (4..=32).contains(&j)
            && red.saturating_sub(b) > 105
            && g > 145
        {
            gold += 1;
        }
        image::Luma([if paper { 255 - g } else { g }])
    });
    if gold >= 18 {
        for (i, j, p) in raw.enumerate_pixels_mut() {
            let [red, _, b, _] = frame
                .get_pixel((x - r - 2) as u32 + i, (y - r - 2) as u32 + j)
                .0;
            p[0] = red.saturating_sub(b).saturating_sub(60);
        }
    }
    let mut scores = [0f32; 33];
    for radius in r - 1..=r {
        let size = (2 * radius + 1) as u32;
        for dx in -1..=1 {
            for dy in -1..=if paper { 2 } else { 1 } {
                let slice = imageops::crop_imm(
                    &raw,
                    (r + 2 + dx - radius) as u32,
                    (r + 2 + dy - radius) as u32,
                    size,
                    size,
                );
                let small = imageops::resize(
                    &*slice,
                    DIM as u32,
                    DIM as u32,
                    imageops::FilterType::Triangle,
                );
                let Some(p) = normalize(std::array::from_fn(|i| small.as_raw()[i] as f32)) else {
                    continue;
                };
                for (score, (_, pattern)) in scores.iter_mut().zip(&DATA.runes) {
                    let dot = p.iter().zip(pattern).map(|(a, b)| a * b).sum::<f32>();
                    *score = score.max(dot);
                }
            }
        }
    }
    let mut best = (0., None);
    let mut second = 0f32;
    for (value, (name, _)) in scores.into_iter().zip(&DATA.runes) {
        if value > best.0 {
            second = best.0;
            best = (value, Some(*name));
        } else {
            second = second.max(value);
        }
    }
    let min = if !paper {
        0.68
    } else if gold >= 18 {
        0.50
    } else {
        0.54
    };
    if best.0 >= min && best.0 - second >= 0.045 {
        best.1
    } else {
        None
    }
}

fn green(im: &RgbaImage, x: i32, y: i32) -> u8 {
    im.get_pixel(x as u32, y as u32)[1]
}
fn distance(im: &RgbaImage, x: i32, y: i32, pattern: &[u8]) -> u32 {
    let mut err = 0;
    for (j, line) in pattern.chunks_exact(11).enumerate() {
        for (i, p) in line.iter().enumerate() {
            err += green(im, x + 2 * i as i32, y + 2 * j as i32).abs_diff(*p) as u32;
        }
    }
    err / pattern.len() as u32
}

// Both sides of the bar are required. The "i" toggle on the left can be
// absent, so match the permanent metal edge, not the toggle or a filled slot.
fn bars(im: &RgbaImage) -> Vec<(i32, i32, i32)> {
    let mut result = vec![];
    let w = im.width() as i32;
    for y in 34..im.height() as i32 - 24 {
        for x in 112..w - 11 {
            if green(im, x, y) < 112
                || green(im, x - 6, y) < 112
                || green(im, x + 6, y) < 110
                || green(im, x - 9, y) > 108
                || green(im, x + 9, y) > 108
                || green(im, x, y - 6) < 110
                || green(im, x, y + 6) < 100
                || green(im, x, y - 10) > 105
                || green(im, x, y + 10) > 115
            {
                continue;
            }
            let err = distance(im, x - 10, y - 10, &DATA.page);
            if err > 35 {
                continue;
            }
            if let Some((px, py, d)) = result
                .iter_mut()
                .find(|(u, v, _)| i32::abs(x - *u) < 12 && i32::abs(y - *v) < 12)
            {
                if err < *d {
                    *px = x;
                    *py = y;
                    *d = err;
                }
            } else if result.len() < 32 {
                result.push((x, y, err));
            }
        }
    }
    result
        .into_iter()
        .filter_map(|(x, y, _)| {
            let (err, count) = (1..=12)
                .filter_map(|n| {
                    let edge = x - 107 - pitch(n - 1);
                    if edge < 4 {
                        return None;
                    }
                    let err = (-3..=3)
                        .map(|dx| distance(im, edge + dx, y - 20, &DATA.edge))
                        .min()?;
                    Some((err, n))
                })
                .min()?;
            (err <= 10).then_some((x, y, count))
        })
        .collect()
}

fn pitch(i: i32) -> i32 {
    (567 * i + 5) / 10
}

fn crown(im: &RgbaImage, x: i32, y: i32) -> bool {
    let mut warm = 0;
    for j in y - 26..=y - 20 {
        for i in x - 12..=x + 12 {
            let [r, g, b, _] = im.get_pixel(i as u32, j as u32).0;
            if r > 135 && g > 103 && r.saturating_sub(b) > 35 {
                warm += 1;
            }
        }
    }
    if warm >= 42
        && (x - 3..=x + 3)
            .any(|i| (y - 29..=y - 24).filter(|&j| green(im, i, j) > 145).count() >= 4)
    {
        return true;
    }
    // The hover tooltip can cover all three teeth. Both exposed gold
    // shoulders and a gap between them must still be visible on the same line.
    let lit = |i: i32, j: i32| {
        let [r, g, b, _] = im.get_pixel(i as u32, j as u32).0;
        r > 135 && g > 103 && r.saturating_sub(b) > 35
    };
    (y - 21..=y - 18).any(|j| {
        (8..=19).filter(|&d| lit(x - d, j)).count() >= 6
            && (8..=19).filter(|&d| lit(x + d, j)).count() >= 6
            && (-4..=4).filter(|&d| lit(x + d, j)).count() <= 2
    })
}
pub(super) fn read(im: &RgbaImage) -> Vec<Bar> {
    bars(im)
        .into_iter()
        .map(|(x, y, count)| {
            let mut slots = Vec::new();
            for n in (0..count).rev() {
                let cx = x - 60 - pitch(n);
                let marked = crown(im, cx, y);
                let empty =
                    !(cx - 11..=cx + 11).any(|i| (y - 12..=y + 10).any(|j| green(im, i, j) > 100));
                let name = if empty {
                    None
                } else {
                    identify(im, cx, y - 1, false)
                };
                slots.push(Slot {
                    marked,
                    empty,
                    name,
                });
            }
            Bar {
                x: x - 60 - pitch(count - 1) / 2,
                y,
                slots,
            }
        })
        .filter(|b| {
            let known = b.slots.iter().filter(|s| s.name.is_some()).count();
            let unknown = b
                .slots
                .iter()
                .filter(|s| !s.empty && s.name.is_none())
                .count();
            (known > 0 || b.slots.iter().any(|s| s.marked)) && unknown <= known.max(1)
        })
        .collect()
}

// Tiny probe for the explosive counter, including its dark margins and bright
// digits. Do not capture the playfield during ordinary mapping.
pub(super) fn counter(im: &RgbaImage) -> bool {
    if im.dimensions() != (47, 28) {
        return false;
    }
    let mut black = 0;
    let mut white = 0;
    for (x, y, p) in im.enumerate_pixels() {
        if (4..22).contains(&y) {
            if x < 10 || (28..37).contains(&x) {
                black += usize::from(p[1] < 28);
            } else if x < 28 {
                white += usize::from(p[1] >= 155);
            }
        }
    }
    black > 285 && (8..160).contains(&white)
}

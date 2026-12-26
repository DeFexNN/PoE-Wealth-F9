//! Passive Runeshape prices and an explicit F7 Currency Exchange scan.
use super::*;
mod alva;
mod batch;
mod draw;
mod exchange;
mod expedition;
mod gems;
mod islands;
mod merchant;
mod picker;
mod watch;
use image::GrayImage;
pub use watch::RuneOverlay;
use windows::{
    core::HSTRING,
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
};

struct Apartment;
impl Apartment {
    fn init() -> Result<Self> {
        unsafe {
            RoInitialize(RO_INIT_MULTITHREADED)?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}
fn engine() -> Result<OcrEngine> {
    let lang = Language::CreateLanguage(&HSTRING::from("en-US"))?;
    Ok(OcrEngine::TryCreateFromLanguage(&lang)?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    y: u32,
    left: u32,
    mask: Vec<u8>,
}
const RIGHT: u32 = 539;
const LEFT: u32 = 128;
const ROW_H: u32 = 32;

fn rows(frame: &RgbaImage) -> Vec<Row> {
    if frame.width() < RIGHT {
        return vec![];
    }
    let mut bands = Vec::new();
    let mut top = None;
    let mut last = 0;
    for y in 0..frame.height().min(752) {
        let light = (305..538)
            .step_by(2)
            .filter(|&x| {
                let [r, g, b, _] = frame.get_pixel(x, y).0;
                r > 155 && g > 120 && b > 85 && (9..88).contains(&r.saturating_sub(b))
            })
            .count();
        if light >= 38 {
            if top.is_none() {
                top = Some(y);
            }
            last = y;
        }
        if y >= last + 5 || y + 1 == frame.height().min(752) {
            if let Some(first) = top.take() {
                if (27..=45).contains(&(last - first)) || (63..=81).contains(&(last - first)) {
                    // Six symbols can push the reward down into a second line.
                    let mid = if last - first > 55 {
                        last - 16
                    } else {
                        (first + last) / 2
                    };
                    if mid >= 16 && mid + 16 <= frame.height() {
                        bands.push(mid);
                    }
                }
            }
        }
    }
    if bands.is_empty() || bands.len() > 14 {
        return vec![];
    }
    bands
        .into_iter()
        .map(|y| {
            let mut gap = 0;
            let mut left = LEFT;
            for x in (LEFT..RIGHT).rev() {
                if (y - 13..=y + 13).any(|dy| frame.get_pixel(x, dy)[0] < 106) {
                    gap = 0;
                } else {
                    gap += 1;
                    if gap >= 11 && x <= 454 {
                        left = x + 6;
                        break;
                    }
                }
            }
            let mut mask = Vec::with_capacity(((RIGHT - left) * ROW_H) as usize);
            for dy in y - 16..y + 16 {
                for x in left..RIGHT {
                    let r = frame.get_pixel(x, dy)[0];
                    mask.push(r.saturating_sub(42).saturating_mul(3));
                }
            }
            Row { y, left, mask }
        })
        .collect()
}

fn recognize(ocr: &OcrEngine, rows: &[Row]) -> Result<Vec<String>> {
    const STRIDE: u32 = 44;
    const Z: u32 = 3;
    let width = RIGHT - LEFT + 24;
    let height = STRIDE * rows.len() as u32;
    let mut sheet = GrayImage::from_pixel(width, height, image::Luma([255]));
    for (i, r) in rows.iter().enumerate() {
        let w = RIGHT - r.left;
        for (dy, line) in r.mask.chunks_exact(w as usize).enumerate() {
            let start = ((i as u32 * STRIDE + dy as u32 + 6) * width + 10) as usize;
            sheet.as_mut()[start..start + line.len()].copy_from_slice(line);
        }
    }
    let img = image::imageops::resize(
        &sheet,
        width * Z,
        height * Z,
        image::imageops::FilterType::Triangle,
    );
    let writer = DataWriter::new()?;
    writer.WriteBytes(img.as_raw())?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Gray8,
        img.width() as i32,
        img.height() as i32,
    )?;
    let result = ocr.RecognizeAsync(&bitmap)?.get()?;
    bitmap.Close()?;
    let mut words = vec![Vec::new(); rows.len()];
    for line in result.Lines()? {
        for word in line.Words()? {
            let b = word.BoundingRect()?;
            let id = ((b.Y + b.Height * 0.5) / (STRIDE * Z) as f32) as usize;
            if let Some(ws) = words.get_mut(id) {
                let line_y = ((b.Y + b.Height * 0.5) / Z as f32) % STRIDE as f32;
                ws.push((line_y as i32, b.X as i32, word.Text()?.to_string()));
            }
        }
    }
    Ok(words
        .into_iter()
        .map(|mut ws| {
            let top = ws.iter().map(|p| p.0).min().unwrap_or(0);
            ws.sort_by_key(|p| (p.0 - top > 10, p.1));
            ws.into_iter()
                .map(|(_, _, word)| word)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect())
}

fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<_> = (0..=b.len()).collect();
    for (i, c) in a.bytes().enumerate() {
        let mut diag = i;
        row[0] = i + 1;
        for (j, d) in b.bytes().enumerate() {
            let old = row[j + 1];
            row[j + 1] = (diag + usize::from(c != d)).min(1 + row[j].min(old));
            diag = old;
        }
    }
    row[b.len()]
}
#[derive(Debug, Clone)]
struct Quote {
    name: String,
    amount: u32,
    total: f64,
    uncertain: bool,
    source: exchange::Source,
}
fn quote(s: &str, prices: &Poe2PriceTable) -> Option<Quote> {
    let normalized = normalize(&s.replace(['×', 'х', 'Х'], "x"));
    let (amount, key) = if let Some((qty, key)) = normalized.split_once('x').filter(|(q, _)| {
        matches!(*q, "l" | "i" | "t" | "j")
            || (!q.is_empty() && q.bytes().all(|b| b.is_ascii_digit()))
    }) {
        let n = match qty {
            "l" | "i" | "t" | "j" => 1,
            _ => qty.parse::<u32>().ok()?,
        };
        if !(1..=999).contains(&n) {
            return None;
        }
        (n, key)
    } else {
        (1, normalized.as_str())
    };
    if key.len() < 5
        || key.len() > 68
        || key.starts_with("skill")
        || key.starts_with("support")
        || key.starts_with("unique")
        || key.starts_with("rareunique")
    {
        return None;
    }
    // Exact English labels also work on a cold start, before the stash cache loads.
    if let Some(name) = exchange::canonical(key) {
        let unit = prices
            .by_name
            .get(&name.to_ascii_lowercase())
            .map(|e| e.exalted_value)
            .filter(|v| v.is_finite() && *v > 0.)
            .unwrap_or_default();
        return Some(Quote {
            name: name.into(),
            amount,
            total: unit * amount as f64,
            uncertain: false,
            source: exchange::Source::Estimate,
        });
    }
    let mut best = usize::MAX;
    let mut second = usize::MAX;
    let mut item = None;
    let cap = (key.len() / 8).clamp(1, 4);
    for (name, e) in &prices.by_name {
        if e.category.starts_with("Unique") || !e.exalted_value.is_finite() || e.exalted_value <= 0.
        {
            continue;
        }
        let other = normalize(name);
        if other.len().abs_diff(key.len()) > cap + 1 {
            continue;
        }
        let d = distance(&other, key);
        if d < best {
            second = best;
            best = d;
            item = Some(e);
        } else {
            second = second.min(d);
        }
    }
    if best > cap || second == best || best > 0 && second == best + 1 {
        return None;
    }
    let item = item?;
    Some(Quote {
        name: item.name.clone(),
        amount,
        total: item.exalted_value * amount as f64,
        uncertain: best != 0,
        source: exchange::Source::Estimate,
    })
}

fn evaluate(
    lines: &[String],
    prices: &Poe2PriceTable,
    rates: &exchange::Rates,
    now: i64,
) -> Vec<Option<Quote>> {
    lines
        .iter()
        .map(|s| {
            let mut q = quote(s, prices)?;
            rates.apply(&mut q, now);
            (q.total > 0. && q.total.is_finite()).then_some(q)
        })
        .collect()
}

#[cfg(test)]
mod tests;

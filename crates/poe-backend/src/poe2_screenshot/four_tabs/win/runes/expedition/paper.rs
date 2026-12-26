use super::*;

// Slot centers in the same 1080p paper crop as runes::rows.
const SLOT_X: [i32; 6] = [73, 114, 154, 195, 235, 276];

fn crowned(frame: &RgbaImage, x: i32, y: i32) -> bool {
    if x < 19 || y < 20 || x + 19 >= frame.width() as i32 || y + 18 >= frame.height() as i32 {
        return false;
    }
    let top = y - 18;
    let pixel = |dx: i32, dy: i32| frame.get_pixel((x + dx) as u32, (top + dy) as u32).0;
    let gold = |dx, dy| {
        let [r, g, b, _] = pixel(dx, dy);
        r >= 157 && g >= 142 && r.saturating_sub(b) >= 10
    };
    // The selected frame has three bright teeth separated by dark gaps.
    // Looking only at the gold fill would also match golden rune artwork.
    [-9, 0, 9].into_iter().all(|dx| gold(dx, -2))
        && [-15, -5, 5, 15]
            .into_iter()
            .all(|dx| pixel(dx, -2)[0] < 144 && pixel(dx, -1)[0] < 144)
        && (-16..=16).filter(|&dx| gold(dx, 0)).count() >= 23
}

fn slots(frame: &RgbaImage, rows: &[Row], index: usize) -> Vec<(i32, i32, i32)> {
    let y = rows[index].y as i32;
    // Six symbols push the reward text onto a second line. Only search
    // above the text when there is room without entering the preceding row.
    let tall = index == 0 || y - rows[index - 1].y as i32 >= 60;
    SLOT_X
        .iter()
        .enumerate()
        .filter_map(|(i, &x)| {
            let cy = [y, y - 38]
                .into_iter()
                .take(if tall { 2 } else { 1 })
                .flat_map(|mid| mid - 5..=mid + 5)
                .find(|&cy| crowned(frame, x, cy))?;
            Some((i as i32 + 1, x, cy))
        })
        .collect()
}

pub(in super::super) fn choices(frame: &RgbaImage, rows: &[Row]) -> Vec<Vec<(i32, &'static str)>> {
    (0..rows.len())
        .map(|i| {
            slots(frame, rows, i)
                .into_iter()
                .filter_map(|(slot, x, y)| {
                    super::identify(frame, x, y, true).map(|name| (slot, name))
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(y: u32) -> Row {
        Row {
            y,
            left: 0,
            mask: vec![],
        }
    }

    fn crown(frame: &mut RgbaImage, x: u32, y: u32) {
        let gold = image::Rgba([228, 219, 150, 255]);
        for col in x - 18..=x + 18 {
            frame.put_pixel(col, y - 18, gold);
        }
        for tooth in [x - 9, x, x + 9] {
            for col in tooth - 1..=tooth + 1 {
                for line in y - 21..y - 18 {
                    frame.put_pixel(col, line, gold);
                }
            }
        }
    }

    #[test]
    fn matches_crowns_on_wrapped_and_single_line_recipes() {
        let mut frame = RgbaImage::new(539, 752);
        let rows = [row(223), row(267), row(314)];
        crown(&mut frame, 73, 185);
        crown(&mut frame, 276, 185);
        crown(&mut frame, 195, 266);
        crown(&mut frame, 154, 313);
        frame.put_pixel(154, 293, image::Rgba([0; 4])); // Missing middle tooth.
        assert_eq!(slots(&frame, &rows, 0), [(1, 73, 185), (6, 276, 185)]);
        assert_eq!(slots(&frame, &rows, 1), [(4, 195, 266)]);
        assert!(slots(&frame, &rows, 2).is_empty());
    }

    #[test]
    fn clipped_paper_keeps_an_empty_entry_per_row() {
        let frame = RgbaImage::new(100, 90);
        let result = choices(&frame, &[row(2), row(87)]);
        assert_eq!(result.len(), 2);
        assert!(result.iter().all(Vec::is_empty));
    }

    #[test]
    #[ignore = "Local English Runeshape screenshots in RUNE_FIXTURES"]
    fn real_paper_slot_positions() {
        let dir = std::path::PathBuf::from(std::env::var_os("RUNE_FIXTURES").unwrap());
        for (name, slot, centers) in [
            (
                "JBygRa",
                2,
                &[185, 266, 347, 428, 475, 522, 569, 617, 664][..],
            ),
            (
                "ZwBHgE",
                2,
                &[165, 213, 260, 307, 354, 402, 449, 496, 543, 591][..],
            ),
            (
                "ZFaJwt",
                2,
                &[169, 250, 297, 345, 392, 439, 486, 534, 581, 628, 675][..],
            ),
        ] {
            let path = dir.join(format!("codex-clipboard-{name}.png"));
            let frame = image::open(path).unwrap().into_rgba8();
            let frame = image::imageops::crop_imm(&frame, 0, 0, 539, 752).to_image();
            let rs = super::super::super::rows(&frame);
            assert_eq!(rs.len(), centers.len(), "{name}");
            for (i, &y) in centers.iter().enumerate() {
                assert_eq!(slots(&frame, &rs, i), [(slot, 114, y)], "{name} row {i}");
            }
        }
    }
}

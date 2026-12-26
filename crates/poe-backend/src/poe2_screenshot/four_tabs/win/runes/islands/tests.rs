use super::*;

#[test]
fn list_and_layout() {
    assert_eq!(
        ['S', 'A', 'B', 'C', 'D'].map(|tier| ISLANDS.iter().filter(|i| i.tier == tier).count()),
        [3, 4, 7, 4, 2]
    );
    assert_eq!(
        verdict(&vec![
            Some(&ISLANDS[2]),
            Some(&ISLANDS[19]),
            Some(&ISLANDS[15])
        ]),
        ("Заради Olroth", 'S')
    );
    assert_eq!(verdict(&vec![None, Some(&ISLANDS[16])]).0, "Звір написи");
    assert_eq!(verdict(&vec![None, None]), ("Звір написи", '?'));
    assert_eq!(verdict(&[Some(&ISLANDS[2]), None]), ("Звір написи", '?'));
    assert_eq!(
        verdict(&[Some(&ISLANDS[2]), Some(&ISLANDS[0])]).0,
        "Фарм · Perfect Flux"
    );
    for x in 160..=1760 {
        for y in [117, 280, 860, 920] {
            let (l, t) = position(x, y);
            assert!(l >= 0 && t >= 88 && l + WIDTH <= 1920 && t + HEIGHT <= 1080);
            assert!(l + WIDTH <= x - 200 || l >= x + 200);
            assert_eq!(t + HEADER_Y, y);
        }
    }
    assert!(vision::locate(&RgbaImage::new(30, 200)).is_none());
    assert!(vision::locate(&RgbaImage::new(1920, 1080)).is_none());
}

#[test]
#[ignore = "Windows, local game samples and Expedition guide frames"]
fn replay_islands() {
    let fixtures = PathBuf::from(std::env::var_os("RUNE_FIXTURES").unwrap());
    let root = PathBuf::from(std::env::var_os("RUNE_QA").unwrap()).join("island-hud");
    let _apt = Apartment::init().unwrap();
    let mut ocr = None;
    let mut canvas = draw::Canvas::islands().unwrap();
    let mut sheet = RgbaImage::from_pixel(
        (2 * (WIDTH + 8)) as u32,
        (4 * (HEIGHT + 8)) as u32,
        image::Rgba([8, 12, 17, 255]),
    );
    for (i, group) in ISLANDS.chunks(3).enumerate() {
        canvas.paint_islands(&group.iter().map(Some).collect());
        canvas.composite(
            &mut sheet,
            4 + (i as i32 % 2) * (WIDTH + 8),
            4 + (i as i32 / 2) * (HEIGHT + 8),
        );
    }
    sheet.save(root.join("check-all-20.png")).unwrap();
    let scenes: &[(&str, &[usize])] = &[
        ("QUCy2w", &[7, 2, 19]),
        ("wO7cyj", &[2, 19, 15]),
        ("2741d1fa-0260-4588-be45-c953b0366adf", &[7, 14, 5]),
        ("cd592e9f-4da8-45cd-ab16-76951042a3d7", &[3, 15, 9]),
        ("ship06.png", &[9]),
        ("ship07.png", &[9]),
        ("ship08.png", &[7, 1, 4]),
        ("ship09.png", &[7, 1, 4]),
        ("ship13.png", &[4, 13, 11]),
        ("ship15.png", &[14, 1, 4]),
        ("ship18.png", &[7, 1, 4]),
        ("more17.png", &[4, 0, 10]),
        ("more07.png", &[17, 14]),
        ("more15.png", &[17, 11]),
        ("west15.png", &[4, 11, 7]),
        ("west54.png", &[4, 7, 11]),
        ("west56.png", &[11, 4, 1]),
    ];
    let mut errors = vec![];
    for &(file, want) in scenes {
        let path = if file.ends_with(".png") {
            root.join(file)
        } else {
            fixtures.join(format!("codex-clipboard-{file}.png"))
        };
        let mut im = image::open(path).unwrap().into_rgba8();
        let probe = if im.width() >= 1900 {
            vision::world(&imageops::crop_imm(&im, 668, 58, 575, 24).to_image())
        } else {
            true
        };
        let frame = imageops::crop_imm(&im, 0, 88, im.width(), im.height() - 88).to_image();
        let Some((x, local_y, p)) = vision::locate(&frame) else {
            println!("miss {file}");
            errors.push(file);
            continue;
        };
        let y = local_y + 88;
        let rows = p.identify(&mut ocr, 0);
        let ids: Vec<_> = rows
            .iter()
            .map(|v| {
                v.and_then(|i| ISLANDS.iter().position(|s| s.clue == i.clue))
                    .unwrap_or(99)
            })
            .collect();
        println!("{file} {x},{y} world={probe} results={ids:?}");
        if ids != want || !probe {
            errors.push(file);
        }
        let crop = imageops::crop_imm(&im, (x - 120) as u32, (y - 12) as u32, 240, 148).to_image();
        assert!(vision::panel(&crop, 120, 12).unwrap().same(&p));
        if file == "QUCy2w" {
            assert_eq!(
                rows.iter().flatten().map(|i| i.clue).collect::<Vec<_>>(),
                [
                    "Nothin' to drink...",
                    "Origin of the fall...",
                    "Almost paradise."
                ]
            );
            let (l, t) = position(x, y);
            for (dy, center) in ROW_Y.iter().zip([197, 236, 278]) {
                assert!((t + HEADER_Y + dy - center).abs() <= 1);
            }
            // The screenshot includes a previous build's HUD. Show the original
            // parchment with a fresh render in a separate test canvas.
            let mut preview =
                RgbaImage::from_pixel((l + WIDTH + 12) as u32, 420, image::Rgba([10, 15, 23, 255]));
            imageops::overlay(
                &mut preview,
                &imageops::crop_imm(&im, 0, 0, 462, 420).to_image(),
                0,
                0,
            );
            canvas.paint_islands(&rows);
            canvas.composite(&mut preview, l, t);
            preview.save(root.join("preview-QUCy2w.png")).unwrap();
            for dx in -1..=1 {
                for dy in -2..=2 {
                    let mut shifted = crop.clone();
                    for j in 32i32..146 {
                        for i in 12i32..228 {
                            shifted.put_pixel(
                                i as u32,
                                j as u32,
                                *crop.get_pixel((i - dx) as u32, (j - dy) as u32),
                            );
                        }
                    }
                    let panel = vision::panel(&shifted, 120, 12).unwrap();
                    let read = panel.identify(&mut ocr, 0);
                    assert_eq!(read.len(), 3);
                    for (i, &id) in want.iter().enumerate() {
                        assert_eq!(read[i].unwrap().clue, ISLANDS[id].clue, "offset {dx} {dy}");
                    }
                }
            }
        }
        if file == "wO7cyj" {
            // Unreadable middle clue must not shift the next island or reuse
            // the recommendation from the previous hover.
            let mut changed = crop.clone();
            for j in 76..103 {
                for i in 14..226 {
                    changed.put_pixel(i, j, image::Rgba([15, 15, 15, 255]));
                }
            }
            let noisy = vision::panel(&changed, 120, 12).unwrap();
            assert!(!noisy.same(&p));
            let partial = noisy.identify(&mut ocr, 0);
            assert_eq!(partial.len(), 3);
            assert_eq!(partial[0].unwrap().name, "Obscure Island");
            assert!(partial[1].is_none());
            assert_eq!(partial[2].unwrap().name, "Sprawling Jungle");
            for retry in 1..=2 {
                assert!(noisy.identify(&mut ocr, retry)[1].is_none());
            }
            assert_eq!(verdict(&partial), ("Звір написи", '?'));
            canvas.paint_islands(&partial);
        }
        if matches!(
            file,
            "wO7cyj" | "ship13.png" | "more17.png" | "more07.png" | "ship06.png"
        ) {
            canvas.paint_islands(&rows);
            let (l, t) = position(x, y);
            canvas.composite(&mut im, l, t);
            im.save(root.join(format!("preview-{file}.png"))).unwrap();
        }
    }
    for file in [
        "f83bda96-83a7-43a2-989b-5bf0f7083e76",
        "388312d4-8d02-4640-a74e-2e78cf00bc10",
        "3fa7df23-9c55-4a61-a44b-5ef217b9d48f",
        "JBygRa",
    ] {
        let path = fixtures.join(format!("codex-clipboard-{file}.png"));
        if let Ok(im) = image::open(path) {
            assert!(vision::locate(&im.into_rgba8()).is_none());
        }
    }
    assert!(errors.is_empty(), "missed {errors:?}");
}

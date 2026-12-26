use super::*;

#[test]
fn items_panel_shows_verified_omen_route_and_manual_levels() {
    let now = Utc::now().timestamp();
    let item = "Omen of Whittling";
    let mut page = ExchangeUi {
        league: "Items QA".into(),
        attempt: Some(arb::current_hour(now)),
        item_mode: true,
        revision: arb::f7::revision(),
        ..Default::default()
    };
    page.query.amount = 3;
    page.query.manual_only = true;
    page.items.detail = Some(item);
    page.editor.rows = [
        (DIV, item, 3, 1),
        (item, "Chaos Orb", 1, 300),
        ("Chaos Orb", DIV, 25, 1),
    ]
    .into_iter()
    .map(|(from, to, give, want)| Manual {
        from,
        to,
        give,
        want,
        stock: if to == DIV { 12 } else { want },
        time: now,
    })
    .collect();
    let ctx = egui::Context::default();
    install_crisp_fonts(&ctx);
    apply_obsidian_theme(&ctx);
    let mut frame = egui::FullOutput::default();
    for _ in 0..4 {
        frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1200., 890.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| page.show(ui, "Items QA"));
            },
        );
    }
    let labels = frame
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    for needle in [
        "Ринки предметів",
        "Omens",
        "Купівля предмета",
        "Продаж предмета",
        "Прибуток  +9 Divine",
        "I Want  300 Chaos Orb",
        "Ручні рівні",
    ] {
        assert!(labels.contains(needle), "missing {needle} in {labels}");
    }
    assert!(page.calculating.is_none());
    if let Some(path) = std::env::var_os("ITEM_PANEL_PREVIEW") {
        preview(&ctx, frame, path);
    }
}

#[test]
fn cycle_panel_displays_unconverted_leftovers_and_fees_at_two_sizes() {
    for width in [1200., 1740.] {
        let ctx = egui::Context::default();
        install_crisp_fonts(&ctx);
        apply_obsidian_theme(&ctx);
        let now = Utc::now().timestamp();
        let mut page = ExchangeUi {
            league: "Тестові рівні".into(),
            attempt: Some(arb::current_hour(now)),
            ..Default::default()
        };
        page.query.manual_only = true;
        page.editor.rows = [(DIV, EX, 1, 351), (EX, ANNUL, 300, 3), (ANNUL, DIV, 3, 1)]
            .into_iter()
            .map(|(from, to, give, want)| Manual {
                from,
                to,
                give,
                want,
                stock: want,
                time: now,
            })
            .collect();
        page.results = Some(arb::analyse(
            &page.book,
            &page.query,
            &page.editor.rows,
            now,
        ));
        page.last = Some((page.query.clone(), page.editor.rows.clone(), false));
        page.expiry = now + arb::MANUAL_TTL;
        let mut output = egui::FullOutput::default();
        for _ in 0..3 {
            output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(width, 890.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| page.show(ui, "Тестові рівні"));
                },
            );
        }
        assert!(page.calculating.is_none() && page.loading.is_none());
        let mut labels = vec![];
        for shape in &output.shapes {
            if let egui::Shape::Text(text) = &shape.shape {
                assert!(
                    text.pos.x + text.galley.size().x <= width + 1.,
                    "{} crosses the panel",
                    text.galley.text()
                );
                labels.push(text.galley.text());
            }
        }
        let text = labels.join("\n");
        for expected in [
            "Арбітраж",
            "45 920 gold",
            "Прибуток  0 Divine",
            "51 Ex",
            "I Have  300 Exalted Orb",
            "I Want  3 Orb of Annulment",
            "Close Order",
        ] {
            assert!(text.contains(expected), "missing {expected} in {text}");
        }
        if width == 1200. {
            if let Some(png) = std::env::var_os("ARBITRAGE_PREVIEW") {
                preview(&ctx, output, png);
            }
        }
    }
}

// Optional headless review of the actual egui output. This fixture uses only
// the font atlas, so the test does not need a GPU, a window or a game client.
fn preview(ctx: &egui::Context, output: egui::FullOutput, png: std::ffi::OsString) {
    use egui::epaint::Primitive;
    let tex = ctx.fonts(|f| f.image());
    let bitmap = tex.srgba_pixels(None).collect::<Vec<_>>();
    let mut img = image::RgbImage::new(1200, 890);
    for item in ctx.tessellate(output.shapes, output.pixels_per_point) {
        let Primitive::Mesh(mesh) = item.primitive else {
            continue;
        };
        for tri in mesh.indices.chunks_exact(3) {
            let v = [0, 1, 2].map(|i| mesh.vertices[tri[i] as usize]);
            let bounds = egui::Rect::from_points(&v.map(|v| v.pos)).intersect(item.clip_rect);
            let cross = |x: Vec2, y: Vec2| x.x * y.y - x.y * y.x;
            let [a, b, c] = v.map(|v| v.pos);
            let det = cross(b - a, c - a);
            if det.abs() < 0.00001 {
                continue;
            }
            for y in bounds.top() as u32..(bounds.bottom().ceil() as u32).min(img.height()) {
                for x in bounds.left() as u32..(bounds.right().ceil() as u32).min(img.width()) {
                    let p = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                    let u = cross(b - p, c - p) / det;
                    let t = cross(c - p, a - p) / det;
                    let w = 1. - u - t;
                    if u.min(t).min(w) < -0.00001 {
                        continue;
                    }
                    let uv = v[0].uv.to_vec2() * u + v[1].uv.to_vec2() * t + v[2].uv.to_vec2() * w;
                    let [tx, ty] = [uv.x, uv.y].map(|a| a.max(0.));
                    let j = (ty * tex.size[1] as f32) as usize * tex.size[0]
                        + (tx * tex.size[0] as f32) as usize;
                    let alpha = bitmap[j.min(bitmap.len() - 1)].a() as f32 / 255.;
                    let color = |k: usize| {
                        alpha
                            * (v[0].color[k] as f32 * u
                                + v[1].color[k] as f32 * t
                                + v[2].color[k] as f32 * w)
                    };
                    let pixel = img.get_pixel_mut(x, y);
                    for k in 0..3 {
                        pixel[k] = (color(k) + pixel[k] as f32 * (1. - color(3) / 255.)) as u8;
                    }
                }
            }
        }
    }
    img.save(png).unwrap();
}

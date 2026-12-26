use super::*;

#[test]
fn ranking() {
    assert_eq!(
        ["Opulent", "Power", "Bond", "Death", "Rebirth", "Adaptive"].map(rank),
        [4, 3, 2, 2, 1, 0]
    );
    assert_eq!(recipe(&[(2, "Rebirth"), (4, "Death")]).unwrap().rank, 2);
    assert!(recipe(&[]).is_none());
    let list = vec![vec![(2, "Bond")], vec![(2, "Death")], vec![(2, "Bond")]];
    assert!(summary(&list).unwrap().title.contains("Bond / Death"));
    assert!(summary(&vec![vec![], vec![]]).is_none());
    let slot = |name: Option<&'static str>, marked| Slot {
        marked,
        empty: name.is_none(),
        name,
    };
    let mut b = Bar {
        x: 300,
        y: 200,
        slots: vec![slot(Some("Opulent"), false), slot(None, true)],
    };
    let a = b.advice().unwrap();
    assert!(a.note.contains("лише тут") && a.rank == 0 && a.title.contains("вибір"));
    b.slots.push(slot(Some("Power"), true));
    assert_eq!(b.advice().unwrap().rank, 3);
    assert_eq!(layout(&[b]).len(), 1);
}

#[test]
fn no_hints_on_empty_frames() {
    for (w, h) in [(0, 0), (9, 9), (1920, 930)] {
        let im = RgbaImage::new(w, h);
        assert!(vision::read(&im).is_empty());
        assert!(!vision::counter(&im));
        assert!(identify(&im, 30, 30, false).is_none());
    }
}

#[test]
#[ignore = "Windows QA, local guide frames in RUNE_QA/expedition-helper"]
fn replay_guide() {
    let dir = PathBuf::from(std::env::var_os("RUNE_QA").unwrap()).join("expedition-helper");
    let mut results = Vec::new();
    for id in 1..=92 {
        let mut im = image::open(dir.join(format!("f{id:03}.png")))
            .unwrap()
            .into_rgba8();
        let active = vision::counter(&imageops::crop_imm(&im, 1269, 923, 47, 28).to_image());
        let bars = vision::read(&imageops::crop_imm(&im, 0, 0, 1920, 930).to_image());
        let rs = rows(&im);
        if id == 6 || id == 43 {
            assert!(!rs.is_empty());
        }
        if !rs.is_empty() {
            println!("paper {id} {:?}", choices(&im, &rs));
            if id == 6 || id == 43 {
                let labels = choices(&im, &rs);
                if id == 6 {
                    assert_eq!(labels[1], [(5, "Bond")]);
                } else {
                    assert_eq!(labels[2], [(4, "Death"), (5, "Tidal")]);
                }
            }
        }
        let hints = layout(&bars);
        let mut log = String::new();
        for b in &bars {
            log.push_str(&format!(" [{} {}] ", b.x, b.y));
            for s in &b.slots {
                if s.marked {
                    log.push('*');
                }
                log.push_str(s.name.unwrap_or(if s.empty { "-" } else { "?" }));
                log.push(' ');
            }
        }
        println!("guide {id} {active} {log}");
        if [11, 32, 48, 51, 55, 64, 65].contains(&id) {
            for (x, y, a) in &hints {
                let mut c = draw::Canvas::expedition().unwrap();
                c.hint(a, tier(a.rank));
                c.composite(&mut im, *x, *y);
            }
            im.save(dir.join(format!("preview-{id}.png"))).unwrap();
        }
        results.push((active, bars));
    }
    for (id, count, slot, name) in [
        (10, 5, 5, "Bond"),
        (32, 5, 5, "Bond"),
        (51, 9, 6, "Power"),
        (55, 4, 4, "Opulent"),
        (64, 6, 4, "Death"),
        (11, 5, 2, "Rebirth"),
    ] {
        let (active, bars) = &results[id - 1];
        assert!(active, "counter {id}");
        let b = bars
            .iter()
            .find(|b| b.slots.len() == count)
            .unwrap_or_else(|| panic!("no {count}-slot bar on {id}"));
        let s = &b.slots[slot - 1];
        assert_eq!(s.name, Some(name));
        assert_eq!(s.marked, matches!(name, "Bond" | "Death"));
    }
    assert_eq!(results[50].1.len(), 3);
    assert!(results[89].1.is_empty());
    assert_eq!(
        results[63]
            .1
            .iter()
            .find(|b| b.slots.len() == 6)
            .unwrap()
            .slots
            .iter()
            .filter(|s| s.marked)
            .count(),
        2
    );
}
#[test]
#[ignore = "Local screenshots"]
fn replay_choices() {
    let dir = PathBuf::from(std::env::var_os("RUNE_FIXTURES").unwrap());
    for name in [
        "ZwBHgE",
        "ZFaJwt",
        "74cf05f8-68c7-43cd-9dec-8b506563f981",
        "JBygRa",
    ] {
        let im = image::open(dir.join(format!("codex-clipboard-{name}.png")))
            .unwrap()
            .into_rgba8();
        let rs = rows(&im);
        let list = choices(&im, &rs);
        if name.starts_with("74cf") {
            // Uncrowned Opulent should be recognisable without being recommended.
            assert_eq!(identify(&im, 195, 217, true), Some("Opulent"));
            assert_eq!(list[1], [(3, "Adaptive")]);
        }
        println!("{name} {list:?}");
        if name == "JBygRa" {
            assert_eq!(list.len(), 9);
            for (row, name) in list.iter().zip([
                "Prismatic",
                "Celestial",
                "Prismatic",
                "Prismatic",
                "Celestial",
                "Celestial",
                "Prismatic",
                "Celestial",
                "Prismatic",
            ]) {
                assert_eq!(row, &[(2, name)]);
            }
        }
    }
}

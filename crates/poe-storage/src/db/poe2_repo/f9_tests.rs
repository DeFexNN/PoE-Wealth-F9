use super::*;
const NAMES: [&str; 4] = ["Currency", "items", "maps", "Gear"];
fn item(name: &str, quantity: u32) -> Poe2VirtualItem {
    Poe2VirtualItem {
        id: 0,
        tab_id: String::new(),
        league: "A".into(),
        sub_tab: String::new(),
        name: name.into(),
        category: "Currency".into(),
        quantity,
        icon: String::new(),
        confidence: 0.95,
    }
}

#[test]
fn f9_maps_names_and_commits_once() {
    let db = WealthDb::open_in_memory().unwrap();
    for name in ["items", "maps", "Currency"] {
        db.create_poe2_tab("A", name, "Normal 12x12").unwrap();
    }
    let input = [
        (
            vec![item("Exalted Orb", 20), item("Exalted Orb", 12)],
            false,
        ),
        (vec![item("Vaal Orb", 2), item("Rune", 1)], true),
        (vec![item("Verisium", 276)], true),
        (vec![], true),
    ];
    assert!(db.apply_f9_batch("A", "001", &NAMES, &input).unwrap());
    let tabs = db.load_poe2_tabs("A").unwrap();
    assert_eq!(tabs.len(), 4);
    assert_eq!(tabs[3].name, "Gear");
    assert!(tabs.iter().all(|t| t.last_scanned_at.is_some()));
    let rows = db.load_poe2_items("A").unwrap();
    assert!(rows
        .iter()
        .any(|r| r.tab_id == tabs[2].id && r.name == "Exalted Orb" && r.quantity == 32));
    assert!(!db.apply_f9_batch("A", "001", &NAMES, &input).unwrap());
    assert_eq!(db.load_poe2_items("A").unwrap().len(), 4);
    assert!(db.load_poe2_tabs("B").unwrap().is_empty());
    let delta = [
        (vec![item("Divine Orb", 1)], false),
        (vec![item("Vaal Orb", 3)], true),
        (vec![], false),
        (vec![], true),
    ];
    assert!(db.apply_f9_batch("A", "002", &NAMES, &delta).unwrap());
    assert!(!db.apply_f9_batch("A", "001", &NAMES, &input).unwrap());
    let rows = db.load_poe2_items("A").unwrap();
    assert!(rows.iter().all(|r| r.name != "Exalted Orb"));
    assert!(rows.iter().any(|r| r.name == "Verisium"));
    assert!(rows.iter().any(|r| r.name == "Rune"));
    assert!(rows.iter().any(|r| r.name == "Vaal Orb" && r.quantity == 3));
    assert_eq!(db.load_poe2_tabs("A").unwrap().len(), 4);
}

#[test]
fn quotes_only_update_active_snapshot() {
    let db = WealthDb::open_in_memory().unwrap();
    let prev = db
        .insert_poe2_snapshot("A", 10., 300., "screenshot", &[])
        .unwrap();
    let current = db
        .insert_poe2_snapshot("A", 12., 300., "screenshot", &[])
        .unwrap();
    db.update_f9_snapshot("A", current, 30., &[]).unwrap();
    db.update_f9_snapshot("A", current, 37., &[]).unwrap();
    db.update_f9_snapshot("A", prev, 999., &[]).unwrap();
    let hist = db.load_poe2_snapshots("A").unwrap();
    assert_eq!(hist.len(), 2);
    let now = hist.iter().find(|s| s.id == current).unwrap();
    assert_eq!(now.total_exalted, 37.);
    assert_eq!(now.delta_exalted, 27.);
    assert_eq!(
        hist.iter().find(|s| s.id == prev).unwrap().total_exalted,
        10.
    );
}

#[test]
fn f9_rolls_back_ambiguous_destinations() {
    let db = WealthDb::open_in_memory().unwrap();
    for name in ["Gear", "gear"] {
        db.create_poe2_tab("A", name, "Normal 12x12").unwrap();
    }
    assert!(db
        .apply_f9_batch("A", "001", &NAMES, &Default::default())
        .is_err());
    assert_eq!(db.load_poe2_tabs("A").unwrap().len(), 2);
}

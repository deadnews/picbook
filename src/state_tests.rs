use super::*;

fn position(page: usize, share: f32) -> Position {
    Position {
        page,
        share,
        pages: None,
    }
}

#[test]
fn save_then_load() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("state/positions.tsv");

    assert_eq!(load::<Position>(&file, "/a.cbz"), None);
    save(&file, "/a.cbz", &position(3, 1.5)).unwrap();
    save(&file, "/with\ttab", &position(1, 0.)).unwrap();
    save(&file, "/a.cbz", &position(7, 0.)).unwrap();

    assert_eq!(load(&file, "/a.cbz"), Some(position(7, 0.)));
    assert_eq!(load(&file, "/with\ttab"), Some(position(1, 0.)));
    assert_eq!(fs::read_to_string(&file).unwrap().lines().count(), 2);
}

#[test]
fn position_round_trips_with_and_without_a_page_count() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("positions.tsv");
    let counted = Position {
        pages: Some(245),
        ..position(96, 0.25)
    };
    fs::write(&file, "3 0.5\t/old\n").unwrap();
    save(&file, "/new", &counted).unwrap();

    assert_eq!(load(&file, "/old"), Some(position(3, 0.5)));
    assert_eq!(load(&file, "/new"), Some(counted));
}

#[test]
fn entries_come_most_recently_saved_first_undecoded_ones_included() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("positions.tsv");
    assert!(entries::<Position>(&file).is_empty());

    fs::write(&file, "unreadable\t/old\n").unwrap();
    for key in ["/a", "/b", "/a"] {
        save(&file, key, &position(0, 0.)).unwrap();
    }
    let entries: Vec<(String, Option<Position>)> = entries(&file)
        .into_iter()
        .map(|entry| (entry.key, entry.record))
        .collect();
    assert_eq!(
        entries,
        [
            ("/a".into(), Some(position(0, 0.))),
            ("/b".into(), Some(position(0, 0.))),
            ("/old".into(), None),
        ]
    );
}

#[test]
fn window_size_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.tsv");
    let size = WindowSize {
        maximized: true,
        width: 1382.5,
        height: 1440.,
    };
    save(&file, window_key(true), &size).unwrap();
    assert_eq!(load(&file, window_key(true)), Some(size));
    assert_eq!(load::<WindowSize>(&file, window_key(false)), None);
}

#[test]
fn switch_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.tsv");
    save(&file, GAP_KEY, &false).unwrap();
    assert_eq!(load(&file, GAP_KEY), Some(false));
    save(&file, GAP_KEY, &true).unwrap();
    assert_eq!(load(&file, GAP_KEY), Some(true));
}

#[test]
fn save_drops_oldest_beyond_capacity() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("positions.tsv");
    let lines: Vec<String> = (0..CAPACITY).map(|i| format!("0 0\t/old/{i}")).collect();
    fs::write(&file, lines.join("\n")).unwrap();

    save(&file, "/new", &position(1, 0.)).unwrap();

    assert_eq!(load::<Position>(&file, "/old/0"), None);
    assert!(load::<Position>(&file, "/old/1").is_some());
    assert!(load::<Position>(&file, "/new").is_some());
}

#[test]
fn malformed_lines_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("positions.tsv");
    fs::write(&file, "garbage\n2 0\t/a\n").unwrap();
    assert_eq!(load(&file, "/a"), Some(position(2, 0.)));

    save(&file, "/b", &position(0, 0.)).unwrap();
    assert!(!fs::read_to_string(&file).unwrap().contains("garbage"));
}

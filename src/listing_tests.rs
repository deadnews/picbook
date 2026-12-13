use std::fs;
use std::path::MAIN_SEPARATOR;

use tempfile::TempDir;

use super::*;

/// Creates empty files; a trailing `/` creates a folder.
fn tree(paths: &[&str]) -> TempDir {
    let root = tempfile::tempdir().unwrap();
    for p in paths {
        let path = root.path().join(p);
        if p.ends_with('/') {
            fs::create_dir_all(&path).unwrap();
        } else {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"").unwrap();
        }
    }
    root
}

fn walked(root: &TempDir) -> Vec<String> {
    walk(root.path())
        .iter()
        .map(|p| {
            p.strip_prefix(root.path())
                .unwrap()
                .to_string_lossy()
                .replace(MAIN_SEPARATOR, "/")
        })
        .collect()
}

fn sorted(mut names: Vec<&str>) -> Vec<&str> {
    names.sort_by(|a, b| natural_cmp(a, b));
    names
}

#[test]
fn natural_order_ignores_case_and_compares_other_characters_by_code_point() {
    assert_eq!(
        sorted(vec!["Zeta", "alpha", "_x", "[x]"]),
        ["[x]", "_x", "alpha", "Zeta"]
    );
    assert_eq!(sorted(vec!["Éte 10", "éte 2"]), ["éte 2", "Éte 10"]);
}

#[test]
fn natural_order_compares_numbers_by_value() {
    assert_eq!(
        sorted(vec!["ch 10", "Ch 3", "ch 2", "ch 02a"]),
        ["ch 2", "ch 02a", "Ch 3", "ch 10"]
    );
}

#[test]
fn natural_order_breaks_ties_by_the_plain_name() {
    assert_eq!(natural_cmp("B", "b"), Ordering::Less);
    assert_eq!(natural_cmp("b", "B"), Ordering::Greater);
    assert_eq!(natural_cmp("007", "7"), Ordering::Less);
}

#[test]
fn walk_sorts_naturally_files_before_folders() {
    let root = tree(&[
        "b/1.png",
        "10.png",
        "2.JPG",
        "a/x/3.png",
        "a/4.png",
        "empty/",
    ]);
    assert_eq!(
        walked(&root),
        ["2.JPG", "10.png", "a/4.png", "a/x/3.png", "b/1.png"]
    );
}

#[test]
fn walk_skips_non_images_gifs_and_dotfiles() {
    let root = tree(&[
        "notes.txt",
        "anim.gif",
        ".hidden.png",
        ".cache/1.png",
        "1.jxl",
    ]);
    assert_eq!(walked(&root), ["1.jxl"]);
}

#[cfg(unix)]
#[test]
fn walk_survives_symlink_loops() {
    let root = tree(&["a/1.png"]);
    std::os::unix::fs::symlink(root.path(), root.path().join("a/loop")).unwrap();
    assert_eq!(walked(&root), ["a/1.png"]);
}

#[test]
fn archives_and_folders_list_the_folder_in_natural_order() {
    let root = tree(&[
        "10.cbz",
        "2.zip",
        "a.png",
        ".hidden.cbz",
        "dir.cbz/",
        "sub/1.cbz",
    ]);
    let names =
        |paths: Vec<PathBuf>| -> Vec<String> { paths.iter().map(|p| file_name(p)).collect() };
    assert_eq!(names(archives(root.path())), ["2.zip", "10.cbz"]);
    assert_eq!(names(folders(root.path())), ["dir.cbz", "sub"]);
}

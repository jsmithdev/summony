use super::*;

#[test]
fn external_paths_are_decoded_and_restricted_to_roots() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("files");
    fs::create_dir_all(&root).unwrap();
    let matching = root.join("a file.txt");
    fs::write(&matching, "x").unwrap();
    let outside = dir.path().join("outside.txt");
    fs::write(&outside, "x").unwrap();
    let output = format!(
        "file://{}\nfile://{}\n",
        matching.to_string_lossy().replace(' ', "%20"),
        outside.display()
    );

    let paths = parse_external_paths(SearchKind::Recoll, output.as_bytes(), &[root], &[]);
    assert_eq!(paths, vec![matching]);
}

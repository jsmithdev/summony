//! `.desktop` parsing tests.

use std::path::Path;

use super::*;

#[test]
fn parses_desktop_file() {
    let path = Path::new("/usr/share/applications/test-editor.desktop");
    let entry = parse_desktop(path, SAMPLE).unwrap();
    assert_eq!(entry.id, "test-editor");
    assert_eq!(entry.name, "Test Editor");
    assert_eq!(entry.generic.as_deref(), Some("Text editor"));
    assert_eq!(entry.comment.as_deref(), Some("Edit text files"));
    assert_eq!(entry.keywords, vec!["text", "editor", "writing"]);
    assert_eq!(entry.categories, vec!["Utility", "TextEditor"]);
    assert_eq!(entry.icon.as_deref(), Some("test-editor"));
    assert_eq!(entry.exec.as_deref(), Some("test-editor %f"));
}

#[test]
fn non_application_and_nodisplay_are_skipped() {
    let path = Path::new("/usr/share/applications/x.desktop");
    assert!(parse_desktop(path, "[Desktop Entry]\nType=Link\nName=Link\n").is_none());
    assert!(
        parse_desktop(
            path,
            "[Desktop Entry]\nType=Application\nName=Hidden\nNoDisplay=true\n"
        )
        .is_none()
    );
    assert!(parse_desktop(path, "[Desktop Entry]\nName=NoType\n").is_some());
}

#[test]
fn missing_name_falls_back_to_file_stem() {
    let path = Path::new("/usr/share/applications/fallback.desktop");
    let entry = parse_desktop(path, "[Desktop Entry]\nType=Application\n").unwrap();
    assert_eq!(entry.name, "fallback");
}

#[test]
fn exec_field_codes_are_stripped() {
    assert_eq!(strip_field_codes("app %f"), "app ");
    assert_eq!(strip_field_codes("app --url %U"), "app --url ");
    assert_eq!(strip_field_codes("app 50%"), "app 50%");
}

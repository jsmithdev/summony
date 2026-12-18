//! Desktop-file `Actions=` parsing tests.

use std::path::Path;

use super::*;

/// Mirrors the real chromium.desktop: actions in `[Desktop Action
/// <id>]` sections with plain keys (plus localized variants, which
/// must be ignored).
pub(super) const SAMPLE_WITH_ACTIONS: &str = "\
[Desktop Entry]
Type=Application
Name=Chromium
Icon=chromium
Exec=chromium
Actions=new-window;new-private-window;

[Desktop Action new-window]
Name=New Window
Name[de]=Neues Fenster
Exec=chromium

[Desktop Action new-private-window]
Name=New Incognito Window
Exec=chromium --incognito
";

#[test]
fn parses_desktop_actions() {
    let path = Path::new("/usr/share/applications/chromium.desktop");
    let entry = parse_desktop(path, SAMPLE_WITH_ACTIONS).unwrap();
    assert_eq!(
        entry.actions,
        vec![
            AppAction {
                id: "new-window".into(),
                name: "New Window".into(),
                exec: Some("chromium".into()),
            },
            AppAction {
                id: "new-private-window".into(),
                name: "New Incognito Window".into(),
                exec: Some("chromium --incognito".into()),
            },
        ]
    );
    // The base keys are unaffected by the action sections.
    assert_eq!(entry.name, "Chromium");
    assert_eq!(entry.exec.as_deref(), Some("chromium"));
}

#[test]
fn suffixed_action_keys_are_parsed() {
    // The alternate spec form: `Name[act]`/`Exec[act]` keys in the
    // main section.
    let path = Path::new("/usr/share/applications/x.desktop");
    let entry = parse_desktop(
        path,
        "[Desktop Entry]\nType=Application\nName=X\nExec=x\nActions=a;\nName[a]=Do A\nExec[a]=x --a\n",
    )
    .unwrap();
    assert_eq!(
        entry.actions,
        vec![AppAction {
            id: "a".into(),
            name: "Do A".into(),
            exec: Some("x --a".into()),
        }]
    );
}

#[test]
fn action_without_name_falls_back_to_id() {
    let path = Path::new("/usr/share/applications/x.desktop");
    let entry = parse_desktop(
        path,
        "[Desktop Entry]\nType=Application\nName=X\nActions=plain;\n",
    )
    .unwrap();
    assert_eq!(
        entry.actions,
        vec![AppAction {
            id: "plain".into(),
            name: "plain".into(),
            exec: None,
        }]
    );
}

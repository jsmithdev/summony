//! Index-building tests.

use super::*;

#[test]
fn user_dir_wins_over_system_dir() {
    let dir = tempfile::tempdir().unwrap();
    let user_dir = dir.path().join("user");
    let system_dir = dir.path().join("system");
    std::fs::create_dir_all(&user_dir).unwrap();
    std::fs::create_dir_all(&system_dir).unwrap();
    std::fs::write(
        user_dir.join("app.desktop"),
        "[Desktop Entry]\nType=Application\nName=User App\n",
    )
    .unwrap();
    std::fs::write(
        system_dir.join("app.desktop"),
        "[Desktop Entry]\nType=Application\nName=System App\n",
    )
    .unwrap();
    let index = build_index(&[user_dir.clone(), system_dir]);
    assert_eq!(index.len(), 1);
    assert_eq!(index[0].name, "User App");
}

use super::*;
use std::path::PathBuf;

#[test]
fn search_tool_selection_uses_priority_order() {
    let tool = choose_search_tool(|name| {
        matches!(name, "locate" | "plocate" | "tracker3")
            .then(|| PathBuf::from(format!("/bin/{name}")))
    })
    .unwrap();
    assert_eq!(tool.binary, PathBuf::from("/bin/plocate"));
    assert_eq!(tool.kind, SearchKind::Locate);
}

#[test]
fn baloo_control_binaries_are_not_search_backends() {
    let tool = choose_search_tool(|name| {
        matches!(name, "balooctl6" | "balooctl" | "recollq")
            .then(|| PathBuf::from(format!("/bin/{name}")))
    })
    .unwrap();
    assert_eq!(tool.binary, PathBuf::from("/bin/recollq"));
    assert_eq!(tool.kind, SearchKind::Recoll);
}

#[test]
fn baloo_search_cli_is_preferred_over_tracker() {
    let tool = choose_search_tool(|name| {
        matches!(name, "baloosearch6" | "tracker3").then(|| PathBuf::from(format!("/bin/{name}")))
    })
    .unwrap();
    assert_eq!(tool.binary, PathBuf::from("/bin/baloosearch6"));
    assert_eq!(tool.kind, SearchKind::Baloo);
    assert_eq!(tool.args("report"), ["--limit", "250", "report"]);
}

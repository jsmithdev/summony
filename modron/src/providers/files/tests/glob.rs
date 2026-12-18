use super::*;

#[test]
fn glob_matching() {
    assert!(glob_match("target", "target"));
    assert!(!glob_match("target", "target2"));
    assert!(glob_match("*.log", "a.log"));
    assert!(!glob_match("*.log", "a.txt"));
    assert!(glob_match("temp?", "temp1"));
    assert!(!glob_match("temp?", "temp12"));
    assert!(glob_match("a*c", "abc"));
    assert!(glob_match("a*c", "ac"));
    assert!(!glob_match("a*c", "ab"));
    assert!(glob_match("*", "anything"));
}

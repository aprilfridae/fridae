use super::*;

#[test]
fn nothing_of_it_is_started_or_fetched_where_it_does_not_belong() {
    assert!(!has() && !on() && state()["has"] == false);
    start_up();
    assert!(state()["doing"] == "" && why_not().contains("not running"));
}

#[test]
fn it_hears_of_no_key_that_fridae_was_started_with() {
    let mut c = Command::new("x");
    clean(&mut c);
    let given: Vec<String> = c.get_envs().filter(|(_, v)| v.is_some()).map(|(k, _)| k.to_string_lossy().into_owned()).collect();
    assert!(given.iter().any(|k| k == "PATH"));
    for k in given { assert!(!["KEY", "TOKEN", "SECRET", "PASS"].iter().any(|w| k.to_uppercase().contains(w)) && !k.starts_with("CARGO") && !k.starts_with("FRIDAE"), "{k}"); }
}

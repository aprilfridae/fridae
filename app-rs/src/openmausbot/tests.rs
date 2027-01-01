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
#[cfg(unix)]
#[test]
fn the_engines_opencode_is_signed_in_as_fridaes_and_holds_no_key() {
    let mut env = Command::new("x");
    env.env("XDG_DATA_HOME", "/u/it's here/data").env("OPENCODE_CONFIG_DIR", "/u/c").env("OPENCODE_PASSWORD", "sekrit").env_remove("XDG_CONFIG_DIRS");
    let s = wrapper(Path::new("/u/my bin/opencode"), &env);
    assert!(s.starts_with("#!/bin/sh\n") && s.ends_with("exec '/u/my bin/opencode' \"$@\"\n"), "{s}");
    assert!(s.contains("export XDG_DATA_HOME='/u/it'\\''s here/data'\n"), "{s}");
    assert!(!s.contains("sekrit") && !s.contains("CONFIG_DIR") && !s.contains("XDG_CONFIG_DIRS"), "{s}");
}
#[test]
fn a_bot_is_told_to_manage_and_what_its_computer_is_for() {
    let (all, with, without) = (include_str!("../text/openmausbot.txt"), include_str!("../text/openmausbot_computer.txt"), include_str!("../text/openmausbot_no_computer.txt"));
    assert!(all.starts_with("You are a project manager.") && all.contains("do it yourself") && all.contains("manager_start"));
    assert!(with.contains("select_computer") && with.contains("Cloudflare") && !without.contains("select_computer"));
}

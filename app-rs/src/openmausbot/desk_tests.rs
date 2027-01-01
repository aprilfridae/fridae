use super::*;

#[test]
fn a_bots_container_is_found_by_the_name_the_engine_gives_it() {
    assert_eq!(container("b68a58b8-01c7-480a-801d-789da1102e5a"), "openmausbot-computer-3501427e7bdbf38a");
}
#[test]
fn pictures_are_cut_where_they_end_and_the_newest_counts() {
    let one = |b: u8| [&[0xff, 0xd8, b][..], &[0xff, 0x00, 7], &[0xff, 0xd9]].concat();
    let mut buf = [one(1), one(2), vec![0xff, 0xd8, 3]].concat();
    assert_eq!(cut_pictures(&mut buf), Some(one(2)));
    assert_eq!(buf, [0xff, 0xd8, 3]);
    assert_eq!(cut_pictures(&mut buf), None);
    buf.extend([0xff, 0xd9]);
    assert_eq!(cut_pictures(&mut buf), Some(vec![0xff, 0xd8, 3, 0xff, 0xd9]));
}
#[test]
fn the_screens_size_is_read_from_what_it_says() {
    assert_eq!(size_in("Screen 0: minimum 32 x 32, current 1280 x 900, maximum 32768 x 32768\n"), Some((1280, 900)));
    for no in ["", "current", "current 0 x 900", "current a x b"] { assert_eq!(size_in(no), None, "{no:?}"); }
}
#[test]
fn nothing_a_caller_sent_reaches_the_mouse_program_as_it_is() {
    let go = |e: Value| lines(&e, (1280, 900));
    assert_eq!(go(json!({"t": "text", "s": "a; $(x)\n"})).unwrap(), "key U0061\nkey U003B\nkey U0020\nkey U0024\nkey U0028\nkey U0078\nkey U0029\nkey Return\n");
    assert_eq!(go(json!({"t": "key", "k": "ctrl+l"})).unwrap(), "key Control_L+U006C\n");
    assert_eq!(go(json!({"t": "down", "x": -5, "y": 9000, "b": 3})).unwrap(), "move 0 899\ndown 3\n");
    assert_eq!(go(json!({"t": "down", "x": 1, "y": 2, "b": 9})).unwrap(), "move 1 2\ndown 1\n");
    assert_eq!(go(json!({"t": "wheel", "x": 1, "y": 2, "dx": 0, "dy": -99})).unwrap(), "move 1 2\nclick 4 10\n");
    for bad in ["", "ctrl+", "exec rm", "a\nexec", "F13", "Return\nexec x"] { assert!(go(json!({"t": "key", "k": bad})).is_none(), "{bad:?}"); }
    for bad in [json!({}), json!({"t": "move"}), json!({"t": "text", "s": "a".repeat(9000)}), json!({"t": "down", "x": "1", "y": 1})] { assert!(go(bad.clone()).is_none(), "{bad}"); }
}
#[test]
fn a_chat_that_is_no_bot_has_no_computer() {
    assert_eq!(api_get("nobody", "v", true)["has"], false);
    assert_eq!(api_frame("nobody", "v", 0)["ok"], false);
    for action in ["start", "stop", "take", "give", "input", "else"] { assert_eq!(api_post(&json!({"chat": "nobody", "viewer": "v", "action": action}))["ok"], false, "{action}"); }
}
#[test]
fn one_that_goes_off_lets_go_of_everything_and_its_next_picture_counts_from_the_start() {
    let d = of("a-bot-of-this-test");
    { let mut p = lock(&d.picture.0); (p.n, p.asked, p.on) = (7, Some(Instant::now()), true); }
    *lock(&d.person) = Some(Person { viewer: "v".into(), lease: "l".into(), last: Instant::now(), told: Instant::now() });
    d.on.set(true);
    assert_eq!(d.state("v")["by"], "you");
    assert_eq!(d.state("w")["by"], "other");
    d.on.set(false);
    d.went_off();
    assert_eq!(d.state("v")["by"], "");
    assert!(lock(&d.person).is_none() && lock(&d.picture.0).n == 0);
    assert!(d.picture(0, secs(5)).is_none(), "nobody waits for a screen that is off");
}

//! Tools such as Python tell a changed source by its size and the second it
//! was written in. Two saves tried one after the other never share one.
mod common;
use common::Fixture;
use serial_test::serial;
use std::collections::HashSet;

#[test]
#[serial]
fn no_two_saves_are_written_in_the_same_second() {
    let f = Fixture::new(&[("file", "0")]);
    unsafe { std::env::set_var("XDG_CACHE_HOME", f.temp.path().join("cache")) };
    let command = ["sh", "-c", "stat -c %Y file; exit 1"].map(str::to_owned);
    f.owner().set_check(Some(command.to_vec())).unwrap();
    let mut seconds = HashSet::new();
    for n in 1..=12 {
        let check = f.owner().check_saved(true, true).unwrap().unwrap();
        assert!(
            seconds.insert(check.output.clone()),
            "save {n}: {}",
            check.output
        );
        f.write("file", &(n % 10).to_string());
        Fixture::save(&f.root, "same size");
    }
}

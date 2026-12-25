use ntv_core::data_location::{default_data_root, home_directory};
use serial_test::serial;
use std::{env, path::PathBuf};

#[test]
#[serial]
fn linux_directory_resolution_preserves_existing_conventions() {
    let names = ["NTV_DATA_DIR", "XDG_DATA_HOME", "HOME"];
    let previous = names.map(env::var_os);
    unsafe {
        env::set_var("HOME", "/home/ntv-fixture");
        env::remove_var("NTV_DATA_DIR");
        env::remove_var("XDG_DATA_HOME");
    }
    assert_eq!(
        default_data_root().unwrap(),
        PathBuf::from("/home/ntv-fixture/.local/share/ntv")
    );
    unsafe {
        env::set_var("XDG_DATA_HOME", "/var/ntv-fixture");
    }
    assert_eq!(
        default_data_root().unwrap(),
        PathBuf::from("/var/ntv-fixture/ntv")
    );
    unsafe {
        env::set_var("XDG_DATA_HOME", "relative");
    }
    assert_eq!(
        default_data_root().unwrap(),
        PathBuf::from("/home/ntv-fixture/.local/share/ntv")
    );
    unsafe {
        env::set_var("NTV_DATA_DIR", "relative-explicit");
    }
    assert_eq!(
        default_data_root().unwrap(),
        PathBuf::from("relative-explicit")
    );
    unsafe {
        env::set_var("NTV_DATA_DIR", "");
    }
    assert_eq!(default_data_root().unwrap(), PathBuf::new());
    unsafe {
        env::remove_var("NTV_DATA_DIR");
        env::set_var("HOME", "");
        env::remove_var("XDG_DATA_HOME");
    }
    let account = home_directory().unwrap();
    assert!(account.is_absolute());
    assert_eq!(
        default_data_root().unwrap(),
        account.join(".local/share/ntv")
    );
    for (name, value) in names.into_iter().zip(previous) {
        unsafe {
            match value {
                Some(v) => env::set_var(name, v),
                None => env::remove_var(name),
            }
        }
    }
}

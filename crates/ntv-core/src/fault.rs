#[cfg(debug_assertions)]
use crate::Error;
use crate::Result;

/// Fault injection is compiled out of release builds.
pub(crate) fn point(name: &str) -> Result<()> {
    #[cfg(debug_assertions)]
    {
        rendezvous(name)?;
        if std::env::var("NTV_TEST_DISK_FULL_AT").ok().as_deref() == Some(name) {
            return Err(std::io::Error::from_raw_os_error(libc::ENOSPC).into());
        }
        if std::env::var("NTV_TEST_FAILPOINT").ok().as_deref() == Some(name) {
            return Err(Error::RecoveryPending);
        }
        if std::env::var("NTV_TEST_PAUSE_AT").ok().as_deref() == Some(name) {
            static MATCHES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let occurrence = MATCHES.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            let selected = std::env::var("NTV_TEST_PAUSE_OCCURRENCE")
                .ok()
                .and_then(|n| n.parse::<usize>().ok())
                .unwrap_or(1);
            if occurrence != selected {
                return Ok(());
            }
            if let Some(path) = std::env::var_os("NTV_TEST_READY_FILE") {
                std::fs::write(path, name)?;
            }
            loop {
                if std::env::var_os("NTV_TEST_RESUME_FILE")
                    .is_some_and(|p| std::path::Path::new(&p).exists())
                {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
    }
    let _ = name;
    Ok(())
}

/// Holds each thread reaching `NTV_TEST_RENDEZVOUS_AT` until
/// `NTV_TEST_RENDEZVOUS_COUNT` threads have (counted per
/// `NTV_TEST_RENDEZVOUS_ID`), so parallel workers provably overlap there.
/// Waiting longer than 10 s fails the point.
#[cfg(debug_assertions)]
fn rendezvous(name: &str) -> Result<()> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static ARRIVED: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
    if std::env::var("NTV_TEST_RENDEZVOUS_AT").ok().as_deref() != Some(name) {
        return Ok(());
    }
    let needed = std::env::var("NTV_TEST_RENDEZVOUS_COUNT")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(1);
    let key = std::env::var("NTV_TEST_RENDEZVOUS_ID").unwrap_or_default();
    let count = |add: usize| -> Result<usize> {
        let mut arrived = ARRIVED.lock().map_err(|_| Error::Unavailable)?;
        let n = arrived
            .get_or_insert_with(HashMap::new)
            .entry(key.clone())
            .or_default();
        *n += add;
        Ok(*n)
    };
    count(1)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while count(0)? < needed {
        if std::time::Instant::now() > deadline {
            return Err(Error::Message(format!(
                "test rendezvous at {name} timed out"
            )));
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    Ok(())
}

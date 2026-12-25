use super::*;
use serde::Serialize;

#[derive(Serialize)]
pub struct ReadinessCheck {
    pub check: &'static str,
    pub code: &'static str,
    pub exit: u8,
    pub next_action: String,
}

#[derive(Serialize)]
pub struct Readiness {
    pub scope: &'static str,
    pub store_format: u32,
    pub checks: Vec<ReadinessCheck>,
    pub limits: &'static str,
}

impl Readiness {
    fn check(&mut self, check: &'static str, code: &'static str, exit: u8, next: &str) {
        self.checks.push(ReadinessCheck {
            check,
            code,
            exit,
            next_action: next.into(),
        });
    }
}

/// Deliberately separate from Context::discover: no recovery, scan, receipt,
/// registry update or materialization. Keep the lock alive through disclosure.
pub fn doctor(from: &Path) -> Result<(Readiness, crate::store::StoreLock)> {
    let from = fs::canonicalize(from)?;
    let root = from
        .ancestors()
        .find(|p| fs::symlink_metadata(p.join(".ntv")).is_ok())
        .ok_or(Error::NotStarted)?;
    let bytes = crate::fsutil::read_regular_no_follow(root, Path::new(".ntv"))
        .map_err(|_| Error::InvalidLocator)?;
    let locator: Locator = serde_json::from_slice(&bytes).map_err(|_| Error::InvalidLocator)?;
    if locator.format != FORMAT_VERSION {
        return Err(Error::InvalidLocator);
    }
    let registry = read_registry().map_err(|_| Error::InvalidLocator)?;
    let refused = || data_directory::explain(root, Error::InvalidLocator);
    let path = registry
        .projects
        .get(&locator.project_id)
        .ok_or_else(refused)?;
    if locator.store_path.as_ref().is_some_and(|p| p != path) {
        return Err(refused());
    }
    let store = Store::new(path.clone());
    store
        .verify_permissions()
        .map_err(|_| Error::InvalidLocator)?;
    let guard = store.lock().map_err(|_| Error::InvalidLocator)?;
    let project = store.project()?;
    let view = store
        .view(locator.view_id)
        .map_err(|_| Error::InvalidLocator)?;
    let owner = view.kind == ViewKind::Owner && view.principal == project.owner;
    if project.id != locator.project_id
        || view.project_id != project.id
        || fs::canonicalize(&view.root).map_err(|_| Error::InvalidLocator)? != root
        || (view.kind == ViewKind::Owner) != owner
        || owner != locator.store_path.is_some()
        || crate::fsutil::read_regular_no_follow(root, Path::new(".ntv"))
            .map_err(|_| Error::InvalidLocator)?
            != bytes
    {
        return Err(Error::InvalidLocator);
    }
    store.check_view_access(view.id, Some("doctor"))?;
    let mut report = Readiness {
        scope: if owner {
            "owner_store"
        } else {
            "assigned_view"
        },
        store_format: project.format,
        checks: Vec::new(),
        limits: "Read-only metadata checks; no content verification or filesystem scan. Work directories do not check other directories for interrupted operations. Pause writers during materialization.",
    };
    // Global activity is owner-only. An interrupted apply may explain a locator
    // version mismatch; do not diagnose that as user-editable locator damage.
    if owner && store.root.join("transaction.json").try_exists()? {
        report.check("recovery", "RECOVERY_PENDING", 5,
            "an operation was interrupted; in the owner directory run ntv admin resume (it names any files in the way; --keep-edits keeps them as they are)");
        return Ok((report, guard));
    }
    if locator.view_version != view.version {
        report.check(
            "binding",
            "STALE_STATE",
            4,
            "ask the owner to check this directory with ntv doctor; use the registered directory and never edit .ntv",
        );
        return Ok((report, guard));
    }
    if owner {
        crate::data_location::real_path(&data_root()?)?;
    }
    report.check(
        "binding",
        "READY",
        0,
        "this directory matches its saved history",
    );
    if !crate::model::writable_format(project.format) {
        report.check("compatibility", "UPGRADE_REQUIRED", 1,
            "owner: check a native backup (ntv admin backup check), then run ntv admin upgrade; older history stays readable");
    } else if project.format < crate::model::STORE_FORMAT_VERSION {
        report.check(
            "compatibility",
            "READY",
            0,
            "this program supports the history format; the owner may run ntv admin upgrade to save file permissions and only changed folders (older NTV versions cannot read upgraded history)",
        );
    } else {
        report.check(
            "compatibility",
            "READY",
            0,
            "this program supports the history format",
        );
    }
    report.check(
        "authorization",
        "READY",
        0,
        "looking is allowed here; each command still checks its own permission",
    );
    if !owner {
        let task = store.session(view.work_name.as_deref().ok_or(Error::InvalidLocator)?)?;
        let policy = store.policy()?;
        let mut stale =
            task.policy_revision != Some(*policy.revisions.get(&task.principal).unwrap_or(&0));
        stale |= store.require_refreshed_history(&task).is_err();
        if project.format >= 3 {
            let execution = store.active_execution(&view)?;
            stale |= task
                .authorization
                .as_ref()
                .is_some_and(|a| execution.task_revision != a.revision);
        }
        if stale {
            report.check("projection", "REFRESH_REQUIRED", 4,
                "ask the owner to update this work (ntv work refresh) or replace its access; keep unsaved files");
        } else {
            report.check(
                "projection",
                "READY",
                0,
                "agent permissions match this work directory",
            );
        }
    } else {
        // Only owners can enumerate pending handoffs across assignments.
        for path in crate::verify_links::json_files(&store.root.join("sessions"))? {
            let task: Session = serde_json::from_slice(&fs::read(path)?)?;
            if task
                .authorization
                .as_ref()
                .is_some_and(|a| a.pending_handoff.is_some())
            {
                report.check(
                    "handoff",
                    "RECOVERY_PENDING",
                    5,
                    &format!(
                        "decide the access replacement: ntv work handoff inspect {}, or cancel it",
                        task.name
                    ),
                );
            }
        }
        report.check(
            "verification",
            "NOT_RUN",
            0,
            "run ntv admin verify to re-read all saved history",
        );
    }
    Ok((report, guard))
}

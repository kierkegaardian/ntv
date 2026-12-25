//! Explicit-registry owner overview. Never discovers or recovers project contents.
use super::projects_binding::{HeldStore, caller, registry};
use super::projects_guard::{ProjectsGuard, TOTAL_LIMIT};
use super::*;

#[derive(Debug, serde::Serialize)]
pub struct ProjectDirectory {
    pub directory: PathBuf,
    pub code: &'static str,
    pub next_action: &'static str,
}
#[derive(Debug, serde::Serialize)]
pub struct ProjectSavedState {
    pub state: u64,
    pub time: String,
    pub intent: String,
}
#[derive(Debug, serde::Serialize)]
pub struct ProjectOverview {
    pub name: String,
    pub owner_directories: Vec<ProjectDirectory>,
    pub saved: Option<ProjectSavedState>,
    pub store: PathBuf,
    pub store_format: u32,
    pub compatibility: &'static str,
    pub compatibility_next_action: &'static str,
    pub code: &'static str,
    pub next_action: &'static str,
}
#[derive(Debug, serde::Serialize)]
pub struct ProjectsReport {
    pub overview_version: u32,
    pub data_directories: Vec<PathBuf>,
    pub projects: Vec<ProjectOverview>,
    pub limits: &'static str,
}

pub fn projects(
    from: &Path,
    data_directories: &[PathBuf],
) -> Result<(ProjectsReport, ProjectsGuard)> {
    if data_directories.len() > 16 {
        return Err(Error::Message("select at most 16 data directories".into()));
    }
    // Validate caller-supplied spelling before authorization, without probing it.
    let selected = data_directories
        .iter()
        .map(|p| super::adopt_preview::target_path(from, p))
        .collect::<Result<BTreeSet<_>>>()?;
    let configured = super::adopt_preview::target_path(from, &data_root()?)?;
    let mut budget = TOTAL_LIMIT;
    let caller = caller(from, &configured, &mut budget)?;
    let selected = if selected.is_empty() {
        BTreeSet::from([configured])
    } else {
        selected
    };
    let mut guard = ProjectsGuard {
        caller,
        registries: Vec::new(),
        stores: Vec::new(),
    };
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    let mut attempts = 0usize;
    let mut directories = 0usize;
    for selection in &selected {
        // Opaque omissions have no names, counts, variable warnings or exit codes.
        let Ok((watch, registry)) = registry(selection, &mut budget) else {
            continue;
        };
        for (id, path) in registry.projects {
            if attempts >= 1024 || guard.stores.len() >= 64 || directories >= 128 || budget == 0 {
                break;
            }
            attempts += 1;
            if !path.is_absolute() || bundle_validation::validate_input_path(&path).is_err() {
                continue;
            }
            let Ok(directory) = crate::setup_paths::SafeDir::open(&path, false) else {
                continue;
            };
            let Ok(identity) = directory.identity() else {
                continue;
            };
            if seen.contains(&(identity, id)) {
                continue;
            }
            let Ok(mut held) = HeldStore::open(&path, id, guard.caller.store(), &mut budget) else {
                continue;
            };
            if let Ok(row) =
                super::projects_metadata::inspect(&mut held, &mut budget, 128 - directories)
            {
                directories += held.bindings.len();
                seen.insert((identity, id));
                rows.push(row);
                guard.stores.push(held);
            }
        }
        guard.registries.push(watch);
    }
    rows.sort_by(|a, b| (&a.name, &a.store).cmp(&(&b.name, &b.store)));
    guard.revalidate()?;
    Ok((
        ProjectsReport {
            overview_version: 1,
            data_directories: selected.into_iter().collect(),
            projects: rows,
            limits: "Selected registries only; entries without a verified owner binding, unavailable entries and entries beyond inspection limits are omitted without counts. Empty output does not establish that no projects exist. Metadata readiness only: no working-file scan, content verification, archive access, backup freshness check or recovery. Not one consistent moment across projects. Limits: 16 data directories, 1024 attempted stores, 64 displayed stores, 128 displayed owner directories, 128 directories/store, 4 MiB/registry, 1 MiB/metadata file, 64 MiB total initial reads. No live activation or adoption-pilot credit.",
        },
        guard,
    ))
}

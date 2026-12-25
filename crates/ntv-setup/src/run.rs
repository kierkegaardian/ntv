use crate::{args::Args, install::Installation, output, package::Package, preflight, request};
use fs2::FileExt;
use ntv_core::{Error, Result, setup_paths::SafeDir};
use serde_json::{Value, json};

pub fn execute(args: &Args, phase: &mut String, installation: &mut Option<Value>) -> Result<Value> {
    let exe = std::env::current_exe()?;
    let package = Package::load(exe.parent().ok_or(Error::InvalidLocator)?)?;
    let selected = args
        .activate
        .clone()
        .unwrap_or_else(|| crate::package::sha(package.binary()));
    let input = preflight::inputs(args, selected.clone(), package.identity.clone())?;
    // Process-local environment is set before any worker threads are started.
    unsafe {
        std::env::set_var("NTV_DATA_DIR", &input.data_dir);
    }
    let project_guard = input
        .project
        .as_ref()
        .map(|p| SafeDir::open(p, false))
        .transpose()?;
    let id = args.request_id.unwrap_or(request::identity(&input)?);
    let checked = preflight::check(&input, package.bytes())?;
    if let Some(project) = &input.project {
        ntv_core::start_recovery_check(project, Some(id), input.store.as_deref())?;
    }
    preflight::installation(&input.prefix)?;
    if args.check {
        if let Some(id) = &args.activate {
            let installed = Installation {
                releases: SafeDir::open(&input.prefix.join("share/ntv/releases"), false)?,
                bin: SafeDir::open(&input.prefix.join("bin"), false)?,
            };
            installed.verify(id, false)?;
        }
        return Ok(
            json!({"schema_version":1,"phase":"checked","outcome":"completed","project_readiness":if checked.is_some(){"preflight_passed"}else{"not_requested"},"inputs":input}),
        );
    }
    let installed = Installation::open(&input.prefix)?;
    let lock = installed.releases.open_file("install.lock", true, true)?;
    lock.lock_exclusive()?;
    preflight::check(&input, package.bytes())?;
    installed.previous()?;
    let records = SafeDir::open(&input.prefix.join("share/ntv/setup"), true)?;
    records.require_owned()?;
    let mut record = request::load(&records, input.clone(), id)?;
    *phase = record.phase.clone();
    *installation = record.installation.clone();
    if record.phase == "complete" {
        if args.activate.is_none() {
            installed.verify_package(&package)?;
        }
        installed.verify(&selected, true)?;
        if installed.previous()?.1.as_deref() != Some(&selected) {
            return Err(Error::Message("a different retained release is active; use a new explicit request to select this release".into()));
        }
    } else {
        if args.activate.is_none() {
            installed.prepare(&package)?;
        } else {
            installed.verify(&selected, true)?;
        }
        *phase = "prepared".into();
        record.phase = phase.clone();
        request::save(&records, &record)?;
        *phase = "activating".into();
        let result = installed.activate(&selected, installation)?;
        *installation = Some(result.clone());
        record.installation = Some(result);
        record.phase = "installed".into();
        *phase = record.phase.clone();
        request::save(&records, &record)?;
        if let Some(project) = &input.project {
            // The native initializer owns capture, policy and exact-request recovery.
            if record.initialize {
                let result = ntv_core::start_bound(
                    project,
                    input.store.as_deref(),
                    Some(id),
                    Some(&input.exclusions),
                    input.project_identity,
                )?;
                record.binding = Some(preflight::binding(project)?);
                record.phase = "initialized".into();
                *phase = record.phase.clone();
                request::save(&records, &record)?;
                let context = ntv_core::Context::discover(project)?;
                if !context.is_owner() || context.store.root != result.store {
                    return Err(Error::InvalidLocator);
                }
                context.verify()?;
            }
            if let Some(dir) = &project_guard {
                dir.revalidate()?;
            }
            ntv_core::start_check(project, input.store.as_deref(), Some(&input.exclusions))?;
            if Some(preflight::binding(project)?) != record.binding {
                return Err(Error::InvalidLocator);
            }
        }
        if let Some(dir) = &project_guard {
            dir.revalidate()?;
        }
        record.phase = "complete".into();
        *phase = record.phase.clone();
        request::save(&records, &record)?;
    }
    if let Some(dir) = &project_guard {
        dir.revalidate()?;
    }
    let bin = input.prefix.join("bin");
    let on_path =
        std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|v| v == bin));
    let shell = std::env::var("SHELL").unwrap_or_default();
    let instruction = if shell.ends_with("/fish") {
        format!(
            "For this fish session: set -gx PATH {} $PATH",
            output::shell(&bin.to_string_lossy())
        )
    } else if shell.ends_with("/bash") || shell.ends_with("/zsh") || shell.ends_with("/sh") {
        format!(
            "For this shell session: export PATH={}:\"$PATH\"",
            output::shell(&bin.to_string_lossy())
        )
    } else {
        format!(
            "Use {} directly, or add {} to PATH using your shell's syntax.",
            bin.join("ntv").display(),
            bin.display()
        )
    };
    Ok(
        json!({"schema_version":1,"phase":"complete","outcome":"completed","request_id":id,"installation":record.installation,
        "project_readiness":if input.project.is_some(){"ready"}else{"not_requested"},"store":record.binding.as_ref().map(|b|&b["store"]),
        "exclusions":input.exclusions,"data_dir":input.data_dir,"next_command":output::next(&input),
        "path_instruction":if on_path{None}else{Some(instruction)},"package_identity":input.package,"receipt":records.path.join(format!("{id}.json"))}),
    )
}

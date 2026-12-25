use crate::args::Inputs;
use serde_json::{Value, json};

pub fn shell(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn next(input: &Inputs) -> String {
    format!(
        "NTV_DATA_DIR={} {} save \"describe what works\"",
        shell(&input.data_dir.to_string_lossy()),
        shell(&input.prefix.join("bin/ntv").to_string_lossy())
    )
}

pub fn print(json_mode: bool, value: Value) {
    if json_mode {
        println!("{value}");
        return;
    }
    if value["outcome"] == "failed" {
        eprintln!(
            "Setup stopped: {}",
            value["error"]["message"]
                .as_str()
                .unwrap_or("unknown error")
        );
        if value["installation"]["activation_state"] == "attempted" {
            eprintln!(
                "Release activation was attempted; its final state needs checking. Retry the same setup command to recover."
            );
        } else if value["installation"].is_object() {
            eprintln!(
                "NTV is installed; project setup is incomplete. Existing files and history are retained."
            );
        }
        eprintln!("Retry the original setup command with the same package and inputs.");
        return;
    }
    if value["phase"] == "checked" {
        println!("Preflight passed. No files were changed; candidate execution was not checked.");
        return;
    }
    println!(
        "Installed NTV {}.",
        value["installation"]["release_version"]
            .as_str()
            .unwrap_or("release")
    );
    if value["project_readiness"] == "ready" {
        println!(
            "Project ready. Protected history: {}",
            value["store"].as_str().unwrap_or("recorded location")
        );
        if value["exclusions"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
        {
            println!("Excluded from capture: {}", value["exclusions"]);
        }
        println!(
            "Next, from your project directory:\n{}",
            value["next_command"].as_str().unwrap_or("ntv status")
        );
    }
    if let Some(path) = value["path_instruction"].as_str() {
        println!("{path}");
    }
}

pub fn failure(
    error: &ntv_core::Error,
    phase: &str,
    installation: Option<Value>,
    retry: Value,
) -> Value {
    let code = match error {
        ntv_core::Error::RequestMismatch => "REQUEST_MISMATCH",
        ntv_core::Error::UpgradeRequired => "UPGRADE_REQUIRED",
        ntv_core::Error::RecoveryPending => "RECOVERY_PENDING",
        ntv_core::Error::OwnerOnly => "OWNER_ONLY",
        ntv_core::Error::InvalidLocator => "INVALID_BINDING",
        ntv_core::Error::StaleView => "TARGET_CHANGED",
        ntv_core::Error::Integrity(_) => "PACKAGE_INTEGRITY",
        _ => "SETUP_REFUSED",
    };
    json!({"schema_version":1,"outcome":"failed","phase":phase,"installation":installation,
        "project_readiness":"not_ready","error":{"code":code,"message":error.to_string()},"retry":retry})
}

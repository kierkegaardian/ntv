mod args;
mod inspect;
mod install;
mod link_swap;
mod output;
mod package;
mod preflight;
mod request;
mod run;
use clap::Parser;
use serde_json::json;

fn main() -> std::process::ExitCode {
    unsafe {
        libc::umask(0o077);
    }
    let raw: Vec<_> = std::env::args_os().collect();
    if raw.len() == 2 && raw[1] == "--build-info" {
        println!(
            "{}",
            json!({"release_version":env!("CARGO_PKG_VERSION"),
            "source_blake3":env!("NTV_SOURCE_DIGEST"), "source_sha256":env!("NTV_SOURCE_SHA256"),
            "target":env!("NTV_BUILD_TARGET"), "profile":env!("NTV_BUILD_PROFILE"),
            "compiler":env!("NTV_COMPILER"), "development_fault_hooks":ntv_core::DEVELOPMENT_FAULT_HOOKS})
        );
        return std::process::ExitCode::SUCCESS;
    }
    let json_mode = raw.iter().any(|v| v == "--json");
    let args = match args::Args::try_parse_from(&raw) {
        Ok(a) => a,
        Err(e) => {
            let success = matches!(
                e.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            );
            if json_mode {
                println!(
                    "{}",
                    json!({"schema_version":1,"phase":"arguments","outcome":if success{"completed"}else{"failed"},"help":if success{Some(e.to_string())}else{None},"error":if success{serde_json::Value::Null}else{json!({"code":"INVALID_ARGUMENTS","message":e.to_string()})}})
                );
            } else {
                let _ = e.print();
            }
            return std::process::ExitCode::from(if success { 0 } else { 2 });
        }
    };
    let mut phase = "preflight".to_string();
    let mut installation = None;
    let retry = json!({"cwd":std::env::current_dir().ok(),"arguments":raw.iter().map(|v|v.to_string_lossy()).collect::<Vec<_>>()});
    match run::execute(&args, &mut phase, &mut installation) {
        Ok(value) => {
            output::print(args.json, value);
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            output::print(args.json, output::failure(&e, &phase, installation, retry));
            std::process::ExitCode::FAILURE
        }
    }
}

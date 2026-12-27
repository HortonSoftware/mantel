use std::process::ExitCode;

fn main() -> ExitCode {
    match mantel_workspaces::module::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

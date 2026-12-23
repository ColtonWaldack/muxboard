mod daemon;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("daemon") => match daemon::run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("muxboard daemon: {err}");
                ExitCode::FAILURE
            }
        },
        _ => {
            println!("muxboard {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
    }
}

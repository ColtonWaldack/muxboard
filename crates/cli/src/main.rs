mod args;
mod commands;
mod daemon;
mod hooks;

use args::{Command, HELP};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Before the argument parser, which would answer a mistake with exit code 2. From a hook,
    // that code tells the agent to stop what it is doing.
    if args.first().is_some_and(|first| first == "hook") {
        std::panic::set_hook(Box::new(|_| {}));
        let _ = std::panic::catch_unwind(|| hooks::run(&args[1..]));
        return ExitCode::SUCCESS;
    }
    let command = match args::parse(&args) {
        Ok(command) => command,
        Err(why) => {
            if args.is_empty() {
                eprint!("{HELP}");
            } else {
                eprintln!("muxboard: {why}\nFor what there is, see: muxboard --help");
            }
            return ExitCode::from(2);
        }
    };
    match run(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("muxboard: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Notify { pane, kind, text } => commands::notify(pane, kind, text),
        Command::SetStatus { pane, key, text } => commands::set_status(pane, key, text),
        Command::ClearStatus { pane, key } => commands::clear_status(pane, key),
        Command::Split { pane, dir, command } => commands::split(pane, dir, command),
        Command::NewTab { workspace, name, command } => commands::new_tab(workspace, name, command),
        Command::RenameTab { pane, name } => commands::rename_tab(pane, name),
        Command::Send { pane, text, enter } => commands::send(pane, text, enter),
        Command::List { json } => commands::list(json),
        Command::InstallHooks { agent, dry_run } => hooks::install(agent, dry_run),
        Command::UninstallHooks { agent } => hooks::uninstall(agent),
        Command::ShowHooks { agent } => hooks::show(agent),
        Command::Stop => commands::stop(),
        Command::Daemon => daemon::run().map_err(|err| err.to_string()),
        Command::Help => {
            print!("{HELP}");
            Ok(())
        }
        Command::Version => {
            println!("muxboard {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
    }
}

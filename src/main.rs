#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod actions;
mod adb;
mod apk;
mod avd;
mod bootstrap;
mod cli;
mod engine;
mod fileassoc;
mod focus;
#[cfg(feature = "gui")]
mod gui;
mod install;
mod manifest;
mod paths;
mod report;
mod settings;
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
mod update;
mod util;

#[cfg(feature = "gui")]
use std::path::PathBuf;
use std::process::ExitCode;

use cli::Command;
use paths::Paths;
use report::{logging, Event, Reporter};

fn main() -> ExitCode {
    let paths = Paths::discover();
    logging::init(paths.log_file());

    let command = match cli::parse_args(std::env::args_os()) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("tinyxdroid: {err}\n\n{}", cli::HELP);
            return ExitCode::from(2);
        }
    };

    // Build release di Windows memakai subsystem GUI (tanpa console). Untuk
    // mode CLI, "tempel" ke console parent supaya output tetap terlihat.
    if !matches!(command, Command::Gui { .. }) {
        attach_parent_console();
    }

    match command {
        Command::Help => {
            println!("{}", cli::HELP);
            ExitCode::SUCCESS
        }
        Command::Version => {
            println!("TinyXDroid {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Command::Status => {
            println!("{}", actions::status_summary(&paths));
            ExitCode::SUCCESS
        }
        Command::Register => {
            actions::register_association(&paths, &cli_reporter());
            ExitCode::SUCCESS
        }
        Command::Setup => finish(actions::setup_all(&paths, &cli_reporter())),
        Command::Run { apk } => finish(actions::open_apk(&paths, &apk, &cli_reporter())),
        Command::Uninstall => {
            #[cfg(feature = "gui")]
            {
                match gui::run_uninstaller(paths) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(err) => {
                        logging::write(&format!("FATAL: {err:#}"));
                        eprintln!("TinyXDroid failed to open the uninstaller window: {err:#}");
                        ExitCode::from(1)
                    }
                }
            }
            #[cfg(not(feature = "gui"))]
            {
                eprintln!("The uninstaller requires a desktop build with the GUI feature.");
                ExitCode::from(1)
            }
        }
        Command::Gui { apk } => {
            #[cfg(feature = "gui")]
            {
                let current = std::env::current_exe().ok();
                let installed = current
                    .as_deref()
                    .map(install::is_install_path)
                    .unwrap_or(false);
                let result = if installed {
                    gui::run(paths, apk)
                } else {
                    let source = current.unwrap_or_else(|| {
                        PathBuf::from(if cfg!(windows) {
                            "tinyxdroid.exe"
                        } else {
                            "tinyxdroid"
                        })
                    });
                    gui::run_installer(source, apk)
                };
                match result {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(err) => {
                        logging::write(&format!("FATAL: {err:#}"));
                        eprintln!("TinyXDroid failed to open the window: {err:#}");
                        ExitCode::from(1)
                    }
                }
            }
            #[cfg(not(feature = "gui"))]
            {
                let _ = apk;
                eprintln!(
                    "This build was compiled without the GUI feature. Use: tinyxdroid run <file.apk>"
                );
                ExitCode::from(1)
            }
        }
    }
}

fn cli_reporter() -> Reporter {
    Reporter::new(|ev| match ev {
        Event::Log(line) => eprintln!("[tinyxdroid] {line}"),
        Event::Progress(Some(p)) if p.total > 0 && p.done == 0 => {
            eprintln!("[tinyxdroid] {} ...", p.label);
        }
        _ => {}
    })
}

fn finish(result: anyhow::Result<String>) -> ExitCode {
    match result {
        Ok(msg) => {
            eprintln!("[tinyxdroid] {msg}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            let msg = format!("{err:#}");
            logging::write(&format!("ERROR: {msg}"));
            eprintln!("[tinyxdroid] ERROR: {msg}");
            ExitCode::from(1)
        }
    }
}

#[cfg(windows)]
fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

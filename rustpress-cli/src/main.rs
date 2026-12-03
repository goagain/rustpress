use clap::{Parser, Subcommand};
use colored::Colorize;
use std::env;

mod commands;

#[derive(Parser)]
#[command(name = "cargo-rustpress")]
#[command(about = "CLI tool for Rustpress CMS")]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Plugin management commands
    Plugin(commands::plugin::PluginArgs),
    /// Theme management commands
    Theme(commands::theme::ThemeArgs),
}

fn main() {
    if let Err(e) = run() {
        // The alternate format includes the causes
        eprintln!("{} {:#}", "Error:".red().bold(), e);
        std::process::exit(1);
    }
}
fn run() -> anyhow::Result<()> {
    // 1. get all arguments
    let mut args: Vec<String> = env::args().collect();

    // remove the first argument if it is "rustpress"
    if args.len() > 1 && args[1] == "rustpress" {
        args.remove(1);
    }

    // 2. parse arguments
    let cli = Cli::parse_from(args);

    // 3. route dispatch
    match cli.command {
        Commands::Plugin(plugin_args) => {
            commands::plugin::handle_plugin_command(&plugin_args)?;
        }
        Commands::Theme(theme_args) => commands::theme::handle_theme_command(&theme_args)?,
    }

    Ok(())
}

use clap::{Parser, Subcommand};
use sentinel_core_types::{ContextKind, FocusContext};

#[derive(Parser)]
#[command(name = "sentinelctl", about = "SentinelPal local control utility")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Watch,
    DumpContext,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Watch => println!("Watch requested"),
        Command::DumpContext => {
            let context = FocusContext {
                app_name: "platform-integration-pending".into(),
                window_title: "platform-integration-pending".into(),
                window_rect: None,
                selection_rect: None,
                selected_text: None,
                kind: ContextKind::GeneralDesktop,
            };
            println!("{}", serde_json::to_string_pretty(&context)?);
        }
    }
    Ok(())
}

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
    Preflight { context: String },
    Digest,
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
        Command::Preflight { context } => {
            let report = tokio_runtime()?.block_on(sentinel_preflight::run(&context))?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Command::Digest => {
            let memory = sentinel_incident_memory::IncidentMemory::open_default()?;
            print!("{}", memory.shift_digest()?);
        }
    }
    Ok(())
}

fn tokio_runtime() -> anyhow::Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Runtime::new()?)
}

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use arm_rs::config::ArmConfig;
use arm_rs::drive::{scan_drives, DriveInfo};
use arm_rs::ripper::{build_raw_rip_plan, RipService};
use arm_rs::server;
use arm_rs::store::Store;

#[derive(Debug, Parser)]
#[command(
    name = "arm-rs",
    version,
    about = "Experimental Rust runtime for Automatic Ripping Machine"
)]
struct Cli {
    /// Read the existing ARM YAML configuration file.
    #[arg(long, global = true, env = "ARM_CONFIG_FILE")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Run the experimental read-only HTTP API and dashboard.
    Serve,
    /// Enumerate /dev/srN drives and inspect their kernel tray state.
    Scan,
    /// Inspect one optical drive.
    Inspect {
        #[arg(long, default_value = "/dev/sr0")]
        device: String,
    },
    /// Print a safe raw-rip plan, or execute it with both explicit safety gates.
    Rip {
        #[arg(long, default_value = "/dev/sr0")]
        device: String,
        /// Execute the raw extraction. Also requires ARM_RS_ENABLE_RIPPING=true.
        #[arg(long)]
        execute: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    init_tracing();
    let cli = Cli::parse();
    let config = ArmConfig::load(cli.config)?;

    match cli.command.unwrap_or(Commands::Serve) {
        Commands::Serve => {
            let store = Store::connect(&config.dbfile).await?;
            server::serve(config, store).await?;
        }
        Commands::Scan => {
            print_json(&scan_drives()?)?;
        }
        Commands::Inspect { device } => {
            print_json(&DriveInfo::inspect(device)?)?;
        }
        Commands::Rip { device, execute } => {
            let drive = DriveInfo::inspect(&device)?;
            let disc_kind = drive
                .disc_kind
                .ok_or_else(|| anyhow::anyhow!("no supported disc is loaded in {}", device))?;
            let output_dir = PathBuf::from(&config.raw_path).join("arm-rs-dry-run");
            let plan = build_raw_rip_plan(&device, disc_kind, &output_dir, &config)?;

            if !execute {
                println!("DRY RUN: no job was created and no external tool was started.");
                println!("Media: {:?}", disc_kind);
                println!("Output directory: {}", plan.output_dir.display());
                println!("Command: {}", plan.command.program);
                println!("Arguments: {:?}", plan.command.args);
                println!("To execute, pass --execute and set ARM_RS_ENABLE_RIPPING=true.");
                return Ok(());
            }

            let store = Store::connect(&config.dbfile).await?;
            let service = RipService::new(config, store);
            let job_id = service.execute_raw_rip(&device).await?;
            println!("Raw extraction finished. Rust job id: {job_id}");
            println!("Source files were preserved in the raw output directory; no transcode or cleanup ran.");
        }
    }

    Ok(())
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

fn print_json(value: &impl serde::Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

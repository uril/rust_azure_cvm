mod azure_vms;
mod azure_rest;

use std::{env, process::exit};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // Initialize Azure context
    let ctx = azure_vms::AzureContext::new()?;

    // CLI Argument Parsing
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("");

    match cmd {
        "create+start" => {
            azure_vms::create_and_start(&ctx).await?;
        }
        "stop+delete+deallocate" => {
            azure_vms::cleanup(&ctx).await?;
        }
        "reboot" => {
            azure_vms::reboot(&ctx).await?;
        }
        "get_public_ip" => {
            azure_vms::get_public_ip(&ctx).await?;
        }
        _ => {
            eprintln!("Usage: azure_vm <create+start | stop+delete+deallocate | reboot | get_public_ip>");
            exit(1);
        }
    }

    Ok(())
}

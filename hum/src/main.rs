use clap::{Parser, Subcommand};
use std::time::Duration;

#[derive(Parser)]
#[command(name = "hum", about = "Mouse/keyboard sharing over audio cable")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Send a test message over the audio link and listen for a response
    TestAudio {
        /// Message to send (default: "Hello")
        #[arg(short, long, default_value = "Hello")]
        message: String,

        /// Audio output device name (substring match)
        #[arg(long)]
        output_device: Option<String>,

        /// Audio input device name (substring match)
        #[arg(long)]
        input_device: Option<String>,

        /// Receive timeout in seconds
        #[arg(short, long, default_value = "10")]
        timeout: u64,

        /// Only send (don't listen for response)
        #[arg(long)]
        send_only: bool,

        /// Only receive (don't send)
        #[arg(long)]
        recv_only: bool,

        /// Baud rate (1200 or 9600)
        #[arg(short, long, default_value = "1200")]
        baud: u32,
    },

    /// List available audio devices
    Devices,
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Command::TestAudio {
            message,
            output_device,
            input_device,
            timeout,
            send_only,
            recv_only,
            baud,
        } => {
            let config = hum_modem::ModemConfig {
                baud_rate: baud,
                ..Default::default()
            };

            if recv_only {
                println!("Listening for data (timeout: {}s, baud: {})...", timeout, baud);
                match hum_modem::receive(
                    &config,
                    input_device.as_deref(),
                    Duration::from_secs(timeout),
                ) {
                    Ok(data) => {
                        match std::str::from_utf8(&data) {
                            Ok(text) => println!("Received: {}", text),
                            Err(_) => println!("Received {} bytes: {:02x?}", data.len(), data),
                        }
                    }
                    Err(e) => eprintln!("Receive error: {}", e),
                }
            } else if send_only {
                println!("Sending: \"{}\" (baud: {})", message, baud);
                hum_modem::transmit(
                    message.as_bytes(),
                    &config,
                    output_device.as_deref(),
                )?;
                println!("Sent.");
            } else {
                // Default: send then listen
                println!("Sending: \"{}\" (baud: {})", message, baud);
                hum_modem::transmit(
                    message.as_bytes(),
                    &config,
                    output_device.as_deref(),
                )?;
                println!("Sent. Listening for response (timeout: {}s)...", timeout);
                match hum_modem::receive(
                    &config,
                    input_device.as_deref(),
                    Duration::from_secs(timeout),
                ) {
                    Ok(data) => {
                        match std::str::from_utf8(&data) {
                            Ok(text) => println!("Received: {}", text),
                            Err(_) => println!("Received {} bytes: {:02x?}", data.len(), data),
                        }
                    }
                    Err(e) => eprintln!("No response: {}", e),
                }
            }
        }
        Command::Devices => {
            hum_modem::list_devices()?;
        }
    }

    Ok(())
}

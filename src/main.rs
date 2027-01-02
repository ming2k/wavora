#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;

fn main() {
    let host = wavora::platform::current_host();
    if let Err(err) = host.bootstrap() {
        eprintln!("Wavora runtime: {err}");
        std::process::exit(1);
    }
    if let Some(argument) = std::env::args_os().nth(1) {
        if let Some(result) = host.handle_diagnostic_arg(&argument) {
            match result {
                Ok(message) => println!("{message}"),
                Err(err) => {
                    eprintln!("Platform probe ({}): {err}", argument.to_string_lossy());
                    std::process::exit(1);
                }
            }
            return;
        }
        if argument == "playlist" || argument == "library" {
            if let Err(error) = cli::run() {
                eprintln!("{}", serde_json::json!({"error":error.to_string()}));
                std::process::exit(1);
            }
            return;
        }
        if argument == "--version" || argument == "-V" {
            println!("wavora {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        if argument == "--help" || argument == "-h" {
            let pack_help = if host.capabilities().external_vfx_packs {
                "  VFX_PACK             Install a local .wvfx archive\n"
            } else {
                ""
            };
            println!(
                "Wavora {}\n\nUsage: wavora [OPTIONS] [AUDIO_FILE | MUSIC_DIRECTORY]...\n\n  --play               Play selected files or folders now\n  --enqueue            Append to the queue without interrupting playback\n  --lyrics, --visuals  Open the lyrics stage\n{pack_help}\n  -h, --help       Show this help\n  -V, --version    Show the version\n\n{}",
                env!("CARGO_PKG_VERSION"),
                cli::HELP
            );
            return;
        }
    }
    if let Err(error) = wavora_ui::run(host) {
        eprintln!("Wavora failed to start: {error}");
        std::process::exit(1);
    }
}

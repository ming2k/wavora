#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
#[cfg(windows)]
mod windows;

fn main() {
    #[cfg(windows)]
    if let Err(err) = windows::initialize() {
        eprintln!("Wavora runtime: {err}");
        std::process::exit(1);
    }
    if let Some(argument) = std::env::args_os().nth(1) {
        #[cfg(windows)]
        if argument == "--check-graphics" {
            match wavora_ui::runner::check_graphics() {
                Ok(message) => println!("{message}"),
                Err(err) => {
                    eprintln!("Graphics probe: {err}");
                    std::process::exit(1);
                }
            }
            return;
        }
        #[cfg(windows)]
        if argument == "--check-runtime" {
            if let Err(err) = wavora_media::check_windows_runtime() {
                eprintln!("Audio runtime: {err}");
                std::process::exit(1);
            }
            println!("Windows playback plugins and PCM pipeline OK");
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
            let pack_help = if cfg!(target_os = "linux") {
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
    if let Err(error) = wavora_ui::run() {
        eprintln!("Wavora failed to start: {error}");
        std::process::exit(1);
    }
}

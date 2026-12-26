mod cli;

fn main() {
    if let Some(argument) = std::env::args_os().nth(1) {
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
            println!(
                "Wavora {}\n\nUsage: wavora [OPTIONS] [AUDIO_FILE | MUSIC_DIRECTORY | VFX_PACK]...\n\n  --lyrics, --visuals  Open the lyrics stage\n  VFX_PACK             Install a local .wvfx archive\n\n  -h, --help       Show this help\n  -V, --version    Show the version\n\n{}",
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

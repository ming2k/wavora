//! Process setup for the self-contained Windows distribution.

/// Called once, before any application threads or `GStreamer` initialization.
pub fn initialize() -> std::io::Result<()> {
    // A VM may expose no compatible hardware. Ask Optics to try hardware
    // first and allow WARP in that case. Preserve an explicit adapter policy.
    if std::env::var_os("OPTICS_GFX_D3D12_WARP").is_none() {
        // SAFETY: Windows-only initialization before the first graphics call.
        #[allow(unsafe_code)]
        unsafe {
            std::env::set_var("OPTICS_GFX_D3D12_WARP", "auto");
        }
    }
    let exe = std::env::current_exe()?;
    let Some(prefix) = exe.parent().and_then(std::path::Path::parent) else {
        return Ok(());
    };
    let plugins = prefix.join("lib/gstreamer-1.0");
    if !plugins.is_dir() {
        return Ok(());
    }
    let scanner = exe.with_file_name("gst-plugin-scanner.exe");
    if !scanner.is_file() {
        return Err(std::io::Error::other(
            "missing bundled GStreamer plugin scanner",
        ));
    }
    // SAFETY: Windows supports modifying the environment in a multithreaded
    // process. Scope overrides to this process before any plugin discovery.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("GST_PLUGIN_SYSTEM_PATH_1_0", plugins);
        std::env::set_var("GST_PLUGIN_PATH_1_0", "");
        std::env::set_var("GST_PLUGIN_SCANNER_1_0", scanner);
    }
    Ok(())
}

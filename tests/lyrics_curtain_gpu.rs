//! End-to-end GPU readback test wiring the active platform's VFX backend
//! through the `wavora` composition root without any OS `#[cfg]` in `wavora-ui`.

#[test]
fn lyrics_curtain_keeps_gpu_pixels_and_rounded_corners_during_repeated_slides() {
    use portico_app::gfx::{Canvas, CanvasPassOptions, Device, Surface};
    use portico_app::ui::{Band, Input, LayoutOpts, PlaceOpts, Rect, Ui};
    use wavora_ui::ui::style::palette;
    use wavora_ui::ui::{lyrics_curtain_geometry, stage_viewport};
    use wavora_visuals::VisualRenderer;

    let host = wavora::platform::current_host();
    let backend = host.create_vfx_backend();
    if !backend.capabilities().builtin_gpu {
        return;
    }

    // Write directly so a native driver abort cannot discard buffered test output.
    let trace = |step: &str| {
        use std::io::Write;
        if std::env::var_os("OPTICS_TEST_REQUIRE_GPU").is_some() {
            let _ = writeln!(std::io::stderr(), "curtain GPU: {step}");
        }
    };
    trace("device creation");
    let device = match Device::new(true, &[], &[], 0) {
        Ok(device) => device,
        Err(err) => {
            assert!(
                std::env::var("OPTICS_TEST_REQUIRE_GPU").as_deref() != Ok("1"),
                "GPU required: {err:?}"
            );
            eprintln!("skipping curtain readback without GPU: {err:?}");
            return;
        }
    };
    trace("offscreen surface");
    let surface = Surface::offscreen_readback(&device, 640, 480).unwrap();
    let mut canvas = Canvas::new(&surface).unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut renderer = VisualRenderer::with_backend(
        wavora_visuals::vfx::VfxPaths::isolated(root.path()),
        backend,
    );
    // Drop the UI and its active snapshot before the renderer and device.
    let mut ui = Ui::with_device(&device).unwrap();
    let state = wavora_visuals::shared_state();
    let mut pixels = vec![0; 640 * 480 * 4];
    for scale in [1.0, 1.25] {
        ui.set_scale(scale);
        renderer.vfx_mut().set_display_scale(scale);
        let (w, h) = (640. / scale, 480. / scale);
        for (progress, top) in [
            (0.05, 456),
            (0.5, 240),
            (0.95, 24),
            (1.0, 0),
            (0.5, 240),
            (0.2, 384),
        ] {
            let curtain = lyrics_curtain_geometry(h, progress);
            let rect = Rect {
                x: 0.,
                y: curtain.sheet_y,
                w,
                h,
            };
            let radii = [curtain.top_radius, curtain.top_radius, 0., 0.];
            state
                .write()
                .unwrap()
                .set_stage_viewport(Some((0., rect.y, w, h)));
            renderer.set_stage_radii(radii);
            trace(&format!("Chroma Wave scale={scale} progress={progress}"));
            let (list, rev) = renderer
                .prepare_and_record_stage_with_vfx(
                    Some(&device),
                    &state,
                    None,
                    false,
                    &wavora_media::AudioFeatures::default(),
                    0.,
                    false,
                    None,
                )
                .expect("built-in Chroma Wave");
            trace("UI frame");
            ui.frame(&Input::new((w, h), 1. / 60.), |frame| {
                frame.place(
                    "lyrics-curtain",
                    &PlaceOpts {
                        layout: LayoutOpts {
                            bg: palette().curtain_base(),
                            corner_radii: radii.into(),
                            ..LayoutOpts::default()
                        },
                        band: Band::Chrome,
                        interactive: true,
                        unclamped: true,
                        ..PlaceOpts::exact(rect)
                    },
                    |frame| {
                        frame.stack().width(w).height(h).show(|frame| {
                            stage_viewport(frame, list, rev, w, h);
                        });
                    },
                );
            });
            trace("snapshot");
            let snapshot = ui.snapshot().unwrap();
            trace("begin frame");
            let mut gfx = surface.begin_frame().unwrap();
            trace("begin canvas session");
            let session = canvas
                .begin_session(
                    &mut gfx,
                    CanvasPassOptions {
                        clear: Some(palette().text.raw()),
                        damage: vec![],
                    },
                )
                .unwrap();
            trace("submit snapshot");
            snapshot.submit(&session).unwrap();
            trace("end canvas session");
            session.end().unwrap();
            trace("submit frame");
            let submitted = gfx.submit().unwrap();
            trace("present frame");
            submitted.present().unwrap();
            trace("readback");
            surface.read_pixels(&mut pixels).unwrap();
            let pixel = |x: usize, y: usize| &pixels[(640 * y + x) * 4..][..4];
            // Chroma Wave varies across the row. A missing layer exposes a flat ground.
            for y in [top + 2, 477] {
                assert_ne!(
                    pixel(120, y),
                    pixel(520, y),
                    "flat stage at {progress}, scale {scale}, row {y}"
                );
            }
            if top > 0 {
                assert_eq!(
                    pixel(0, top),
                    pixel(0, 0),
                    "top corner leaked at {progress}"
                );
                assert_eq!(pixel(639, top), pixel(639, 0));
            }
            ui.activate(&snapshot).unwrap();
        }
        trace("release stage");
        device.wait_idle().unwrap();
        renderer.clear_stage();
    }
}

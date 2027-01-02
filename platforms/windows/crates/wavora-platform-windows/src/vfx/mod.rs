//! Windows Optics D3D12 storage-kernel VFX backend (ADR-0024, ADR-0025).

#[cfg(optics_dxil_kernel)]
mod storage;

use optics_gfx::Device;
use std::path::Path;
use std::time::SystemTime;
use wavora_visuals::vfx::{
    VfxBackendCapabilities, VfxFailureStage, VfxFrameInput, VfxFrameOutput, VfxGpuBackend, VfxPack,
};

/// Verify an offscreen `Chroma Wave` dispatch and pixel readback on D3D12.
///
/// # Errors
/// Fails if the device or shader cannot produce an opaque, nonuniform frame.
pub fn check_graphics() -> Result<&'static str, String> {
    #[cfg(optics_dxil_kernel)]
    {
        storage::check()?;
        Ok("Optics D3D12 Chroma Wave frame OK")
    }
    #[cfg(not(optics_dxil_kernel))]
    Err("This Optics build has no D3D12 storage kernel API".into())
}

/// Constructs a boxed Windows D3D12 [`VfxGpuBackend`].
#[must_use]
pub fn vfx_backend() -> Box<dyn VfxGpuBackend> {
    Box::new(DxilVfxBackend::default())
}

/// Single-UAV Optics D3D12 compute backend for built-in `Chroma Wave`.
#[derive(Default)]
pub struct DxilVfxBackend {
    #[cfg(optics_dxil_kernel)]
    chroma: Option<storage::ChromaWave>,
}

impl DxilVfxBackend {
    #[cfg(optics_dxil_kernel)]
    fn prepare_chroma(&mut self, device: &Device) -> Result<(), (VfxFailureStage, String)> {
        if self.chroma.is_some() {
            return Ok(());
        }
        if !optics_gfx::StorageKernel::supports_dxil(device) {
            return Ok(());
        }
        match storage::ChromaWave::new(device) {
            Ok(wave) => {
                self.chroma = Some(wave);
                Ok(())
            }
            Err(err) => Err((VfxFailureStage::GpuPipeline, err.to_string())),
        }
    }
}

impl VfxGpuBackend for DxilVfxBackend {
    fn capabilities(&self) -> VfxBackendCapabilities {
        VfxBackendCapabilities {
            builtin_gpu: cfg!(optics_dxil_kernel),
            external_packs: false,
            multipass_overlay: false,
        }
    }

    fn has_active_gpu(&self, active_pack_id: Option<&str>) -> bool {
        #[cfg(optics_dxil_kernel)]
        {
            self.chroma.is_some() && active_pack_id.is_none()
        }
        #[cfg(not(optics_dxil_kernel))]
        {
            let _ = active_pack_id;
            false
        }
    }

    fn finish_warmup(
        &mut self,
        device: &Device,
        active_pack: Option<&VfxPack>,
    ) -> Result<Option<Option<SystemTime>>, (VfxFailureStage, String)> {
        #[cfg(optics_dxil_kernel)]
        {
            if active_pack.is_none() {
                self.prepare_chroma(device)?;
            }
            Ok(None)
        }
        #[cfg(not(optics_dxil_kernel))]
        {
            let _ = (device, active_pack);
            Ok(None)
        }
    }

    fn is_installed(&self, active_pack_id: Option<&str>) -> bool {
        #[cfg(optics_dxil_kernel)]
        {
            active_pack_id.is_none() && self.chroma.is_some()
        }
        #[cfg(not(optics_dxil_kernel))]
        {
            let _ = active_pack_id;
            false
        }
    }

    fn install(
        &mut self,
        device: &Device,
        active_pack: Option<&VfxPack>,
        _cache_dir: &Path,
    ) -> Result<(), (VfxFailureStage, String)> {
        #[cfg(optics_dxil_kernel)]
        {
            if active_pack.is_none() {
                self.prepare_chroma(device)?;
            }
            Ok(())
        }
        #[cfg(not(optics_dxil_kernel))]
        {
            let _ = (device, active_pack);
            Ok(())
        }
    }

    fn release(&mut self) {
        #[cfg(optics_dxil_kernel)]
        {
            self.chroma = None;
        }
    }

    fn render_scene(
        &mut self,
        input: &mut VfxFrameInput<'_>,
    ) -> Result<Option<VfxFrameOutput>, (VfxFailureStage, String)> {
        #[cfg(optics_dxil_kernel)]
        {
            if input.active_pack.is_some() {
                return Ok(None);
            }
            self.prepare_chroma(input.device)?;
            let Some(wave) = self.chroma.as_mut() else {
                return Ok(None);
            };
            let aspect = input.viewport_size.0 / input.viewport_size.1.max(1.0);
            if let Err(err) = wave.render(
                aspect,
                input.shader_time_sec,
                input.conditioned,
                input.params,
            ) {
                self.chroma = None;
                return Err((VfxFailureStage::GpuPipeline, err.to_string()));
            }
            Ok(Some(VfxFrameOutput {
                image: wave.image.as_raw(),
                frame_complete: true,
            }))
        }
        #[cfg(not(optics_dxil_kernel))]
        {
            let _ = input;
            Ok(None)
        }
    }
}

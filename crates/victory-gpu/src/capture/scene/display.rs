//! Sample the two fullscreen draws identified in the lighting trace. The
//! values are normalized attachment code values, before any display transfer.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::host::HostList;

// Window interiors in the frame-2500 tank shot, with the torso and room as
// controls. Coordinates use the same 640x360 grid as the FP16 scene samples.
pub(super) const POINTS: [(u32, u32); 15] = [
    (26, 120), (38, 130), (58, 140), (565, 78), (585, 84), (605, 90),
    (612, 78), (555, 126), (570, 132), (197, 268), (200, 275), (209, 252),
    (209, 273), (325, 185), (400, 300),
];

#[derive(Clone, Copy)]
pub(crate) enum Pass { Composite, Dither }

impl Pass {
    pub(crate) fn shader(hash: &str) -> Option<Self> {
        match hash {
            "6318f669e4f17d65" => Some(Self::Composite),
            "b30b0ce52e51bc0c" => Some(Self::Dither),
            _ => None,
        }
    }

    pub(super) fn format(self) -> DXGI_FORMAT {
        match self {
            Self::Composite => DXGI_FORMAT_R10G10B10A2_UNORM,
            Self::Dither => DXGI_FORMAT_R8G8B8A8_UNORM,
        }
    }

    pub(super) fn decode(self, bytes: [u8; 4]) -> [f32; 4] {
        match self {
            Self::Dither => bytes.map(|n| f32::from(n) / 255.0),
            Self::Composite => {
                let word = u32::from_le_bytes(bytes);
                let rgb = [0, 10, 20].map(|shift| ((word >> shift) & 1023u32) as f32 / 1023.0);
                [rgb[0], rgb[1], rgb[2], (word >> 30) as f32 / 3.0]
            }
        }
    }

    pub(crate) fn sample(self, list: &HostList, handle: u64, bound: &(usize, (usize, [u32; 7])), pipeline: &str) {
        let (slot, typeless, stage) = match self {
            Self::Composite => (0, DXGI_FORMAT_R10G10B10A2_TYPELESS, "composite_r10_after"),
            Self::Dither => (1, DXGI_FORMAT_R8G8B8A8_TYPELESS, "dither_rgba8_after"),
        };
        let frame = crate::queue::presented() + 1;
        // Both draws may record on different lists. Each is independently
        // eligible once per present bucket; their GPU timestamps order results.
        static LAST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
        let bucket = (frame - 1) / super::INTERVAL + 1;
        if LAST[slot].load(Relaxed) >= bucket { return; }
        let Some(record) = crate::descriptor::rtv_record(handle) else { return };
        if record.key() != bound.1 { return; }
        let Some(copy) = crate::resource::host_copy(record.resource) else { return };
        if copy.texture.as_raw() as usize != bound.0 { return; }
        // SAFETY: the tracked texture is retained; the RTV union is read only
        // after checking its discriminant. Only subresource zero is sampled.
        let d = unsafe { copy.texture.GetDesc() };
        if d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || d.DepthOrArraySize != 1
            || d.MipLevels != 1 || d.SampleDesc.Count != 1 || (d.Width, d.Height) != (3840, 2160)
            || (d.Format != self.format() && d.Format != typeless) { return; }
        match record.desc() {
            Some(v) if v.ViewDimension == D3D12_RTV_DIMENSION_TEXTURE2D && v.Format == self.format() => {
                let view = unsafe { v.Anonymous.Texture2D };
                if view.MipSlice != 0 || view.PlaneSlice != 0 { return; }
            }
            None if d.Format == self.format() => {}
            _ => return,
        }
        if list.scene_state(&copy).is_none() || LAST[slot].fetch_max(bucket, Relaxed) >= bucket { return; }
        super::record_texels(frame, list, record.resource as usize, &copy, stage, pipeline, Some(self));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_texels_preserve_channel_order_and_endpoints() {
        let word = 1023u32 | (512 << 10) | (2 << 30);
        assert_eq!(Pass::Composite.decode(word.to_le_bytes()), [1.0, 512.0 / 1023.0, 0.0, 2.0 / 3.0]);
        assert_eq!(Pass::Dither.decode([0, 128, 255, 64]), [0.0, 128.0 / 255.0, 1.0, 64.0 / 255.0]);
    }
}

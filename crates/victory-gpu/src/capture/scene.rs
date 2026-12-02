//! Frame-selected raw samples of the FP16 UAV bound to CS_GenerateMaterialMasks.
//! Identify the live host copy every frame, including before the selected frame.
//! A GPU timestamp orders samples across lists. Readbacks land through the same
//! completed-submission path as the title's own texture readbacks.

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R16G16B16A16_FLOAT;

use crate::host::HostList;
use crate::object::This;

pub(crate) mod display;

pub(crate) const MATERIAL: &str = "f0c91b4d2578f5bf";
const POINTS: [(u32, u32); 21] = [
    (197, 268),
    (197, 280),
    (209, 252),
    (209, 273),
    (200, 275),
    (80, 126),
    (612, 78),
    (325, 185),
    (480, 112),
    (80, 60),
    (240, 60),
    (400, 60),
    (560, 60),
    (80, 180),
    (240, 180),
    (400, 180),
    (560, 180),
    (80, 300),
    (240, 300),
    (400, 300),
    (560, 300),
];
const STEP: usize = 512; // D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT
static KNOWN: Mutex<[u64; 8]> = Mutex::new([0; 8]);
const INTERVAL: u64 = 240;
// Material, then the two pixel shaders observed writing the same target.
static LAST: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
static SCREEN: AtomicU64 = AtomicU64::new(0);

pub(crate) fn due(frame: u64, slot: usize) -> bool {
    let last = LAST[slot].load(Relaxed);
    last == 0 || frame.saturating_sub(last) >= INTERVAL
}

pub(crate) fn claim(frame: u64, slot: usize) -> bool {
    let taken = LAST[slot].fetch_update(Relaxed, Relaxed, |last|
        (last == 0 || frame.saturating_sub(last) >= INTERVAL).then_some(frame)).is_ok();
    if taken && slot == 0 { SCREEN.store(frame, Relaxed); }
    taken
}

/// Present's best-effort image of a recording that sampled a material dispatch.
pub(crate) fn image_requested(frame: u64) -> bool {
    frame != 0 && frame == SCREEN.load(Relaxed)
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("VICTORY_SCENE_TRACE").is_some_and(|v| v == "1")
            && super::folder().is_some()
    })
}

pub(crate) fn selected() -> Option<u64> {
    if !on() {
        return None;
    }
    let frame = crate::queue::presented() + 1;
    super::listed(frame).then_some(frame)
}

pub(crate) fn anchor(resource: usize) {
    let Some(copy) = crate::resource::host_copy(resource as This) else {
        return;
    };
    let mut tracked = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if tracked.contains(&copy.serial) {
        return;
    }
    // SAFETY: the host copy owns this texture.
    let d = unsafe { copy.texture.GetDesc() };
    if d.Format == DXGI_FORMAT_R16G16B16A16_FLOAT
        && d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && d.DepthOrArraySize == 1
        && d.MipLevels == 1
        && d.SampleDesc.Count == 1
    {
        tracked.rotate_right(1);
        tracked[0] = copy.serial;
        tracing::info!(
            resource = format_args!("{resource:#x}"),
            serial = copy.serial,
            width = d.Width,
            height = d.Height,
            "scene trace matched material-mask UAV s1+56"
        );
    }
}

// Reserve samples for the reference dispatch even in a frame with many draws.
fn reserve(frame: u64, material: bool) -> bool {
    static COUNTS: Mutex<(u64, [usize; 2])> = Mutex::new((0, [0; 2]));
    let mut counts = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    if frame < counts.0 {
        return false;
    }
    if frame != counts.0 {
        *counts = (frame, [0; 2]);
    }
    let count = &mut counts.1[usize::from(material)];
    let limit = if material { 16 } else { 96 };
    if *count == limit {
        tracing::warn!(
            frame,
            material,
            limit,
            "scene trace reached its per-frame sample limit"
        );
    }
    *count = count.saturating_add(1);
    *count <= limit
}

pub(crate) fn tracked(resource: usize) -> bool {
    crate::resource::host_copy(resource as This).is_some_and(|copy| {
        KNOWN
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&copy.serial)
    })
}

pub(crate) struct Sample {
    frame: u64,
    list: usize,
    resource: usize,
    serial: u64,
    stage: &'static str,
    pipeline: String,
    dims: (u32, u32),
    display: Option<display::Pass>,
    buffer: ID3D12Resource,
    _query: ID3D12QueryHeap,
}

fn coords((rx, ry): (u32, u32), (w, h): (u32, u32)) -> (u32, u32) {
    (rx * w / 640, ry * h / 360)
}

pub(crate) fn record(
    frame: u64,
    list: &HostList,
    resource: usize,
    stage: &'static str,
    pipeline: &str,
) {
    let Some(copy) = crate::resource::host_copy(resource as This) else {
        return;
    };
    if !KNOWN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&copy.serial)
    {
        return;
    }
    record_texels(frame, list, resource, &copy, stage, pipeline, None);
}

fn record_texels(
    frame: u64,
    list: &HostList,
    resource: usize,
    copy: &std::sync::Arc<crate::resource::HostTexture>,
    stage: &'static str,
    pipeline: &str,
    display: Option<display::Pass>,
) {
    // Use the actual list-local state. Global state reflects submission order,
    // not this point in a recording. Skip resources not used by the list.
    let Some(state) = list.scene_state(copy) else {
        return;
    };
    if display.is_none() && !reserve(frame, stage.starts_with("material_")) {
        return;
    }
    let points: &[(u32, u32)] = if display.is_some() { &display::POINTS } else { &POINTS };
    let tick_offset = points.len() * STEP;
    let Some(host) = crate::host::host() else {
        return;
    };
    let Some(buffer) = host.read_back_buffer((tick_offset + 8) as u64) else {
        return;
    };
    let mut query: Option<ID3D12QueryHeap> = None;
    // SAFETY: this is the open direct command list. The state round trip is
    // recorded without changing its tracked state. Each aligned destination
    // holds one texel; the final eight bytes hold the timestamp.
    unsafe {
        if host
            .device
            .CreateQueryHeap(
                &D3D12_QUERY_HEAP_DESC {
                    Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                    Count: 1,
                    NodeMask: 0,
                },
                &mut query,
            )
            .is_err()
        {
            return;
        }
        let Some(query) = query else { return };
        let d = copy.texture.GetDesc();
        let dims = (d.Width as u32, d.Height);
        let state = D3D12_RESOURCE_STATES(state as i32);
        let reading = D3D12_RESOURCE_STATE_COPY_SOURCE;
        let transition_needed = (state.0 & reading.0) == 0;
        if transition_needed {
            list.list
                .ResourceBarrier(&[crate::host::transition(&copy.texture, state, reading)]);
        }
        let src = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(&copy.texture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: 0,
            },
        };
        for (index, &point) in points.iter().enumerate() {
            let (x, y) = coords(point, dims);
            let dst = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&buffer),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: (index * STEP) as u64,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: display.map_or(d.Format, display::Pass::format),
                            Width: 1,
                            Height: 1,
                            Depth: 1,
                            RowPitch: 256,
                        },
                    },
                },
            };
            let region = D3D12_BOX {
                left: x,
                top: y,
                front: 0,
                right: x + 1,
                bottom: y + 1,
                back: 1,
            };
            list.list
                .CopyTextureRegion(&dst, 0, 0, 0, &src, Some(&region));
        }
        if transition_needed {
            list.list
                .ResourceBarrier(&[crate::host::transition(&copy.texture, reading, state)]);
        }
        list.list.EndQuery(&query, D3D12_QUERY_TYPE_TIMESTAMP, 0);
        list.list.ResolveQueryData(
            &query,
            D3D12_QUERY_TYPE_TIMESTAMP,
            0,
            1,
            &buffer,
            tick_offset as u64,
        );
        list.scene_sample(Sample {
            frame,
            list: std::ptr::from_ref(list) as usize,
            resource,
            serial: copy.serial,
            stage,
            pipeline: pipeline.to_owned(),
            dims,
            display,
            buffer,
            _query: query,
        });
    }
}

impl Sample {
    pub(crate) fn land(&self) {
        let Some(folder) = super::folder() else {
            return;
        };
        let mut data = std::ptr::null_mut();
        let mut lines = String::new();
        // SAFETY: called from read_backs after this submission's fence. The
        // mapped allocation spans every aligned texel and the timestamp.
        unsafe {
            if self.buffer.Map(0, None, Some(&mut data)).is_err() || data.is_null() {
                return;
            }
            let points: &[(u32, u32)] = if self.display.is_some() { &display::POINTS } else { &POINTS };
            let tick_offset = points.len() * STEP;
            let bytes = std::slice::from_raw_parts(data.cast::<u8>(), tick_offset + 8);
            let tick = u64::from_le_bytes(bytes[tick_offset..].try_into().unwrap());
            for (index, &point) in points.iter().enumerate() {
                use std::fmt::Write as _;
                let (rx, ry) = point;
                let (x, y) = coords(point, self.dims);
                let at = index * STEP;
                let [r, g, b, a] = if let Some(pass) = self.display {
                    pass.decode(bytes[at..at + 4].try_into().unwrap())
                } else {
                    [0, 2, 4, 6].map(|c| super::half(u16::from_le_bytes([bytes[at + c], bytes[at + c + 1]])))
                };
                let _ = writeln!(
                    lines,
                    "{tick}\t{:#x}\t{:#x}\t{}\t{}\t{}\t{rx}\t{ry}\t{x}\t{y}\t{r}\t{g}\t{b}\t{a}",
                    self.list, self.resource, self.serial, self.stage, self.pipeline
                );
            }
            self.buffer
                .Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        }
        static WRITER: Mutex<()> = Mutex::new(());
        let _lock = WRITER.lock().unwrap_or_else(|e| e.into_inner());
        let channel = if self.display.is_some() { "display" } else { "scene" };
        let file = folder.join(format!("frame-{}-{channel}.tsv", self.frame));
        let result = (|| -> std::io::Result<()> {
            std::fs::create_dir_all(folder)?;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(file)?;
            if file.metadata()?.len() == 0 {
                writeln!(
                    file,
                    "gpu_tick\tlist\tresource\tserial\tstage\tpipeline\tref_x\tref_y\tx\ty\tr\tg\tb\ta"
                )?;
            }
            file.write_all(lines.as_bytes())
        })();
        if let Err(error) = result {
            tracing::warn!(%error, "could not write scene trace");
        }
    }
}

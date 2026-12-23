//! VP9 and AV1 worked out by the graphics card. Most cards of the last years can do it, for
//! a small part of what it costs the processor (`soft.rs`). The card wants each picture
//! described in numbers; the order of those comes from `dxva.h` of Windows.

use crate::player::soft::{Kind, Matrix, Shape, Vp9Colours, av1_split, vp9_colours};
use av1oxide::bitstream::frame_header::{
    FrameHeader, FrameType, RestorationType, TxfmMode, WarpedMotionParams, WarpedMotionType,
};
use av1oxide::bitstream::seq_header::PixelLayout;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{GUID, HRESULT, Interface, Result};

const E_PENDING: HRESULT = HRESULT(0x8000_000A_u32 as i32);
const STILL_DRAWING: HRESULT = HRESULT(0x8876_021C_u32 as i32);

/// A picture on the card. Its place is painted over once nobody holds it any more.
pub struct Surface {
    pub place: u32,
    pub room: Arc<Room>,
    size: (u32, u32),
}

impl Drop for Surface {
    fn drop(&mut self) {
        if let Ok(mut free) = self.room.free.lock() {
            free.push(self.place);
        }
    }
}

/// The places for pictures, one behind the other in one texture, and the decoder for them.
pub struct Room {
    pub texture: ID3D11Texture2D,
    /// The size of a place: what the card wants, a little more than the picture.
    pub held: (u32, u32),
    pub ten: bool,
    decoder: ID3D11VideoDecoder,
    views: Vec<ID3D11VideoDecoderOutputView>,
    free: Mutex<Vec<u32>>,
}
// SAFETY: these belong to a device that is protected for many threads.
unsafe impl Send for Room {}
// SAFETY: see above.
unsafe impl Sync for Room {}

impl Room {
    fn new(d: &Device, profile: GUID, held: (u32, u32), ten: bool) -> Result<Arc<Self>> {
        let format = if ten {
            DXGI_FORMAT_P010
        } else {
            DXGI_FORMAT_NV12
        };
        // Eight pictures may be kept to build others on, one is being made, and the player
        // holds some until their time has come.
        let places = if held.0 > 2048 { 17 } else { 20 };
        // SAFETY: all pointers are to live values.
        unsafe {
            if !d.video.CheckVideoDecoderFormat(&profile, format)?.as_bool() {
                return Err(E_FAIL.into());
            }
            let what = D3D11_VIDEO_DECODER_DESC {
                Guid: profile,
                SampleWidth: held.0,
                SampleHeight: held.1,
                OutputFormat: format,
            };
            let mut config = None;
            for n in 0..d.video.GetVideoDecoderConfigCount(&what)? {
                let mut c = D3D11_VIDEO_DECODER_CONFIG::default();
                d.video.GetVideoDecoderConfig(&what, n, &mut c)?;
                // It takes the bytes as they are in the file.
                if c.ConfigBitstreamRaw == 1 {
                    config = Some(c);
                    break;
                }
            }
            let decoder = d.video.CreateVideoDecoder(&what, &config.ok_or(E_FAIL)?)?;
            let like = D3D11_TEXTURE2D_DESC {
                Width: held.0,
                Height: held.1,
                MipLevels: 1,
                ArraySize: places,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_DECODER.0 as u32,
                ..Default::default()
            };
            let mut t = None;
            d.device.CreateTexture2D(&like, None, Some(&mut t))?;
            let texture = t.ok_or(E_FAIL)?;
            let mut views = vec![];
            for n in 0..places {
                let at = D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC {
                    DecodeProfile: profile,
                    ViewDimension: D3D11_VDOV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_DECODER_OUTPUT_VIEW_DESC_0 {
                        Texture2D: D3D11_TEX2D_VDOV { ArraySlice: n },
                    },
                };
                let mut v = None;
                d.video
                    .CreateVideoDecoderOutputView(&texture, &at, Some(&mut v))?;
                views.push(v.ok_or(E_FAIL)?);
            }
            Ok(Arc::new(Room {
                texture,
                held,
                ten,
                decoder,
                views,
                free: Mutex::new((0..places).rev().collect()),
            }))
        }
    }

    /// A free place. If the player holds all of them, it gives one back in a moment.
    fn place(self: &Arc<Self>, size: (u32, u32)) -> Option<Arc<Surface>> {
        let began = Instant::now();
        loop {
            if let Some(place) = self.free.lock().ok()?.pop() {
                let room = self.clone();
                return Some(Arc::new(Surface { place, room, size }));
            }
            if began.elapsed() > Duration::from_millis(500) {
                return None;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

struct Device {
    device: ID3D11Device,
    video: ID3D11VideoDevice,
    context: ID3D11VideoContext,
    alone: ID3D11Multithread,
}

/// A finished picture.
pub struct Done {
    pub time: i64,
    pub shape: Shape,
    pub surface: Arc<Surface>,
}

/// The decoder of one film on the card.
pub struct Hard {
    d: Device,
    room: Option<Arc<Room>>,
    /// The eight pictures that others may be built on.
    refs: [Option<Arc<Surface>>; 8],
    way: Way,
    ready: VecDeque<Done>,
}

enum Way {
    Vp9(Box<Vp9>),
    Av1(Box<av1oxide::Decoder>),
}

impl Hard {
    /// None: this card cannot do it.
    pub fn new(kind: Kind, device: &ID3D11Device) -> Option<Self> {
        // SAFETY: plain calls on a live device.
        let d = unsafe {
            Device {
                device: device.clone(),
                video: device.cast().ok()?,
                context: device.GetImmediateContext().ok()?.cast().ok()?,
                alone: device.cast().ok()?,
            }
        };
        let (way, profile) = match kind {
            Kind::Vp9 => (
                Way::Vp9(Box::default()),
                D3D11_DECODER_PROFILE_VP9_VLD_PROFILE0,
            ),
            Kind::Av1 => {
                let mut p = av1oxide::Decoder::new(Default::default()).ok()?;
                // It only reads what each picture is like.
                p.set_parse_only(true);
                p.set_collect_diagnostics(true);
                (
                    Way::Av1(Box::new(p)),
                    D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0,
                )
            }
        };
        // SAFETY: plain questions to a live device.
        let has = unsafe {
            let n = d.video.GetVideoDecoderProfileCount();
            (0..n).any(|n| {
                d.video
                    .GetVideoDecoderProfile(n)
                    .is_ok_and(|p| p == profile)
            })
        };
        has.then(|| Hard {
            d,
            room: None,
            refs: Default::default(),
            way,
            ready: VecDeque::new(),
        })
    }

    /// An error: the card does not do this film, so the processor has to.
    pub fn push(&mut self, data: &[u8], time: i64) -> Result<()> {
        match self.way {
            Way::Vp9(_) => self.push_vp9(data, time),
            Way::Av1(_) => self.push_av1(data, time),
        }
    }

    pub fn ready(&mut self) -> &mut VecDeque<Done> {
        &mut self.ready
    }

    pub fn flush(&mut self) {
        self.ready.clear();
        self.refs = Default::default();
        match &mut self.way {
            Way::Vp9(v) => **v = Vp9::default(),
            Way::Av1(p) => p.reset(),
        }
    }

    /// Places for pictures of this size. `whole`: it is not built on others.
    fn room(
        &mut self,
        profile: GUID,
        size: (u32, u32),
        step: u32,
        ten: bool,
        whole: bool,
    ) -> Result<Arc<Room>> {
        let fits = |r: &&Arc<Room>| r.ten == ten && size.0 <= r.held.0 && size.1 <= r.held.1;
        if let Some(r) = self.room.as_ref().filter(fits) {
            return Ok(r.clone());
        }
        // Pictures in another room cannot be used for this one.
        if (self.room.is_some() && !whole) || size.0 > 8192 || size.1 > 8192 {
            return Err(E_FAIL.into());
        }
        let held = (size.0.next_multiple_of(step), size.1.next_multiple_of(step));
        self.refs = Default::default();
        self.room = None;
        let new = Room::new(&self.d, profile, held, ten)?;
        self.room = Some(new.clone());
        Ok(new)
    }

    /// A kept picture, if it is in the same room as the new one.
    fn kept(&self, slot: usize, room: &Arc<Room>) -> Option<&Arc<Surface>> {
        let s = self.refs[slot].as_ref()?;
        Arc::ptr_eq(&s.room, room).then_some(s)
    }

    /// Gives one picture to the card.
    fn decode<P, S>(&self, to: &Surface, says: &P, pieces: &[S], data: &[u8]) -> Result<()> {
        let (c, decoder) = (&self.d.context, &to.room.decoder);
        let view = &to.room.views[to.place as usize];
        // SAFETY: `P` and `S` are plain numbers laid out as in C, and the card says how much
        // room it gives for each.
        unsafe {
            let put = |kind, from: *const u8, n: usize, step: usize| -> Result<_> {
                let whole = n.next_multiple_of(step);
                let (mut room, mut at) = (0, std::ptr::null_mut::<c_void>());
                c.GetDecoderBuffer(decoder, kind, &mut room, &mut at)?;
                let fits = whole <= room as usize && !at.is_null();
                if fits {
                    let at = at.cast::<u8>();
                    at.copy_from_nonoverlapping(from, n);
                    at.add(n).write_bytes(0, whole - n);
                }
                c.ReleaseDecoderBuffer(decoder, kind)?;
                let says = D3D11_VIDEO_DECODER_BUFFER_DESC {
                    BufferType: kind,
                    DataSize: whole as u32,
                    ..Default::default()
                };
                fits.then_some(says).ok_or(E_FAIL.into())
            };
            let _alone = Alone::new(&self.d.alone);
            let began = Instant::now();
            while let Err(e) = c.DecoderBeginFrame(decoder, view, 0, None) {
                let busy = e.code() == E_PENDING || e.code() == STILL_DRAWING;
                if !busy || began.elapsed() > Duration::from_millis(300) {
                    return Err(e);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let given = (|| {
                let (says, pieces_at) = ((says as *const P).cast(), pieces.as_ptr().cast());
                let all = [
                    put(
                        D3D11_VIDEO_DECODER_BUFFER_PICTURE_PARAMETERS,
                        says,
                        size_of::<P>(),
                        1,
                    )?,
                    put(
                        D3D11_VIDEO_DECODER_BUFFER_BITSTREAM,
                        data.as_ptr(),
                        data.len(),
                        128,
                    )?,
                    put(
                        D3D11_VIDEO_DECODER_BUFFER_SLICE_CONTROL,
                        pieces_at,
                        size_of_val(pieces),
                        1,
                    )?,
                ];
                c.SubmitDecoderBuffers(decoder, &all)
            })();
            given.and(c.DecoderEndFrame(decoder))
        }
    }
}

/// The card works for one thread of ours at a time.
struct Alone<'a>(&'a ID3D11Multithread);

impl<'a> Alone<'a> {
    fn new(m: &'a ID3D11Multithread) -> Self {
        // SAFETY: it is left again when this value goes.
        unsafe { m.Enter() };
        Alone(m)
    }
}

impl Drop for Alone<'_> {
    fn drop(&mut self) {
        // SAFETY: see above.
        unsafe { self.0.Leave() };
    }
}

/// Flags as the card wants them: which one is on, and its place.
fn flags(all: &[(bool, u32)]) -> u32 {
    all.iter().fold(0, |m, (on, at)| m | (*on as u32) << at)
}

// ---------------------------------------------------------------- VP9

/// What lasts from one picture to the next.
#[derive(Default)]
struct Vp9 {
    colours: Vp9Colours,
    half: (u32, u32),
    bits: u32,
    features: ([[bool; 4]; 8], [[i32; 4]; 8], bool),
    deltas: ([i32; 4], [i32; 2]),
    last: Option<rusty_vp9::FrameHeader>,
}

#[repr(C, packed)]
struct Vp9Segments {
    flags: u8,
    tree_probs: [u8; 7],
    pred_probs: [u8; 3],
    data: [[i16; 4]; 8],
    mask: [u8; 8],
}

/// `DXVA_PicParams_VP9`.
#[repr(C, packed)]
struct Vp9Picture {
    current: u8,
    profile: u8,
    flags: u16,
    width: u32,
    height: u32,
    more_bits: [u8; 2],
    interp_filter: u8,
    reserved: u8,
    map: [u8; 8],
    map_width: [u32; 8],
    map_height: [u32; 8],
    refs: [u8; 3],
    sign_bias: [i8; 4],
    filter_level: i8,
    sharpness: i8,
    control: u8,
    ref_deltas: [i8; 4],
    mode_deltas: [i8; 2],
    base_qindex: i16,
    /// y dc, uv dc, uv ac.
    deltas: [i8; 3],
    segments: Vp9Segments,
    log2_tile_cols: u8,
    log2_tile_rows: u8,
    header_size: u16,
    first_partition_size: u16,
    reserved16: u16,
    reserved32: u32,
    /// Nothing: we do not want to be told how it went. Drivers keep those words until they
    /// are fetched, and that of NVIDIA crashes at the 25th picture of an AV1 film.
    report: u32,
}

/// `DXVA_Slice_VPx_Short`.
#[repr(C, packed)]
struct Vp9Slice {
    at: u32,
    long: u32,
    chopped: u16,
}

/// A packet can hold several pictures, with their sizes at the end.
fn vp9_split(data: &[u8]) -> Vec<&[u8]> {
    let n = data.len();
    let Some(&last) = data.last().filter(|b| **b & 0xe0 == 0xc0) else {
        return vec![data];
    };
    let (count, wide) = ((last & 7) as usize + 1, (last >> 3 & 3) as usize + 1);
    let long = 2 + count * wide;
    if n < long || data[n - long] != last {
        return vec![data];
    }
    let (mut all, mut at) = (vec![], 0);
    for size in data[n - long + 1..n - 1].chunks(wide) {
        let size = size.iter().rev().fold(0, |a, b| a << 8 | *b as usize);
        let Some(one) = data[..n - long].get(at..at + size) else {
            break;
        };
        if !one.is_empty() {
            all.push(one);
        }
        at += size;
    }
    all
}

impl Hard {
    fn push_vp9(&mut self, data: &[u8], time: i64) -> Result<()> {
        let mut show = None;
        for one in vp9_split(data) {
            show = self.one_vp9(one)?.or(show);
        }
        if let (Some(surface), Way::Vp9(v)) = (show, &self.way) {
            let shape = Shape {
                size: surface.size,
                matrix: v.colours.0.unwrap_or(Matrix::guess(surface.size)),
                full: v.colours.1,
            };
            self.ready.push_back(Done {
                time,
                shape,
                surface,
            });
        }
        Ok(())
    }

    /// The picture, if it is to be seen.
    fn one_vp9(&mut self, data: &[u8]) -> Result<Option<Arc<Surface>>> {
        let sizes: [(u32, u32); 8] =
            std::array::from_fn(|i| self.refs[i].as_ref().map_or((0, 0), |r| r.size));
        let mut r = rusty_vp9::BitReader::new(data);
        // A damaged piece: the rest may be fine.
        let Ok(mut h) = rusty_vp9::parse_uncompressed_header(&mut r, &sizes) else {
            return Ok(None);
        };
        if h.show_existing_frame {
            return Ok(self.refs[h.frame_to_show as usize & 7].clone());
        }
        let Way::Vp9(v) = &mut self.way else {
            return Ok(None);
        };
        v.colours = vp9_colours(data).unwrap_or(v.colours);
        let whole = h.key_frame || h.intra_only;
        if whole {
            v.half = (h.subsampling_x, h.subsampling_y);
            v.bits = h.bit_depth;
            v.features = Default::default();
        }
        (h.subsampling_x, h.subsampling_y) = v.half;
        h.bit_depth = v.bits;
        if h.seg_update_data {
            v.features = (h.seg_feature_enabled, h.seg_feature_data, h.seg_abs_delta);
        }
        if whole || h.error_resilient {
            v.deltas = ([1, 0, -1, -1], [0, 0]);
        }
        for i in (0..4).filter(|i| h.lf_ref_delta_updated[*i]) {
            v.deltas.0[i] = h.lf_ref_deltas[i];
        }
        for i in (0..2).filter(|i| h.lf_mode_delta_updated[*i]) {
            v.deltas.1[i] = h.lf_mode_deltas[i];
        }
        let before = v.last.replace(h.clone());
        let motion = !h.error_resilient
            && before.is_some_and(|b| {
                (b.width, b.height) == (h.width, h.height) && b.show_frame && !b.intra_only
            });
        let (features, deltas) = (v.features, v.deltas);
        let size = (h.width, h.height);
        if size.0 == 0 || size.1 == 0 || h.bit_depth == 0 || h.header_size == 0 {
            return Ok(None);
        }
        // Only what all cards know: colours for every second dot, 8 or 10 bits.
        if (h.subsampling_x, h.subsampling_y) != (1, 1) || h.bit_depth > 10 {
            return Err(E_FAIL.into());
        }

        let ten = h.bit_depth > 8;
        let profile = match ten {
            true => D3D11_DECODER_PROFILE_VP9_VLD_10BIT_PROFILE2,
            false => D3D11_DECODER_PROFILE_VP9_VLD_PROFILE0,
        };
        let room = self.room(profile, size, 64, ten, h.key_frame)?;
        let refs = h.ref_frame_idx.map(|i| i & 7);
        // Without the pictures that it is built on it would be rubbish.
        if !whole && refs.iter().any(|i| self.kept(*i, &room).is_none()) {
            return Ok(None);
        }
        let to = room.place(size).ok_or(E_FAIL)?;
        let place = |i: usize| self.kept(i, &room).map_or(0xff, |s| s.place as u8);
        let map: [u8; 8] = std::array::from_fn(place);
        let updated =
            h.lf_ref_delta_updated.contains(&true) || h.lf_mode_delta_updated.contains(&true);
        let says = Vp9Picture {
            current: to.place as u8,
            profile: h.profile as u8,
            flags: (flags(&[
                (!h.key_frame, 0),
                (h.show_frame, 1),
                (h.error_resilient, 2),
                (true, 3),
                (true, 4),
                (h.refresh_frame_context, 6),
                (h.frame_parallel_decoding_mode, 7),
                (h.intra_only, 8),
                (!h.key_frame && h.allow_high_precision_mv, 13),
            ]) | (h.frame_context_idx & 3) << 9
                | (h.reset_frame_context & 3) << 11) as u16,
            width: size.0,
            height: size.1,
            more_bits: [h.bit_depth as u8 - 8; 2],
            interp_filter: h.interp_filter as u8,
            reserved: 0,
            map,
            map_width: std::array::from_fn(|i| if map[i] == 0xff { 0 } else { sizes[i].0 }),
            map_height: std::array::from_fn(|i| if map[i] == 0xff { 0 } else { sizes[i].1 }),
            refs: if whole { [0xff; 3] } else { refs.map(place) },
            sign_bias: std::array::from_fn(|i| match i {
                0 => 0,
                _ => (!whole && h.ref_sign_bias[i - 1]) as i8,
            }),
            filter_level: h.loop_filter_level as i8,
            sharpness: h.loop_filter_sharpness as i8,
            control: flags(&[(h.lf_delta_enabled, 0), (updated, 1), (motion, 2)]) as u8,
            ref_deltas: deltas.0.map(|v| v as i8),
            mode_deltas: deltas.1.map(|v| v as i8),
            base_qindex: h.base_q_idx as i16,
            deltas: [h.delta_q_y_dc, h.delta_q_uv_dc, h.delta_q_uv_ac].map(|v| v as i8),
            segments: Vp9Segments {
                flags: flags(&[
                    (h.seg_enabled, 0),
                    (h.seg_update_map, 1),
                    (h.seg_temporal_update, 2),
                    (features.2, 3),
                ]) as u8,
                tree_probs: h.seg_tree_probs,
                pred_probs: h.seg_pred_probs,
                data: features.1.map(|s| s.map(|v| v as i16)),
                mask: features
                    .0
                    .map(|s| (0..4).fold(0, |m, i| m | (s[i] as u8) << i)),
            },
            log2_tile_cols: h.tile_cols_log2 as u8,
            log2_tile_rows: h.tile_rows_log2 as u8,
            header_size: h.uncompressed_bytes as u16,
            first_partition_size: h.header_size as u16,
            reserved16: 0,
            reserved32: 0,
            report: 0,
        };
        let slice = Vp9Slice {
            at: 0,
            long: data.len() as u32,
            chopped: 0,
        };
        self.decode(&to, &says, &[slice], data)?;
        let fresh = if h.key_frame {
            0xff
        } else {
            h.refresh_frame_flags
        };
        self.keep(&to, fresh);
        Ok(h.show_frame.then_some(to))
    }

    /// Others may be built on this picture.
    fn keep(&mut self, new: &Arc<Surface>, slots: u32) {
        for (i, slot) in self.refs.iter_mut().enumerate() {
            if slots >> i & 1 == 1 {
                *slot = Some(new.clone());
            }
        }
    }
}

// ---------------------------------------------------------------- AV1

/// `DXVA_PicEntry_AV1`.
#[repr(C, packed)]
struct Av1Ref {
    width: u32,
    height: u32,
    motion: [i32; 6],
    flags: u8,
    index: u8,
    reserved: u16,
}

#[repr(C, packed)]
struct Av1Tiles {
    cols: u8,
    rows: u8,
    context_update: u16,
    widths: [u16; 64],
    heights: [u16; 64],
}

#[repr(C, packed)]
struct Av1Filter {
    level: [u8; 2],
    level_u: u8,
    level_v: u8,
    sharpness: u8,
    flags: u8,
    ref_deltas: [i8; 8],
    mode_deltas: [i8; 2],
    delta_res: u8,
    restoration: [u8; 3],
    restoration_size: [u16; 3],
    reserved: u16,
}

#[repr(C, packed)]
struct Av1Quant {
    flags: u8,
    base: u8,
    /// y dc, u dc, v dc, u ac, v ac.
    deltas: [i8; 5],
    matrix: [u8; 3],
    reserved: u16,
}

#[repr(C, packed)]
struct Av1Cdef {
    flags: u8,
    y: [u8; 8],
    uv: [u8; 8],
}

#[repr(C, packed)]
struct Av1Segments {
    flags: u8,
    reserved: [u8; 3],
    mask: [u8; 8],
    data: [[i16; 8]; 8],
}

/// Grain is laid over a finished picture to make it look like old film. The card would need
/// a second picture for that, so it is left out, as many players do.
#[repr(C, packed)]
struct Av1Grain([u16; 79]);

/// `DXVA_PicParams_AV1`.
#[repr(C, packed)]
struct Av1Picture {
    width: u32,
    height: u32,
    max_width: u32,
    max_height: u32,
    current: u8,
    superres: u8,
    bits: u8,
    profile: u8,
    tiles: Av1Tiles,
    coding: u32,
    format: u8,
    primary_ref: u8,
    order_hint: u8,
    order_hint_bits: u8,
    refs: [Av1Ref; 7],
    map: [u8; 8],
    filter: Av1Filter,
    quant: Av1Quant,
    cdef: Av1Cdef,
    interp_filter: u8,
    segments: Av1Segments,
    grain: Av1Grain,
    reserved: u32,
    /// Nothing: we do not want to be told how it went. Drivers keep those words until they
    /// are fetched, and that of NVIDIA crashes at the 25th picture of an AV1 film.
    report: u32,
}

/// `DXVA_Tile_AV1`.
#[repr(C, packed)]
struct Av1Tile {
    at: u32,
    long: u32,
    row: u16,
    column: u16,
    reserved: u16,
    anchor: u8,
    reserved8: u8,
}

/// Is a turned and stretched movement too much for the usual way? (Section 7.11.3.6 of the
/// AV1 specification.)
fn motion_invalid(m: &WarpedMotionParams) -> bool {
    let m = m.matrix.map(|v| v as i64);
    if m[2] <= 0 {
        return true;
    }
    let sign = |v: i64, like: i64| if like < 0 { -v } else { v };
    let near = |v: i64| {
        let v = v.clamp(i16::MIN as i64, i16::MAX as i64);
        sign((v.abs() + 32) >> 6, v) * 64
    };
    let (alpha, beta) = (near(m[2] - 0x10000), near(m[3]));
    let shift = m[2].ilog2();
    let rest = m[2] - (1 << shift);
    let f = match shift > 8 {
        true => (rest + (1 << (shift - 9))) >> (shift - 8),
        false => rest << (8 - shift),
    };
    // The table of the specification, worked out.
    let y = ((1i64 << 22) + (256 + f) / 2) / (256 + f);
    let shift = shift + 14;
    let round = |v: i64| sign((v.abs() + (1 << shift >> 1)) >> shift, v);
    let gamma = near(round((m[4] * 0x10000) * y));
    let delta = near(m[5] - round(m[3] * m[4] * y) - 0x10000);
    4 * alpha.abs() + 7 * beta.abs() >= 0x10000 || 4 * gamma.abs() + 4 * delta.abs() >= 0x10000
}

impl Hard {
    fn push_av1(&mut self, data: &[u8], time: i64) -> Result<()> {
        // The tiles of the picture that is being read, and their bytes.
        let (mut tiles, mut bytes) = (vec![], vec![]);
        for (one, kind, start) in av1_split(data) {
            let Way::Av1(p) = &mut self.way else {
                return Ok(());
            };
            // A damaged piece: the rest may be fine.
            let fine = p.send_packet(&av1oxide::Packet::new(one)).is_ok();
            // It has no pictures for us, only a word about each.
            for _ in 0..16 {
                if matches!(p.receive_frame(), Ok(None)) {
                    break;
                }
            }
            let group = p.last_tile_group().cloned();
            let heads = p.drain_frame_headers();
            if !matches!(kind, 4 | 6) {
                for h in heads {
                    // An older picture is shown now; its description comes with it.
                    self.show_av1(&h, one, start, time);
                }
                continue;
            }
            let Way::Av1(p) = &self.way else {
                return Ok(());
            };
            let wide = heads.last().or(p.pending_frame_header());
            let (Some(g), Some(h), true) = (group, wide, fine) else {
                (tiles, bytes) = (vec![], vec![]);
                continue;
            };
            let wide = h.tiling.n_bytes as usize;
            // They are the end of the unit, behind the description of the picture.
            let long: usize = g.tile_sizes.iter().map(|n| *n as usize).sum();
            let long = long + wide * g.tile_sizes.len().saturating_sub(1);
            let mut at = one.len().saturating_sub(long);
            for (i, long) in g.tile_sizes.iter().enumerate() {
                // Each but the last has its size in front.
                if i + 1 < g.tile_sizes.len() {
                    at += wide;
                }
                let Some(tile) = one.get(at..at + *long as usize) else {
                    break;
                };
                tiles.push((g.start as usize + i, bytes.len() as u32, *long));
                bytes.extend_from_slice(tile);
                at += tile.len();
            }
            for h in heads {
                self.one_av1(&h, &tiles, &bytes, time)?;
                (tiles, bytes) = (vec![], vec![]);
            }
        }
        Ok(())
    }

    fn show_av1(&mut self, h: &FrameHeader, one: &[u8], start: usize, time: i64) {
        // The first bit says that an older one is shown, the next three which.
        let Some(slot) = one.get(start).map(|b| (b >> 4 & 7) as usize) else {
            return;
        };
        let Some(surface) = self.refs[slot].clone() else {
            return;
        };
        if h.frame_type == FrameType::Key {
            self.keep(&surface, 0xff);
        }
        self.give_av1(surface, time);
    }

    fn give_av1(&mut self, surface: Arc<Surface>, time: i64) {
        let Way::Av1(p) = &self.way else { return };
        let said = p.sequence_header();
        let shape = Shape {
            size: surface.size,
            matrix: Matrix::named(said.map_or(2, |s| s.mtrx), surface.size),
            full: said.is_some_and(|s| s.color_range != 0),
        };
        self.ready.push_back(Done {
            time,
            shape,
            surface,
        });
    }

    fn one_av1(
        &mut self,
        h: &FrameHeader,
        tiles: &[(usize, u32, u32)],
        bytes: &[u8],
        time: i64,
    ) -> Result<()> {
        let Way::Av1(p) = &self.way else {
            return Ok(());
        };
        let Some(s) = p.sequence_header().cloned() else {
            return Ok(());
        };
        let size = (h.width[1].max(0) as u32, h.height.max(0) as u32);
        let (cols, rows) = (h.tiling.cols as usize, h.tiling.rows as usize);
        if size.0 == 0 || size.1 == 0 || tiles.len() != cols * rows {
            return Ok(());
        }
        // Only what all cards know: the main profile.
        if s.profile != 0 || s.hbd > 1 {
            return Err(E_FAIL.into());
        }
        let ten = s.hbd == 1;
        let whole = matches!(h.frame_type, FrameType::Key | FrameType::Intra);
        let most = (s.max_width.max(1) as u32, s.max_height.max(1) as u32);
        let needs = (size.0.max(most.0), size.1.max(most.1));
        let profile = D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0;
        let room = self.room(profile, needs, 128, ten, h.frame_type == FrameType::Key)?;
        let slot = |i: usize| h.refidx[i].max(0) as usize & 7;
        if !whole && (0..7).any(|i| self.kept(slot(i), &room).is_none()) {
            return Ok(());
        }
        let to = room.place(size).ok_or(E_FAIL)?;

        let widths = |start: &[u16]| -> [u16; 64] {
            std::array::from_fn(|i| match start.get(i..i + 2) {
                Some([a, b]) => b.saturating_sub(*a),
                _ => 0,
            })
        };
        let t = &h.tiling;
        let restores = |k: RestorationType| match k {
            RestorationType::None => 0,
            RestorationType::Wiener => 1,
            RestorationType::Sgrproj => 2,
            RestorationType::Switchable => 3,
        };
        let any = h.restoration.kind.iter().any(|k| restores(*k) != 0);
        let unit = |n: usize| {
            if any {
                h.restoration.unit_size[n] as u16
            } else {
                3
            }
        };
        let mode = match h.txfm_mode {
            TxfmMode::FourByFour => 0u32,
            TxfmMode::Largest => 1,
            TxfmMode::Switchable => 2,
        };
        let kind = match h.frame_type {
            FrameType::Key => 0u32,
            FrameType::Inter => 1,
            FrameType::Intra => 2,
            FrameType::Switch => 3,
        };
        // Four bits and two, the other way round.
        let strength = |v: u8| v.rotate_right(2);
        let (g, l) = (&h.segmentation, &h.loopfilter);
        let refs = std::array::from_fn(|i| {
            let from = self.kept(slot(i), &room).filter(|_| !whole);
            let m = &h.gmv[i];
            let kind = match m.kind {
                _ if whole => 0,
                WarpedMotionType::Identity => 0,
                WarpedMotionType::Translation => 1,
                WarpedMotionType::RotZoom => 2,
                WarpedMotionType::Affine => 3,
            };
            Av1Ref {
                width: from.map_or(0, |f| f.size.0),
                height: from.map_or(0, |f| f.size.1),
                motion: match whole {
                    true => [0, 0, 0x10000, 0, 0, 0x10000],
                    false => m.matrix,
                },
                flags: (kind > 1 && motion_invalid(m)) as u8 | kind << 1,
                index: from.map_or(0xff, |_| slot(i) as u8),
                reserved: 0,
            }
        });
        let (mut mask, mut values) = ([0; 8], [[0; 8]; 8]);
        for (i, d) in g.seg_data.d.iter().enumerate().filter(|_| g.enabled) {
            let all = [
                d.delta_q,
                d.delta_lf_y_v.into(),
                d.delta_lf_y_h.into(),
                d.delta_lf_u.into(),
                d.delta_lf_v.into(),
                d.reference.max(0).into(),
            ];
            let on = |n: usize| (all[n] != 0, n as u32);
            let said = [(d.reference >= 0, 5), (d.skip, 6), (d.globalmv, 7)];
            mask[i] = (flags(&[0, 1, 2, 3, 4].map(on)) | flags(&said)) as u8;
            // The last one that counts may hold only zeros, but it has to count.
            if mask[i] == 0 && i as i8 == g.seg_data.last_active_segid {
                mask[i] = 1;
            }
            values[i][..6].copy_from_slice(&all);
        }
        let says = Av1Picture {
            width: size.0,
            height: size.1,
            max_width: most.0,
            max_height: most.1,
            current: to.place as u8,
            superres: match h.super_res.enabled {
                true => h.super_res.width_scale_denominator,
                false => 8,
            },
            bits: if ten { 10 } else { 8 },
            profile: s.profile,
            tiles: Av1Tiles {
                cols: t.cols,
                rows: t.rows,
                context_update: t.update,
                widths: widths(&t.col_start_sb[..=cols]),
                heights: widths(&t.row_start_sb[..=rows]),
            },
            coding: mode << 22
                | flags(&[
                    (s.sb128, 0),
                    (s.intra_edge_filter, 1),
                    (s.inter_intra, 2),
                    (s.masked_compound, 3),
                    (h.warp_motion, 4),
                    (s.dual_filter, 5),
                    (s.jnt_comp, 6),
                    (h.allow_screen_content_tools, 7),
                    (h.force_integer_mv, 8),
                    (s.cdef, 9),
                    (s.restoration, 10),
                    (h.allow_intrabc, 12),
                    (h.hp, 13),
                    (h.switchable_motion_mode, 14),
                    (s.filter_intra, 15),
                    (!h.refresh_context, 16),
                    (h.disable_cdf_update, 17),
                    (h.switchable_comp_refs, 18),
                    (h.skip_mode_enabled, 19),
                    (h.reduced_txtp_set, 20),
                    (h.super_res.enabled, 21),
                    (h.use_ref_frame_mvs, 24),
                    (s.ref_frame_mvs, 25),
                    (true, 26),
                ]),
            format: (kind
                | flags(&[
                    (h.show_frame, 2),
                    (h.showable_frame, 3),
                    (true, 4),
                    (true, 5),
                    (s.layout == PixelLayout::I400, 6),
                ])) as u8,
            primary_ref: h.primary_ref_frame,
            order_hint: h.frame_offset,
            order_hint_bits: s.order_hint_n_bits,
            refs,
            map: std::array::from_fn(|i| self.kept(i, &room).map_or(0xff, |s| s.place as u8)),
            filter: Av1Filter {
                level: l.level_y,
                level_u: l.level_u,
                level_v: l.level_v,
                sharpness: l.sharpness,
                flags: flags(&[
                    (l.mode_ref_delta_enabled, 0),
                    (l.mode_ref_delta_update, 1),
                    (h.delta.lf_multi, 2),
                    (h.delta.lf_present, 3),
                ]) as u8,
                ref_deltas: l.mode_ref_deltas.ref_delta,
                mode_deltas: l.mode_ref_deltas.mode_delta,
                delta_res: h.delta.lf_res_log2,
                restoration: h.restoration.kind.map(restores),
                restoration_size: [unit(0), unit(1), unit(1)],
                reserved: 0,
            },
            quant: Av1Quant {
                flags: h.delta.q_present as u8 | h.delta.q_res_log2 << 1,
                base: h.quant.yac,
                deltas: [
                    h.quant.ydc_delta,
                    h.quant.udc_delta,
                    h.quant.vdc_delta,
                    h.quant.uac_delta,
                    h.quant.vac_delta,
                ],
                matrix: match h.quant.qm {
                    true => [h.quant.qm_y, h.quant.qm_u, h.quant.qm_v],
                    false => [0xff; 3],
                },
                reserved: 0,
            },
            cdef: Av1Cdef {
                flags: h.cdef.damping.saturating_sub(3) & 3 | h.cdef.n_bits << 2,
                y: h.cdef.y_strength.map(strength),
                uv: h.cdef.uv_strength.map(strength),
            },
            interp_filter: h.subpel_filter_mode as u8,
            segments: Av1Segments {
                flags: flags(&[
                    (g.enabled, 0),
                    (g.update_map, 1),
                    (g.update_data, 2),
                    (g.temporal, 3),
                ]) as u8,
                reserved: [0; 3],
                mask,
                data: values,
            },
            grain: Av1Grain([0; 79]),
            reserved: 0,
            report: 0,
        };
        let mut list: Vec<_> = tiles
            .iter()
            .map(|(n, at, long)| Av1Tile {
                at: *at,
                long: *long,
                row: (n / cols) as u16,
                column: (n % cols) as u16,
                reserved: 0,
                anchor: 0xff,
                reserved8: 0,
            })
            .collect();
        list.sort_by_key(|t| (t.row, t.column));
        self.decode(&to, &says, &list, bytes)?;
        self.keep(&to, h.refresh_frame_flags as u32);
        if h.show_frame {
            self.give_av1(to, time);
        }
        Ok(())
    }
}

// What the C compiler says about `dxva.h`: sizes, and where things begin.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<Vp9Slice>() == 10 && size_of::<Av1Tile>() == 16);
    assert!(size_of::<Vp9Picture>() == 208 && offset_of!(Vp9Picture, refs) == 88);
    assert!(offset_of!(Vp9Picture, segments) == 109 && offset_of!(Vp9Picture, report) == 204);
    assert!(size_of::<Av1Picture>() == 912 && offset_of!(Av1Picture, refs) == 288);
    assert!(offset_of!(Av1Picture, filter) == 548 && offset_of!(Av1Picture, quant) == 576);
    assert!(offset_of!(Av1Picture, cdef) == 588 && offset_of!(Av1Picture, segments) == 606);
    assert!(offset_of!(Av1Picture, grain) == 746 && offset_of!(Av1Picture, report) == 908);
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::soft::Soft;
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

    /// The packets of the picture in a WebM, MKV or IVF file.
    fn packets(data: &[u8]) -> Vec<&[u8]> {
        fn number(data: &[u8], at: &mut usize, keep: bool) -> Option<u64> {
            let first = *data.get(*at)?;
            let long = first.leading_zeros() as usize + 1;
            let bytes = data.get(*at..*at + long.min(8))?;
            let mut v = bytes.iter().fold(0, |a, b| a << 8 | *b as u64);
            if !keep {
                let all = (1u64 << (7 * long)) - 1;
                v &= all;
                if v == all {
                    v = u64::MAX; // the length is not known: until the end
                }
            }
            *at += long;
            Some(v)
        }
        let (mut at, mut all, mut track, mut film) = (0, vec![], 0, 0);
        if data.starts_with(b"DKIF") {
            at = 32;
            while let Some(head) = data.get(at..at + 12) {
                let long = u32::from_le_bytes(head[..4].try_into().unwrap()) as usize;
                all.push(&data[at + 12..at + 12 + long]);
                at += 12 + long;
            }
            return all;
        }
        while at < data.len() {
            let Some(id) = number(data, &mut at, true) else {
                break;
            };
            let Some(long) = number(data, &mut at, false) else {
                break;
            };
            // Segment, Cluster, BlockGroup, Tracks, TrackEntry: look inside.
            if matches!(id, 0x18538067 | 0x1F43B675 | 0xA0 | 0x1654AE6B | 0xAE) {
                continue;
            }
            let end = at.saturating_add(long as usize).min(data.len());
            match id {
                0xD7 => track = data[at],
                0x83 if data[at] == 1 => film = track,
                0xA3 | 0xA1 if data[at] & 0x7f == film => all.push(&data[at + 4..end]),
                _ => {}
            }
            at = end;
        }
        all
    }

    /// What is seen of a picture on the card, as NV12 (or P010).
    fn bytes(device: &ID3D11Device, d: &Done) -> Vec<u8> {
        // SAFETY: the memory is mapped while it is read, with the size that was asked for.
        unsafe {
            let mut like = D3D11_TEXTURE2D_DESC::default();
            d.surface.room.texture.GetDesc(&mut like);
            like.ArraySize = 1;
            like.Usage = D3D11_USAGE_STAGING;
            like.BindFlags = 0;
            like.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut t = None;
            device.CreateTexture2D(&like, None, Some(&mut t)).unwrap();
            let (t, c) = (t.unwrap(), device.GetImmediateContext().unwrap());
            c.CopySubresourceRegion(
                &t,
                0,
                0,
                0,
                0,
                &d.surface.room.texture,
                d.surface.place,
                None,
            );
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            c.Map(&t, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
            let (w, h) = d.shape.even();
            let wide = w as usize * if d.surface.room.ten { 2 } else { 1 };
            let rows = (0..h).chain((0..h / 2).map(|y| like.Height + y));
            let mut all = vec![];
            for y in rows {
                let at = (m.pData as *const u8).add(y as usize * m.RowPitch as usize);
                all.extend_from_slice(std::slice::from_raw_parts(at, wide));
            }
            c.Unmap(&t, 0);
            all
        }
    }

    /// Every dot of every picture is the same, whether a card made it or the processor.
    /// THRUST_FILM=<a file> tries another film, THRUST_CARD=<part of its name> one card.
    #[test]
    fn the_card_makes_the_same_pictures() {
        let media = concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/tests/media/");
        let mut films = vec![
            (Kind::Vp9, format!("{media}vp9.webm")),
            (Kind::Av1, format!("{media}av1.webm")),
            (Kind::Vp9, format!("{media}hidden-vp9.ivf")),
            (Kind::Vp9, format!("{media}odd-vp9.ivf")),
            (Kind::Av1, format!("{media}hidden-av1.ivf")),
            (Kind::Av1, format!("{media}odd-av1.ivf")),
            (Kind::Av1, format!("{media}ten-av1.ivf")),
        ];
        if let Ok(f) = std::env::var("THRUST_FILM") {
            let av1 = f.contains("av1");
            films = vec![(if av1 { Kind::Av1 } else { Kind::Vp9 }, f)];
        }
        // SAFETY: plain calls; all pointers are to live values.
        let cards: Vec<_> = unsafe {
            let f: IDXGIFactory1 = CreateDXGIFactory1().unwrap();
            (0..).map_while(|n| f.EnumAdapters(n).ok()).collect()
        };
        for card in cards {
            let mut device = None;
            // SAFETY: see above.
            let name = unsafe {
                let flags = D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
                let _ = D3D11CreateDevice(
                    &card,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    HMODULE::default(),
                    flags,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    None,
                );
                String::from_utf16_lossy(&card.GetDesc().unwrap().Description)
            };
            let name = name.trim_end_matches('\0');
            if std::env::var("THRUST_CARD").is_ok_and(|c| !name.contains(&c)) {
                continue;
            }
            let Some(device) = device else {
                println!("{name}: nothing for films");
                continue;
            };
            'films: for (kind, film) in &films {
                let Some(mut hard) = Hard::new(*kind, &device) else {
                    println!("{name}: no {kind:?}");
                    continue;
                };
                let file = std::fs::read(film).unwrap();
                let mut soft = Soft::new(*kind).unwrap();
                let (mut mine, mut theirs) = (VecDeque::new(), VecDeque::new());
                let (mut seen, mut spent) = (0, Duration::ZERO);
                let all = packets(&file);
                assert!(all.len() > 10, "{film} has no pictures");
                for (n, p) in all.iter().enumerate() {
                    let began = Instant::now();
                    let done = hard.push(p, n as i64);
                    if n == 0 && done.is_err() {
                        // Too small for it. The player takes the processor then.
                        println!("{name}: not this {kind:?}");
                        continue 'films;
                    }
                    done.unwrap();
                    spent += began.elapsed();
                    soft.lag.behind = 0.0; // however slow this computer is
                    soft.push(p, n as i64);
                    if n + 1 == all.len() {
                        soft.drain();
                    }
                    while let Some(d) = hard.ready().pop_front() {
                        theirs.push_back((d.time, d.shape, bytes(&device, &d), d.surface.room.ten));
                    }
                    while let Some(p) = soft.next() {
                        mine.push_back((p.time, p.shape, p.data));
                    }
                    while !mine.is_empty() && !theirs.is_empty() {
                        let (a, b) = (mine.pop_front().unwrap(), theirs.pop_front().unwrap());
                        assert_eq!((a.0, a.1), (b.0, b.1), "{name}: {film}");
                        // A last column or row may be there only to fill the memory.
                        let (w, h) = a.1.even();
                        let shown = |i: usize| {
                            let (x, y) = (i as u32 % w, i as u32 / w);
                            y >= h || (x < a.1.size.0 && y < a.1.size.1)
                        };
                        // Ten bits: ours were made eight, with a little dither.
                        let (step, most) = if b.3 { (2, 1) } else { (1, 0) };
                        let b = b.2.chunks(step).map(|b| b[step - 1]);
                        let off = a.2.iter().zip(b).enumerate();
                        let off = off.filter(|(i, (a, b))| shown(*i) && a.abs_diff(*b) > most);
                        let off = off.count();
                        let of = a.2.len();
                        assert!(
                            off == 0,
                            "{name}: {film} picture {seen}: {off} of {of} differ"
                        );
                        seen += 1;
                    }
                }
                assert!(
                    mine.is_empty() && theirs.is_empty(),
                    "{name}: {film}: not as many"
                );
                println!("{name}: {seen} pictures of {kind:?} are the same, {spent:?}");
            }
        }
    }
}

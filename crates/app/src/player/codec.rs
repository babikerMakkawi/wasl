//! Gives the player of Windows our own decoders for VP9 and AV1 (`soft.rs`). Windows opens
//! those files and plays their sound, but the decoder for the picture has to be bought or
//! fetched from its shop. The graphics card works them out where it can (`hard.rs`). Ours live in this process only; nothing is written to the computer.

use crate::player::hard::{Hard, Surface};
use crate::player::soft::{Kind, Matrix, Shape, Soft};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use windows::Win32::Foundation::{BOOL, E_NOTIMPL, E_POINTER};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoTaskMemFree, IClassFactory, IClassFactory_Impl};
use windows::core::{Error, GUID, IUnknown, Interface, Result, implement, w};

const KINDS: [(GUID, Kind); 2] = [
    (MFVideoFormat_VP90, Kind::Vp9),
    (MFVideoFormat_AV1, Kind::Av1),
];

fn video(subtype: GUID) -> MFT_REGISTER_TYPE_INFO {
    MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: subtype,
    }
}

/// As long as this lives, the player of this process knows our decoders.
pub struct Offer {
    make: Option<IClassFactory>,
    slow: Arc<AtomicBool>,
}

impl Offer {
    /// Media Foundation has to be started.
    pub fn new() -> Self {
        // A decoder that this computer has already was made for its card.
        let missing = KINDS.iter().filter(|k| !installed(k.0));
        let missing: Vec<_> = missing.map(|k| video(k.0)).collect();
        let slow = Arc::new(AtomicBool::new(false));
        if missing.is_empty() {
            return Offer { make: None, slow };
        }
        let make: IClassFactory = Make(slow.clone()).into();
        // SAFETY: all pointers are to live values.
        let r = unsafe {
            MFTRegisterLocal(
                &make,
                &MFT_CATEGORY_VIDEO_DECODER,
                w!("Thrust"),
                0,
                Some(&missing),
                Some(&[video(MFVideoFormat_NV12), video(MFVideoFormat_P010)]),
            )
        };
        Offer {
            make: r.is_ok().then_some(make),
            slow,
        }
    }

    /// The computer is too slow for this film.
    pub fn slow(&self) -> bool {
        self.slow.load(Relaxed)
    }
}

impl Drop for Offer {
    fn drop(&mut self) {
        if let Some(make) = &self.make {
            // SAFETY: it is the one that was registered.
            let _ = unsafe { MFTUnregisterLocal(make) };
        }
    }
}

/// Does Windows have a decoder for it? (Not one of ours: those are not asked for.)
fn installed(kind: GUID) -> bool {
    let (mut all, mut n) = (std::ptr::null_mut(), 0);
    let flags = MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_HARDWARE;
    // SAFETY: the list is ours after the call: each entry is dropped, then its memory.
    unsafe {
        let from = video(kind);
        let category = MFT_CATEGORY_VIDEO_DECODER;
        if MFTEnumEx(category, flags, Some(&from), None, &mut all, &mut n).is_err() {
            return false;
        }
        for i in 0..n as usize {
            drop(all.add(i).read());
        }
        CoTaskMemFree(Some(all as *const c_void));
    }
    n > 0
}

#[implement(IClassFactory)]
struct Make(Arc<AtomicBool>);

#[allow(non_snake_case)]
impl IClassFactory_Impl for Make_Impl {
    fn CreateInstance(
        &self,
        _: Option<&IUnknown>,
        id: *const GUID,
        to: *mut *mut c_void,
    ) -> Result<()> {
        // SAFETY: Windows gives the address for the answer.
        unsafe {
            let mut a = None;
            MFCreateAttributes(&mut a, 1)?;
            let says: IMFAttributes = a.ok_or(E_POINTER)?;
            says.SetUINT32(&MF_SA_D3D11_AWARE, 1)?;
            let new: IMFTransform = Decoder {
                state: Mutex::default(),
                says,
                slow: self.0.clone(),
            }
            .into();
            new.query(id, to).ok()
        }
    }
    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct State {
    kind: Option<Kind>,
    soft: Option<Soft>,
    hard: Option<Hard>,
    input: Option<IMFMediaType>,
    output: Option<IMFMediaType>,
    /// What the output was described as.
    said: Option<Form>,
    device: Option<ID3D11Device>,
    /// How much Windows wants to be left out, and how simple the rest may be.
    drop: i32,
    level: i32,
    /// The time from one picture to the next, if a picture does not say its own.
    gap: i64,
}

/// What Windows has to know about a picture.
#[derive(Clone, Copy, PartialEq)]
struct Form {
    shape: Shape,
    /// The size in memory.
    held: (u32, u32),
    ten: bool,
}

impl Form {
    fn plain(shape: Shape) -> Self {
        Form {
            held: shape.even(),
            shape,
            ten: false,
        }
    }
    /// Bytes of a picture.
    fn long(&self) -> u32 {
        self.held.0 * self.held.1 * 3 / 2 * (1 + self.ten as u32)
    }
    fn format(&self) -> GUID {
        match self.ten {
            true => MFVideoFormat_P010,
            false => MFVideoFormat_NV12,
        }
    }
}

/// Holds a place on the card for as long as Windows needs the picture there.
#[implement(IMFMediaEngineNotify)]
struct Held {
    _surface: Arc<Surface>,
}
impl IMFMediaEngineNotify_Impl for Held_Impl {
    fn EventNotify(&self, _: u32, _: usize, _: u32) -> Result<()> {
        Ok(())
    }
}
/// The name under which a picture carries it.
const HELD: GUID = GUID::from_u128(0x2f1c0f0e_6b0a_4d0c_9a3e_7a5b9d1c4e11);

// SAFETY: the state is only used while it is locked, and a device that is protected for many
// threads may go from one to another (`graphics` in `cinema.rs` protects it).
unsafe impl Send for State {}

/// One decoder as the player of Windows wants it.
#[implement(IMFTransform, IMFQualityAdvise)]
struct Decoder {
    state: Mutex<State>,
    says: IMFAttributes,
    slow: Arc<AtomicBool>,
}

impl State {
    /// The pictures we give, in the words of Windows.
    fn describe(&self) -> Result<IMFMediaType> {
        let no = || Error::from(MF_E_TRANSFORM_TYPE_NOT_SET);
        let (input, form) = (
            self.input.as_ref().ok_or_else(no)?,
            self.said.ok_or_else(no)?,
        );
        let (shape, (w, h)) = (form.shape, form.held);
        // SAFETY: all pointers are to live values.
        unsafe {
            let t = MFCreateMediaType()?;
            input.CopyAllItems(&t)?;
            let _ = t.DeleteItem(&MF_MT_USER_DATA);
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &form.format())?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, (w as u64) << 32 | h as u64)?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            t.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            t.SetUINT32(&MF_MT_FIXED_SIZE_SAMPLES, 1)?;
            t.SetUINT32(&MF_MT_SAMPLE_SIZE, form.long())?;
            t.SetUINT32(&MF_MT_DEFAULT_STRIDE, w * (1 + form.ten as u32))?;
            let matrix = match shape.matrix {
                Matrix::Bt601 => MFVideoTransferMatrix_BT601,
                Matrix::Bt709 => MFVideoTransferMatrix_BT709,
                Matrix::Bt2020 => MFVideoTransferMatrix_BT2020_10,
            };
            t.SetUINT32(&MF_MT_YUV_MATRIX, matrix.0 as u32)?;
            let range = match shape.full {
                true => MFNominalRange_0_255,
                false => MFNominalRange_16_235,
            };
            t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, range.0 as u32)?;
            if (w, h) != shape.size {
                // What is beyond is there only because the memory needs it.
                let part = MFVideoArea {
                    Area: windows::Win32::Foundation::SIZE {
                        cx: shape.size.0 as i32,
                        cy: shape.size.1 as i32,
                    },
                    ..Default::default()
                };
                let bytes = std::slice::from_raw_parts(
                    (&raw const part).cast::<u8>(),
                    size_of::<MFVideoArea>(),
                );
                t.SetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes)?;
                t.SetBlob(&MF_MT_GEOMETRIC_APERTURE, bytes)?;
            }
            Ok(t)
        }
    }

    /// A picture for Windows: on the card if it has one, else in plain memory.
    fn sample(&self, data: &[u8], shape: Shape) -> Result<IMFSample> {
        let (w, h) = shape.even();
        let long = w * h * 3 / 2;
        // SAFETY: `data` is as long as the description says: `nv12` in `soft.rs` made it.
        unsafe {
            let buffer = match &self.device {
                Some(device) => {
                    let like = D3D11_TEXTURE2D_DESC {
                        Width: w,
                        Height: h,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_NV12,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: (D3D11_BIND_DECODER.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                        ..Default::default()
                    };
                    let from = D3D11_SUBRESOURCE_DATA {
                        pSysMem: data.as_ptr().cast(),
                        SysMemPitch: w,
                        SysMemSlicePitch: 0,
                    };
                    let mut t = None;
                    device.CreateTexture2D(&like, Some(&from), Some(&mut t))?;
                    let t = t.ok_or(E_POINTER)?;
                    MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, &t, 0, BOOL(0))?
                }
                None => {
                    let b = MFCreateMemoryBuffer(long)?;
                    let mut to = std::ptr::null_mut();
                    b.Lock(&mut to, None, None)?;
                    to.copy_from_nonoverlapping(data.as_ptr(), data.len().min(long as usize));
                    b.Unlock()?;
                    b
                }
            };
            buffer.SetCurrentLength(long)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&buffer)?;
            Ok(s)
        }
    }
}

impl State {
    /// The next picture, and what has to be known to show it.
    fn peek(&mut self) -> Option<Form> {
        if let Some(d) = self.hard.as_mut().and_then(|h| h.ready().front()) {
            return Some(Form {
                shape: d.shape,
                held: d.surface.room.held,
                ten: d.surface.room.ten,
            });
        }
        self.soft.as_ref()?.peek().map(Form::plain)
    }

    fn next(&mut self, long: u32) -> Result<IMFSample> {
        if let Some(d) = self.hard.as_mut().and_then(|h| h.ready().pop_front()) {
            let room = d.surface.room.clone();
            // SAFETY: plain calls on live values. The place stays ours until the buffer goes.
            unsafe {
                let t: &ID3D11Texture2D = &room.texture;
                let place = d.surface.place;
                let b = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, t, place, BOOL(0))?;
                b.SetCurrentLength(long)?;
                let held: IMFMediaEngineNotify = Held {
                    _surface: d.surface,
                }
                .into();
                b.cast::<IMFDXGIBuffer>()?.SetUnknown(&HELD, &held)?;
                let s = MFCreateSample()?;
                s.AddBuffer(&b)?;
                s.SetSampleTime(d.time)?;
                return Ok(s);
            }
        }
        let d = self.soft.as_mut().ok_or(MF_E_TRANSFORM_NEED_MORE_INPUT)?;
        let p = d.next().ok_or(MF_E_TRANSFORM_NEED_MORE_INPUT)?;
        let s = self.sample(&p.data, p.shape)?;
        // SAFETY: a plain call on a live value.
        unsafe { s.SetSampleTime(p.time)? };
        if let Some(d) = &mut self.soft {
            d.done(p);
        }
        Ok(s)
    }

    /// A packet of the film. False: nobody can read it.
    fn push(&mut self, data: &[u8], time: i64) -> bool {
        if let Some(h) = &mut self.hard {
            if h.push(data, time).is_ok() {
                return true;
            }
            // The card does not do this film, or gave up. The processor goes on, from the
            // next whole picture at the latest.
            self.hard = None;
            self.soft = None;
        }
        if self.soft.is_none() {
            self.soft = self.kind.and_then(Soft::new);
        }
        self.soft.as_mut().is_some_and(|s| s.push(data, time))
    }
}

impl Decoder {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Windows tells here that the pictures come too late.
#[allow(non_snake_case)]
impl IMFQualityAdvise_Impl for Decoder_Impl {
    fn SetDropMode(&self, mode: MF_QUALITY_DROP_MODE) -> Result<()> {
        let mut s = self.state();
        if mode.0 > s.drop
            && let Some(d) = &mut s.soft
        {
            d.late();
        }
        s.drop = mode.0;
        Ok(())
    }
    fn SetQualityLevel(&self, level: MF_QUALITY_LEVEL) -> Result<()> {
        self.state().level = level.0;
        Ok(())
    }
    fn GetDropMode(&self) -> Result<MF_QUALITY_DROP_MODE> {
        Ok(MF_QUALITY_DROP_MODE(self.state().drop))
    }
    fn GetQualityLevel(&self) -> Result<MF_QUALITY_LEVEL> {
        Ok(MF_QUALITY_LEVEL(self.state().level))
    }
    fn DropTime(&self, _: i64) -> Result<()> {
        Err(MF_E_DROPTIME_NOT_SUPPORTED.into())
    }
}

const ONLY_TEST: u32 = MFT_SET_TYPE_TEST_ONLY.0 as u32;

#[allow(non_snake_case)]
impl IMFTransform_Impl for Decoder_Impl {
    fn GetStreamLimits(&self, a: *mut u32, b: *mut u32, c: *mut u32, d: *mut u32) -> Result<()> {
        // SAFETY: Windows gives the addresses for the answers; so it is in all of these.
        unsafe { (*a, *b, *c, *d) = (1, 1, 1, 1) };
        Ok(())
    }
    fn GetStreamCount(&self, a: *mut u32, b: *mut u32) -> Result<()> {
        // SAFETY: see above.
        unsafe { (*a, *b) = (1, 1) };
        Ok(())
    }
    fn GetStreamIDs(&self, _: u32, _: *mut u32, _: u32, _: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetInputStreamInfo(&self, _: u32, to: *mut MFT_INPUT_STREAM_INFO) -> Result<()> {
        let flags = MFT_INPUT_STREAM_WHOLE_SAMPLES.0 | MFT_INPUT_STREAM_SINGLE_SAMPLE_PER_BUFFER.0;
        // SAFETY: see above.
        unsafe {
            *to = MFT_INPUT_STREAM_INFO {
                dwFlags: flags as u32,
                ..Default::default()
            };
        }
        Ok(())
    }
    fn GetOutputStreamInfo(&self, _: u32) -> Result<MFT_OUTPUT_STREAM_INFO> {
        let long = self.state().said.map_or(0, |s| s.long());
        let flags = MFT_OUTPUT_STREAM_WHOLE_SAMPLES.0
            | MFT_OUTPUT_STREAM_SINGLE_SAMPLE_PER_BUFFER.0
            | MFT_OUTPUT_STREAM_FIXED_SAMPLE_SIZE.0
            | MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0;
        Ok(MFT_OUTPUT_STREAM_INFO {
            dwFlags: flags as u32,
            cbSize: long,
            cbAlignment: 0,
        })
    }
    fn GetAttributes(&self) -> Result<IMFAttributes> {
        Ok(self.says.clone())
    }
    fn GetInputStreamAttributes(&self, _: u32) -> Result<IMFAttributes> {
        Err(E_NOTIMPL.into())
    }
    fn GetOutputStreamAttributes(&self, _: u32) -> Result<IMFAttributes> {
        Err(E_NOTIMPL.into())
    }
    fn DeleteInputStream(&self, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn AddInputStreams(&self, _: u32, _: *const u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetInputAvailableType(&self, _: u32, n: u32) -> Result<IMFMediaType> {
        let kind = KINDS.get(n as usize).ok_or(MF_E_NO_MORE_TYPES)?;
        // SAFETY: plain calls on a value made here.
        unsafe {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &kind.0)?;
            Ok(t)
        }
    }
    fn GetOutputAvailableType(&self, _: u32, n: u32) -> Result<IMFMediaType> {
        match n {
            0 => self.state().describe(),
            _ => Err(MF_E_NO_MORE_TYPES.into()),
        }
    }
    fn SetInputType(&self, _: u32, t: Option<&IMFMediaType>, flags: u32) -> Result<()> {
        let mut s = self.state();
        let Some(t) = t else {
            (s.input, s.soft, s.hard, s.kind) = (None, None, None, None);
            return Ok(());
        };
        let wrong = || Error::from(MF_E_INVALIDMEDIATYPE);
        // SAFETY: plain questions to a live value.
        let (subtype, size, gap) = unsafe {
            let mut rate = t.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
            if rate >> 32 == 0 || rate as u32 == 0 {
                rate = 25 << 32 | 1;
            }
            (
                t.GetGUID(&MF_MT_SUBTYPE)?,
                t.GetUINT64(&MF_MT_FRAME_SIZE).map_err(|_| wrong())?,
                (10_000_000 * (rate as u32 as i64)) / (rate >> 32) as i64,
            )
        };
        let kind = KINDS.iter().find(|k| k.0 == subtype).ok_or_else(wrong)?.1;
        let size = ((size >> 32) as u32, size as u32);
        if size.0 == 0 || size.1 == 0 || size.0 > 16384 || size.1 > 16384 {
            return Err(wrong());
        }
        if flags & ONLY_TEST == 0 {
            (s.kind, s.soft) = (Some(kind), None);
            s.hard = s.device.as_ref().and_then(|d| Hard::new(kind, d));
            s.input = Some(t.clone());
            s.gap = gap;
            s.said = Some(Form::plain(Shape {
                size,
                matrix: Matrix::guess(size),
                full: false,
            }));
        }
        Ok(())
    }
    fn SetOutputType(&self, _: u32, t: Option<&IMFMediaType>, flags: u32) -> Result<()> {
        if let Some(t) = t {
            // SAFETY: a plain question to a live value.
            let kind = unsafe { t.GetGUID(&MF_MT_SUBTYPE)? };
            if kind != MFVideoFormat_NV12 && kind != MFVideoFormat_P010 {
                return Err(MF_E_INVALIDMEDIATYPE.into());
            }
        }
        if flags & ONLY_TEST == 0 {
            self.state().output = t.cloned();
        }
        Ok(())
    }
    fn GetInputCurrentType(&self, _: u32) -> Result<IMFMediaType> {
        let t = self.state().input.clone();
        t.ok_or(MF_E_TRANSFORM_TYPE_NOT_SET.into())
    }
    fn GetOutputCurrentType(&self, _: u32) -> Result<IMFMediaType> {
        let t = self.state().output.clone();
        t.ok_or(MF_E_TRANSFORM_TYPE_NOT_SET.into())
    }
    fn GetInputStatus(&self, _: u32) -> Result<u32> {
        let free = self.state().peek().is_none();
        Ok(if free {
            MFT_INPUT_STATUS_ACCEPT_DATA.0 as u32
        } else {
            0
        })
    }
    fn GetOutputStatus(&self) -> Result<u32> {
        let ready = self.state().peek().is_some();
        Ok(if ready {
            MFT_OUTPUT_STATUS_SAMPLE_READY.0 as u32
        } else {
            0
        })
    }
    fn SetOutputBounds(&self, _: i64, _: i64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn ProcessEvent(&self, _: u32, _: Option<&IMFMediaEvent>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn ProcessMessage(&self, what: MFT_MESSAGE_TYPE, with: usize) -> Result<()> {
        let mut s = self.state();
        match what {
            MFT_MESSAGE_SET_D3D_MANAGER => {
                (s.device, s.hard) = (None, None);
                if with != 0 {
                    let raw = with as *mut c_void;
                    // SAFETY: the message comes with an object that lives during this call.
                    unsafe {
                        let m = IUnknown::from_raw_borrowed(&raw).ok_or(E_POINTER)?;
                        let m: IMFDXGIDeviceManager = m.cast()?;
                        let h = m.OpenDeviceHandle()?;
                        let mut d: Option<ID3D11Device> = None;
                        let r = m.GetVideoService(h, &ID3D11Device::IID, (&raw mut d).cast());
                        let _ = m.CloseDeviceHandle(h);
                        r?;
                        s.hard = s.kind.zip(d.as_ref()).and_then(|(k, d)| Hard::new(k, d));
                        s.device = d;
                    }
                }
            }
            MFT_MESSAGE_COMMAND_FLUSH => {
                if let Some(d) = &mut s.soft {
                    d.flush();
                }
                if let Some(d) = &mut s.hard {
                    d.flush();
                }
            }
            MFT_MESSAGE_COMMAND_DRAIN => {
                if let Some(d) = &mut s.soft {
                    d.drain();
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn ProcessInput(&self, _: u32, sample: Option<&IMFSample>, _: u32) -> Result<()> {
        let mut s = self.state();
        let sample = sample.ok_or(E_POINTER)?;
        if s.kind.is_none() {
            return Err(MF_E_TRANSFORM_TYPE_NOT_SET.into());
        }
        if s.peek().is_some() {
            return Err(MF_E_NOTACCEPTING.into());
        }
        // SAFETY: the memory is locked while it is read.
        let fine = unsafe {
            let time = sample.GetSampleTime().unwrap_or(0);
            let b = sample.ConvertToContiguousBuffer()?;
            let (mut at, mut long) = (std::ptr::null_mut(), 0);
            b.Lock(&mut at, None, Some(&mut long))?;
            let fine = at.is_null() || s.push(std::slice::from_raw_parts(at, long as usize), time);
            b.Unlock()?;
            fine
        };
        if s.soft.as_ref().is_some_and(|d| d.slow()) {
            self.slow.store(true, Relaxed);
        }
        fine.then_some(()).ok_or(MF_E_INVALID_STREAM_DATA.into())
    }

    fn ProcessOutput(
        &self,
        _: u32,
        _: u32,
        to: *mut MFT_OUTPUT_DATA_BUFFER,
        status: *mut u32,
    ) -> Result<()> {
        let mut s = self.state();
        let form = s.peek().ok_or(MF_E_TRANSFORM_NEED_MORE_INPUT)?;
        // SAFETY: Windows gives the addresses for the answers.
        unsafe {
            *status = 0;
            if s.said != Some(form) {
                // It is not what the file said. Windows asks for the new description now.
                s.said = Some(form);
                (*to).dwStatus = MFT_OUTPUT_DATA_BUFFER_FORMAT_CHANGE.0 as u32;
                return Err(MF_E_TRANSFORM_STREAM_CHANGE.into());
            }
            let new = s.next(form.long())?;
            new.SetSampleDuration(s.gap)?;
            (*to).dwStatus = 0;
            (*to).pSample = std::mem::ManuallyDrop::new(Some(new));
        }
        Ok(())
    }
}

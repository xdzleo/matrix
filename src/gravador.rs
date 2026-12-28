//! A GRAVAÇÃO DO JOGO SEM O FFMPEG: a captura do Windows, o codificador da placa de vídeo e o som do jogo, num
//! processo nosso (`vitrine.exe --gravar`), que `game_capture` abre e fecha como abria o ffmpeg: o `q` na
//! entrada termina o arquivo, e se o Matrix cair ele vai junto. Processo à parte porque um tropeço do driver de
//! vídeo não pode levar o Matrix nem o jogo.
//!
//! O QUADRO NÃO PASSA PELA MEMÓRIA DO PC. A textura que o Windows entrega vira NV12 na própria placa (BT.709), e
//! dali vai ao codificador dela. Só o vídeo pronto desce, e vai direto ao arquivo (`gravador_mkv`).
//!
//! A HORA DE CADA COISA é a do Windows (QPC): a do quadro, dita por quem compõe a tela, e a do som, dita pela
//! placa de som. Imagem e som começam juntos sem ninguém adivinhar atraso.
//!
//! SEM PLACA QUE CODIFIQUE, ou com qualquer erro antes do primeiro quadro, sai sem deixar arquivo, e quem
//! chamou grava com o ffmpeg.
use crate::gravador_mkv::{self as mkv, Faixas, Mkv, AUDIO, VIDEO};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{Error, Interface, Result, GUID, VARIANT};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::{Common::*, *};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::WinRT::{Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop};

/// `vitrine.exe --gravar <janela> <processo do jogo> <arquivo>`
pub const ARG: &str = "--gravar";
/// Quadros por segundo, no máximo.
const TAXA: i64 = 60;
const QUADRO: i64 = 10_000_000 / TAXA;
/// Quanto um lado espera o outro (imagem parada, som em silêncio) antes de o arquivo seguir sem ele.
const FOLGA: i64 = 5_000_000;
const ESPERA: usize = 6;

/// A qualidade pedida ao codificador, de 0 a 100: ver as medidas em `gravador_testes`.
pub const QUALIDADE: u32 = 70;

/// Os objetos daqui são de uso livre entre threads (a placa é protegida, e o codificador é assíncrono).
struct Livre<T>(T);
unsafe impl<T> Send for Livre<T> {}
unsafe impl<T> Sync for Livre<T> {}

enum Peca {
    Video { t: i64, chave: bool, dados: Vec<u8>, cabecalho: Option<Vec<u8>> },
    Som { t: i64, dados: Vec<u8> },
    FimDoVideo,
    Erro(String),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Conta {
    pub gravados: u32,
    pub perdidos: u32,
}

/* ------------------------------------------------------------------ */
/* A placa e o conversor                                              */
/* ------------------------------------------------------------------ */

pub struct Placa {
    pub dev: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
    luid: LUID,
}

impl Placa {
    pub unsafe fn nova(adaptador: Option<&IDXGIAdapter1>) -> Result<Self> {
        let (mut dev, mut ctx) = (None, None);
        let tipo = if adaptador.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_HARDWARE };
        let adaptador: Option<IDXGIAdapter> = adaptador.map(|a| a.cast()).transpose()?;
        D3D11CreateDevice(adaptador.as_ref(), tipo, None, D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx))?;
        let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.ok_or(E_FAIL)?, ctx.ok_or(E_FAIL)?);
        ctx.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
        let luid = dev.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc()?.AdapterLuid;
        Ok(Self { dev, ctx, luid })
    }

    /// A placa do monitor onde está a janela: é nela que o Windows compõe, e o quadro não troca de placa.
    unsafe fn da_janela(h: HWND) -> Result<(Self, i64)> {
        let monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let fabrica: IDXGIFactory1 = CreateDXGIFactory1()?;
        let mut a = 0;
        while let Ok(adaptador) = fabrica.EnumAdapters1(a) {
            a += 1;
            let mut s = 0;
            while let Ok(saida) = adaptador.EnumOutputs(s) {
                s += 1;
                if saida.GetDesc().is_ok_and(|d| d.Monitor == monitor) {
                    return Ok((Self::nova(Some(&adaptador))?, entre_quadros(monitor)));
                }
            }
        }
        Ok((Self::nova(None)?, entre_quadros(monitor)))
    }
}

/// O tempo entre dois quadros do monitor.
unsafe fn entre_quadros(m: HMONITOR) -> i64 {
    let mut i = MONITORINFOEXW::default();
    i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut d = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let hz = if GetMonitorInfoW(m, &mut i as *mut _ as *mut MONITORINFO).as_bool() && EnumDisplaySettingsW(windows::core::PCWSTR(i.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut d).as_bool() { d.dmDisplayFrequency } else { 60 };
    10_000_000 / hz.clamp(24, 1000) as i64
}

/// De BGRA, do tamanho que vier, para o NV12 do vídeo: o tamanho do vídeo não muda no meio, e a janela que
/// mudou cabe nele sem deformar.
struct Conversor {
    dev: ID3D11VideoDevice,
    ctx: ID3D11VideoContext1,
    saida: (u32, u32),
    feito: Option<((u32, u32), ID3D11VideoProcessorEnumerator, ID3D11VideoProcessor)>,
}

impl Conversor {
    unsafe fn novo(p: &Placa, saida: (u32, u32)) -> Result<Self> {
        Ok(Self { dev: p.dev.cast()?, ctx: p.ctx.cast()?, saida, feito: None })
    }

    /// `util`: a parte da textura que tem imagem.
    unsafe fn passar(&mut self, de: &ID3D11Texture2D, util: (u32, u32), para: &ID3D11Texture2D, fatia: u32) -> Result<()> {
        if self.feito.as_ref().is_none_or(|f| f.0 != util) {
            let taxa = DXGI_RATIONAL { Numerator: TAXA as u32, Denominator: 1 };
            let e = self.dev.CreateVideoProcessorEnumerator(&D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, InputFrameRate: taxa, InputWidth: util.0, InputHeight: util.1,
                OutputFrameRate: taxa, OutputWidth: self.saida.0, OutputHeight: self.saida.1, Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            })?;
            let p = self.dev.CreateVideoProcessor(&e, 0)?;
            // Nada de melhorar a imagem por conta própria: a gravação é o que estava na tela.
            self.ctx.VideoProcessorSetStreamAutoProcessingMode(&p, 0, false);
            self.ctx.VideoProcessorSetStreamFrameFormat(&p, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            self.ctx.VideoProcessorSetStreamColorSpace1(&p, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            self.ctx.VideoProcessorSetOutputColorSpace1(&p, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
            let origem = RECT { left: 0, top: 0, right: util.0 as i32, bottom: util.1 as i32 };
            // Um ponto a menos num lado ímpar é cortado, e não espremido.
            let destino = caber(util, self.saida);
            let origem = if destino.1 { RECT { right: self.saida.0 as i32, bottom: self.saida.1 as i32, ..origem } } else { origem };
            self.ctx.VideoProcessorSetStreamSourceRect(&p, 0, true, Some(&origem));
            self.ctx.VideoProcessorSetStreamDestRect(&p, 0, true, Some(&destino.0));
            self.feito = Some((util, e, p));
        }
        let Some((_, e, p)) = &self.feito else { return Err(E_FAIL.into()) };
        let (mut entra, mut sai) = (None, None);
        self.dev.CreateVideoProcessorInputView(de, e, &D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC { FourCC: 0, ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D, Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 } } }, Some(&mut entra))?;
        self.dev.CreateVideoProcessorOutputView(para, e, &D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC { ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY, Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2DArray: D3D11_TEX2D_ARRAY_VPOV { MipSlice: 0, FirstArraySlice: fatia, ArraySize: 1 } } }, Some(&mut sai))?;
        let mut s = [D3D11_VIDEO_PROCESSOR_STREAM { Enable: true.into(), pInputSurface: std::mem::ManuallyDrop::new(entra), ..Default::default() }];
        let r = self.ctx.VideoProcessorBlt(p, sai.as_ref(), 0, &s);
        std::mem::ManuallyDrop::drop(&mut s[0].pInputSurface);
        r
    }
}

/// Onde a imagem fica no vídeo, e se é ponto por ponto.
fn caber(de: (u32, u32), em: (u32, u32)) -> (RECT, bool) {
    if (de.0 & !1, de.1 & !1) == em {
        return (RECT { left: 0, top: 0, right: em.0 as i32, bottom: em.1 as i32 }, true);
    }
    let e = (em.0 as f64 / de.0.max(1) as f64).min(em.1 as f64 / de.1.max(1) as f64);
    let par = |v: f64| (v / 2.0).round() as i32 * 2;
    let (w, h) = (par(de.0 as f64 * e).clamp(2, em.0 as i32), par(de.1 as f64 * e).clamp(2, em.1 as i32));
    let (x, y) = ((em.0 as i32 - w) / 4 * 2, (em.1 as i32 - h) / 4 * 2);
    (RECT { left: x, top: y, right: x + w, bottom: y + h }, false)
}

/* ------------------------------------------------------------------ */
/* O codificador da placa                                             */
/* ------------------------------------------------------------------ */

fn par(a: u32, b: u32) -> u64 { (a as u64) << 32 | b as u64 }

unsafe fn tipo_de_video(formato: &GUID, w: u32, h: u32) -> Result<IMFMediaType> {
    let t = MFCreateMediaType()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    t.SetGUID(&MF_MT_SUBTYPE, formato)?;
    t.SetUINT64(&MF_MT_FRAME_SIZE, par(w, h))?;
    t.SetUINT64(&MF_MT_FRAME_RATE, par(TAXA as u32, 1))?;
    t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, par(1, 1))?;
    t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
    t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
    t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
    t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
    Ok(t)
}

/// O primeiro codificador de H.264 (ou HEVC) desta placa.
unsafe fn da_placa(p: &Placa, hevc: bool) -> Result<IMFTransform> {
    let formato = |g| MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: g };
    let (entra, sai) = (formato(MFVideoFormat_NV12), formato(if hevc { MFVideoFormat_HEVC } else { MFVideoFormat_H264 }));
    let mut a = None;
    MFCreateAttributes(&mut a, 1)?;
    let a = a.ok_or(E_FAIL)?;
    a.SetBlob(&MFT_ENUM_ADAPTER_LUID, std::slice::from_raw_parts(&p.luid as *const _ as *const u8, size_of::<LUID>()))?;
    let (mut lista, mut n) = (std::ptr::null_mut(), 0);
    MFTEnum2(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER, Some(&entra), Some(&sai), &a, &mut lista, &mut n)?;
    let mut achado = Err(MF_E_TOPO_CODEC_NOT_FOUND.into());
    if !lista.is_null() {
        for i in std::slice::from_raw_parts_mut(lista, n as usize) {
            if let Some(i) = i.take().filter(|_| achado.is_err()) { achado = i.ActivateObject::<IMFTransform>(); }
        }
        CoTaskMemFree(Some(lista as *const _));
    }
    achado
}

/// O que está entre a captura e o codificador: ele diz quantos quadros aceita, e os que chegam antes esperam.
#[derive(Default)]
struct Fila {
    aceita: usize,
    espera: VecDeque<IMFSample>,
}

pub struct Codificador {
    mft: Livre<IMFTransform>,
    fila: Mutex<Fila>,
    conversor: Mutex<Conversor>,
    amostras: IMFVideoSampleAllocatorEx,
    pub hevc: bool,
    pub tamanho: (u32, u32),
    entrou: AtomicU32,
    perdeu: AtomicU32,
}
unsafe impl Send for Codificador {}
unsafe impl Sync for Codificador {}

impl Codificador {
    pub unsafe fn novo(p: &Placa, w: u32, h: u32, qualidade: u32) -> Result<Self> {
        let (w, h) = (w & !1, h & !1);
        if w < 2 || h < 2 { return Err(E_INVALIDARG.into()); }
        // O H.264 das placas vai até 4096 de lado; o monitor muito largo só cabe em HEVC.
        let hevc = w > 4096 || h > 4096;
        let mft = da_placa(p, hevc)?;
        mft.GetAttributes()?.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
        let (mut chave, mut gerente) = (0, None);
        MFCreateDXGIDeviceManager(&mut chave, &mut gerente)?;
        let gerente = gerente.ok_or(E_FAIL)?;
        gerente.ResetDevice(&p.dev, chave)?;
        mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, gerente.as_raw() as usize)?;
        let sai = tipo_de_video(if hevc { &MFVideoFormat_HEVC } else { &MFVideoFormat_H264 }, w, h)?;
        // Na qualidade fixa a taxa não manda; o Windows só não aceita o tipo sem uma.
        sai.SetUINT32(&MF_MT_AVG_BITRATE, 16_000_000)?;
        sai.SetUINT32(&MF_MT_MPEG2_PROFILE, if hevc { eAVEncH265VProfile_Main_420_8.0 } else { eAVEncH264VProfile_High.0 } as u32)?;
        if let Ok(api) = mft.cast::<ICodecAPI>() {
            let por = |g: &GUID, v: u32| if let Err(e) = api.SetValue(g, &VARIANT::from(v)) { if std::env::var_os("GRAVADOR_CONTA").is_some() { eprintln!("gravador: {g:?} recusado ({e})"); } };
            por(&CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_Quality.0 as u32);
            por(&CODECAPI_AVEncCommonQuality, qualidade);
            por(&CODECAPI_AVEncMPVGOPSize, 250);
            if let Some(v) = std::env::var("GRAV_QVS").ok().and_then(|v| v.parse().ok()) { por(&CODECAPI_AVEncCommonQualityVsSpeed, v); }
        }
        mft.SetOutputType(0, &sai, 0)?;
        let entra = tipo_de_video(&MFVideoFormat_NV12, w, h)?;
        mft.SetInputType(0, &entra, 0)?;
        let mut cru = std::ptr::null_mut();
        MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocatorEx::IID, &mut cru)?;
        let amostras = IMFVideoSampleAllocatorEx::from_raw(cru);
        amostras.SetDirectXManager(&gerente)?;
        let mut a = None;
        MFCreateAttributes(&mut a, 2)?;
        let a = a.ok_or(E_FAIL)?;
        a.SetUINT32(&MF_SA_D3D11_BINDFLAGS, (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_VIDEO_ENCODER.0) as u32)?;
        // Só as que o codificador usar de fato ocupam a memória da placa.
        amostras.InitializeSampleAllocatorEx(1, 24, &a, &entra)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        Ok(Self { mft: Livre(mft), fila: Default::default(), conversor: Mutex::new(Conversor::novo(p, (w, h))?), amostras, hevc, tamanho: (w, h), entrou: AtomicU32::new(0), perdeu: AtomicU32::new(0) })
    }

    fn fila(&self) -> std::sync::MutexGuard<'_, Fila> { self.fila.lock().unwrap_or_else(|e| e.into_inner()) }

    unsafe fn empurrar(&self, f: &mut Fila) -> Result<()> {
        while f.aceita > 0 {
            let Some(s) = f.espera.pop_front() else { break };
            self.mft.0.ProcessInput(0, &s, 0)?;
            f.aceita -= 1;
        }
        Ok(())
    }

    /// Um quadro da captura, com a hora dele.
    pub unsafe fn quadro(&self, t: &ID3D11Texture2D, util: (u32, u32), hora: i64) -> Result<()> {
        // A placa não está dando conta: este quadro não entra, e o jogo não espera por ele.
        if self.fila().espera.len() >= ESPERA {
            self.perdeu.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        }
        let s = match self.amostras.AllocateSample() {
            Ok(s) => s,
            Err(e) if e.code() == MF_E_SAMPLEALLOCATOR_EMPTY => { self.perdeu.fetch_add(1, Ordering::Relaxed); return Ok(()); }
            Err(e) => return Err(e),
        };
        let b = s.GetBufferByIndex(0)?;
        let d: IMFDXGIBuffer = b.cast()?;
        let mut cru = std::ptr::null_mut();
        d.GetResource(&ID3D11Texture2D::IID, &mut cru)?;
        let para = ID3D11Texture2D::from_raw(cru);
        self.conversor.lock().unwrap_or_else(|e| e.into_inner()).passar(t, util, &para, d.GetSubresourceIndex()?)?;
        b.SetCurrentLength(b.cast::<IMF2DBuffer>()?.GetContiguousLength()?)?;
        s.SetSampleTime(hora)?;
        s.SetSampleDuration(QUADRO)?;
        self.entrou.fetch_add(1, Ordering::Relaxed);
        let mut f = self.fila();
        f.espera.push_back(s);
        self.empurrar(&mut f)
    }

    /// Não vem mais nenhum.
    pub unsafe fn acabou(&self) -> Result<()> {
        let ate = Instant::now() + Duration::from_secs(3);
        while !self.fila().espera.is_empty() && Instant::now() < ate { std::thread::sleep(Duration::from_millis(2)); }
        self.mft.0.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
        self.mft.0.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)
    }

    /// Ouve o codificador até o fim. Numa thread só dela.
    unsafe fn ouvir(&self, tx: &mpsc::Sender<Peca>) -> Result<()> {
        let eventos: IMFMediaEventGenerator = self.mft.0.cast()?;
        let info = self.mft.0.GetOutputStreamInfo(0)?;
        let fornece = info.dwFlags & (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32 != 0;
        let mut tem_cabecalho = false;
        loop {
            let e = eventos.GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0))?;
            e.GetStatus()?.ok()?;
            let que = MF_EVENT_TYPE(e.GetType()? as i32);
            if que == METransformNeedInput {
                let mut f = self.fila();
                f.aceita += 1;
                self.empurrar(&mut f)?;
            } else if que == METransformDrainComplete {
                let _ = tx.send(Peca::FimDoVideo);
                return Ok(());
            } else if que == METransformHaveOutput {
                let minha = if fornece { None } else {
                    let s = MFCreateSample()?;
                    s.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(self.tamanho.0 * self.tamanho.1 * 3 / 2))?)?;
                    Some(s)
                };
                let mut o = MFT_OUTPUT_DATA_BUFFER { pSample: std::mem::ManuallyDrop::new(minha), ..Default::default() };
                let mut st = 0;
                let r = self.mft.0.ProcessOutput(0, std::slice::from_mut(&mut o), &mut st);
                let s = std::mem::ManuallyDrop::take(&mut o.pSample);
                std::mem::ManuallyDrop::drop(&mut o.pEvents);
                match r {
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => { self.mft.0.SetOutputType(0, &self.mft.0.GetOutputAvailableType(0, 0)?, 0)?; continue; }
                    r => r?,
                }
                let Some(s) = s else { continue };
                let t = s.GetSampleTime()?;
                let chave = s.GetUINT32(&MFSampleExtension_CleanPoint).unwrap_or(0) != 0;
                let (dados, cabecalho) = com_os_bytes(&s, |b| {
                    let (q, cab) = mkv::quadro(b, self.hevc);
                    (q, if tem_cabecalho { None } else if self.hevc { mkv::hvcc(&cab) } else { mkv::avcc(&cab) })
                })?;
                // Há placa que manda o cabeçalho só no tipo, e não no primeiro quadro.
                let cabecalho = if tem_cabecalho || cabecalho.is_some() { cabecalho } else {
                    let tipo = self.mft.0.GetOutputCurrentType(0)?;
                    let mut b = vec![0u8; tipo.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER)? as usize];
                    tipo.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut b, None)?;
                    let cab = mkv::partes(&b);
                    if self.hevc { mkv::hvcc(&cab) } else { mkv::avcc(&cab) }
                };
                tem_cabecalho |= cabecalho.is_some();
                if dados.is_empty() { continue; }
                if tx.send(Peca::Video { t, chave, dados, cabecalho }).is_err() { return Ok(()); }
            }
        }
    }

    pub fn conta(&self) -> Conta {
        Conta { gravados: self.entrou.load(Ordering::Relaxed), perdidos: self.perdeu.load(Ordering::Relaxed) }
    }
}

unsafe fn com_os_bytes<T>(s: &IMFSample, f: impl FnOnce(&[u8]) -> T) -> Result<T> {
    let b = s.ConvertToContiguousBuffer()?;
    let (mut p, mut n) = (std::ptr::null_mut(), 0);
    b.Lock(&mut p, None, Some(&mut n))?;
    let r = f(std::slice::from_raw_parts(p, n as usize));
    b.Unlock()?;
    Ok(r)
}

/* ------------------------------------------------------------------ */
/* O som                                                              */
/* ------------------------------------------------------------------ */

unsafe extern "C" {
    fn vitrine_audio_open(pid: u32, output: *mut *mut c_void) -> i32;
    fn vitrine_audio_read_em(audio: *mut c_void, out: *mut u8, capacity: u32, bytes: *mut u32, qpc: *mut u64) -> i32;
    fn vitrine_audio_close(audio: *mut c_void);
}

struct Som(*mut c_void);
impl Drop for Som {
    fn drop(&mut self) { unsafe { vitrine_audio_close(self.0) } }
}

/// O AAC do Windows, 48 kHz, dois canais, 192 kb/s: o mesmo que o ffmpeg fazia.
pub struct Aac {
    mft: IMFTransform,
    pub cabecalho: Vec<u8>,
    tamanho: u32,
}
const TAXA_DO_SOM: i64 = 48_000;

impl Aac {
    pub unsafe fn novo() -> Result<Self> {
        let mft: IMFTransform = CoCreateInstance(&AACMFTEncoder, None, CLSCTX_INPROC_SERVER)?;
        let tipo = |sub: &GUID, bytes: u32| -> Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            t.SetGUID(&MF_MT_SUBTYPE, sub)?;
            t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, TAXA_DO_SOM as u32)?;
            t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)?;
            Ok(t)
        };
        let entra = tipo(&MFAudioFormat_PCM, 192_000)?;
        entra.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
        mft.SetInputType(0, &entra, 0)?;
        mft.SetOutputType(0, &tipo(&MFAudioFormat_AAC, 24_000)?, 0)?;
        let t = mft.GetOutputCurrentType(0)?;
        let mut b = vec![0u8; t.GetBlobSize(&MF_MT_USER_DATA)? as usize];
        t.GetBlob(&MF_MT_USER_DATA, &mut b, None)?;
        // Os 12 primeiros são do Windows (HEAACWAVEINFO); o resto é o cabeçalho de verdade.
        let cabecalho = b.get(12..).filter(|c| !c.is_empty()).ok_or(E_FAIL)?.to_vec();
        let tamanho = mft.GetOutputStreamInfo(0)?.cbSize.max(8192);
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        Ok(Self { mft, cabecalho, tamanho })
    }

    /// `n`: a posição da primeira amostra. `sai` recebe a posição e o pedaço pronto; o atraso do codificador já
    /// vem descontado nela (`o_som_volta_no_lugar`).
    pub unsafe fn por(&mut self, pcm: &[u8], n: i64, mut sai: impl FnMut(i64, Vec<u8>)) -> Result<()> {
        let b = MFCreateMemoryBuffer(pcm.len() as u32)?;
        let mut p = std::ptr::null_mut();
        b.Lock(&mut p, None, None)?;
        std::ptr::copy_nonoverlapping(pcm.as_ptr(), p, pcm.len());
        b.Unlock()?;
        b.SetCurrentLength(pcm.len() as u32)?;
        let s = MFCreateSample()?;
        s.AddBuffer(&b)?;
        s.SetSampleTime(em_tempo(n))?;
        s.SetSampleDuration(em_tempo(pcm.len() as i64 / 4))?;
        self.mft.ProcessInput(0, &s, 0)?;
        self.tirar(&mut sai)
    }

    pub unsafe fn acabar(&mut self, mut sai: impl FnMut(i64, Vec<u8>)) -> Result<()> {
        self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
        self.tirar(&mut sai)
    }

    unsafe fn tirar(&mut self, sai: &mut impl FnMut(i64, Vec<u8>)) -> Result<()> {
        loop {
            let s = MFCreateSample()?;
            s.AddBuffer(&MFCreateMemoryBuffer(self.tamanho)?)?;
            let mut o = MFT_OUTPUT_DATA_BUFFER { pSample: std::mem::ManuallyDrop::new(Some(s.clone())), ..Default::default() };
            let mut st = 0;
            let r = self.mft.ProcessOutput(0, std::slice::from_mut(&mut o), &mut st);
            std::mem::ManuallyDrop::drop(&mut o.pSample);
            std::mem::ManuallyDrop::drop(&mut o.pEvents);
            match r {
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()),
                r => r?,
            }
            let n = (s.GetSampleTime()? * TAXA_DO_SOM + 5_000_000) / 10_000_000;
            com_os_bytes(&s, |b| sai(n, b.to_vec()))?;
        }
    }
}

fn em_tempo(amostras: i64) -> i64 { amostras * 10_000_000 / TAXA_DO_SOM }

/// O som do jogo, da thread dele até o arquivo. `inicio`: a hora do primeiro quadro (0 enquanto não veio).
unsafe fn ouvir_o_jogo(pid: u32, mut aac: Aac, inicio: &AtomicI64, parar: &AtomicBool, tx: &mpsc::Sender<Peca>) -> std::result::Result<(), String> {
    let mut p = std::ptr::null_mut();
    let hr = vitrine_audio_open(pid, &mut p);
    if hr < 0 { return Err(format!("o Windows não deu o som do jogo (0x{:08x})", hr as u32)); }
    let som = Som(p);
    let mut b = vec![0u8; 65536];
    // Quantas amostras já foram, contadas da primeira.
    let (mut comeco, mut foram) = (None, 0i64);
    let mut resto: Vec<u8> = Vec::new();
    let mut fim = false;
    while !fim {
        fim = parar.load(Ordering::Acquire);
        let (mut n, mut qpc) = (0, 0u64);
        let hr = vitrine_audio_read_em(som.0, b.as_mut_ptr(), b.len() as u32, &mut n, &mut qpc);
        if hr < 0 { return Err(format!("o som do jogo parou (0x{:08x})", hr as u32)); }
        let zero = inicio.load(Ordering::Acquire);
        if n == 0 || zero == 0 { continue; }
        // Nem todo som vem com a hora: aí é a de agora, menos o que ele dura.
        let hora = if qpc != 0 { qpc as i64 } else { agora() - em_tempo(n as i64 / 4) };
        let c = *comeco.get_or_insert(hora);
        // O jogo que troca de saída de som deixa um buraco: sem o silêncio no lugar, dali em diante o som andaria adiantado.
        let falta = (hora - c) * TAXA_DO_SOM / 10_000_000 - (foram + resto.len() as i64 / 4);
        if falta > TAXA_DO_SOM / 20 { resto.resize(resto.len() + (falta.min(TAXA_DO_SOM * 10) * 4) as usize, 0); }
        resto.extend_from_slice(&b[..n as usize]);
        let inteiros = resto.len() / 4096 * 4096;
        for pedaco in resto[..inteiros].chunks_exact(4096) {
            aac.por(pedaco, foram, |n, dados| {
                let t = c - zero + em_tempo(n);
                if t >= 0 { let _ = tx.send(Peca::Som { t, dados }); }
            }).map_err(|e| format!("o som não foi codificado ({e})"))?;
            foram += 1024;
        }
        resto.drain(..inteiros);
    }
    if let Some(c) = comeco {
        let zero = inicio.load(Ordering::Acquire);
        let _ = aac.acabar(|n, dados| { let t = c - zero + em_tempo(n); if t >= 0 { let _ = tx.send(Peca::Som { t, dados }); } });
    }
    Ok(())
}

/// A hora do Windows, em centenas de nanossegundos.
pub fn agora() -> i64 {
    use windows::Win32::System::Performance::*;
    let (mut c, mut f) = (0, 1);
    unsafe { let _ = (QueryPerformanceCounter(&mut c), QueryPerformanceFrequency(&mut f)); }
    (c as i128 * 10_000_000 / f as i128) as i64
}

/* ------------------------------------------------------------------ */
/* A gravação                                                         */
/* ------------------------------------------------------------------ */

/// Escolhe quais quadros entram: no máximo 60 por segundo, espalhados por igual, venha o monitor a quanto vier.
#[derive(Default)]
pub struct Ritmo {
    proximo: Option<i64>,
}
impl Ritmo {
    pub fn entra(&mut self, t: i64) -> bool {
        let p = self.proximo.unwrap_or(t);
        // Um monitor de 59,94 Hz, e o tremor da hora, não podem custar um quadro.
        if t < p - QUADRO / 4 { return false; }
        self.proximo = Some(if t > p + QUADRO { t + QUADRO } else { p + QUADRO });
        true
    }
}

/// De onde vêm os quadros. `comecar` recebe o que fazer com cada um, e devolve o que segurar até o fim.
pub trait Cena {
    fn tamanho(&self) -> (u32, u32);
    fn placa(&self) -> &Placa;
    fn comecar(&mut self, quadro: Arc<dyn Fn(&ID3D11Texture2D, (u32, u32), i64) + Send + Sync>, fechou: Arc<AtomicBool>) -> Result<Box<dyn std::any::Any>>;
}

struct Janela {
    placa: Placa,
    item: GraphicsCaptureItem,
    entre: i64,
}

impl Janela {
    unsafe fn nova(h: HWND) -> Result<Self> {
        let item: GraphicsCaptureItem = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(h)?;
        let (placa, entre) = Placa::da_janela(h)?;
        Ok(Self { placa, item, entre })
    }
}

struct Captura(GraphicsCaptureSession, Direct3D11CaptureFramePool);
impl Drop for Captura {
    fn drop(&mut self) { let _ = (self.0.Close(), self.1.Close()); }
}

impl Cena for Janela {
    fn tamanho(&self) -> (u32, u32) { self.item.Size().map_or((0, 0), |s| (s.Width.max(0) as u32, s.Height.max(0) as u32)) }
    fn placa(&self) -> &Placa { &self.placa }
    fn comecar(&mut self, quadro: Arc<dyn Fn(&ID3D11Texture2D, (u32, u32), i64) + Send + Sync>, fechou: Arc<AtomicBool>) -> Result<Box<dyn std::any::Any>> {
        let dev: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&self.placa.dev.cast::<IDXGIDevice>()?)?.cast()? };
        let tamanho = self.item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&dev, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, tamanho)?;
        let sessao = pool.CreateCaptureSession(&self.item)?;
        let _ = sessao.SetIsCursorCaptureEnabled(false);
        let _ = sessao.SetIsBorderRequired(false);
        // Num monitor rápido, os quadros que não vão entrar nem são copiados.
        let _ = sessao.SetMinUpdateInterval(TimeSpan { Duration: (QUADRO - self.entre + 5000).max(10_000) });
        self.item.Closed(&TypedEventHandler::new(move |_, _| { fechou.store(true, Ordering::Release); Ok(()) }))?;
        let (ritmo, atual, dev) = (Mutex::new(Ritmo::default()), Mutex::new(tamanho), Livre(dev));
        pool.FrameArrived(&TypedEventHandler::new(move |pool: &Option<Direct3D11CaptureFramePool>, _| {
            let dev = &dev;
            let Some(pool) = pool else { return Ok(()) };
            let Ok(q) = pool.TryGetNextFrame() else { return Ok(()) };
            let (hora, cabe) = (q.SystemRelativeTime()?.Duration, q.ContentSize()?);
            let mut atual = atual.lock().unwrap_or_else(|e| e.into_inner());
            if ritmo.lock().unwrap_or_else(|e| e.into_inner()).entra(hora) {
                let t: ID3D11Texture2D = unsafe { q.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()? };
                quadro(&t, (cabe.Width.min(atual.Width).max(1) as u32, cabe.Height.min(atual.Height).max(1) as u32), hora);
            }
            let _ = q.Close();
            // A janela mudou de tamanho: os próximos quadros já vêm inteiros.
            if cabe != *atual && cabe.Width > 0 && cabe.Height > 0 {
                pool.Recreate(&dev.0, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, cabe)?;
                *atual = cabe;
            }
            Ok(())
        }))?;
        sessao.StartCapture()?;
        Ok(Box::new(Captura(sessao, pool)))
    }
}

/// Grava até `parar`, a janela fechar ou um erro. `pid`: o jogo de quem se ouve o som; `None`, sem som.
pub fn gravar(cena: &mut dyn Cena, pid: Option<u32>, arquivo: &Path, qualidade: u32, parar: &AtomicBool) -> std::result::Result<Conta, String> {
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_LITE).map_err(|e| format!("Media Foundation: {e}"))?;
        let (w, h) = cena.tamanho();
        let cod = Arc::new(Codificador::novo(cena.placa(), w, h, qualidade).map_err(|e| format!("codificador da placa: {e}"))?);
        let (tx, rx) = mpsc::channel();
        let (inicio, fechou, calar) = (Arc::new(AtomicI64::new(0)), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let aac = pid.map(|_| Aac::novo()).transpose().map_err(|e| format!("codificador de som: {e}"))?;
        let cabecalho_do_som = aac.as_ref().map_or(Vec::new(), |a| a.cabecalho.clone());
        let ouvinte = { let (cod, tx) = (cod.clone(), tx.clone()); std::thread::spawn(move || if let Err(e) = cod.ouvir(&tx) { let _ = tx.send(Peca::Erro(format!("o codificador da placa parou: {e}"))); }) };
        let som = aac.map(|aac| {
            let (tx, inicio, calar, aac, pid) = (tx.clone(), inicio.clone(), calar.clone(), Livre(aac), pid.unwrap_or(0));
            std::thread::spawn(move || { let aac = aac; if let Err(e) = ouvir_o_jogo(pid, { aac }.0, &inicio, &calar, &tx) { let _ = tx.send(Peca::Erro(e)); } })
        });
        let captura = {
            let (cod, inicio, tx) = (cod.clone(), inicio.clone(), tx.clone());
            cena.comecar(Arc::new(move |t, util, hora| {
                let zero = match inicio.compare_exchange(0, hora, Ordering::AcqRel, Ordering::Acquire) { Ok(_) => hora, Err(z) => z };
                if let Err(e) = cod.quadro(t, util, hora - zero) { let _ = tx.send(Peca::Erro(format!("um quadro não foi codificado: {e}"))); }
            }), fechou.clone()).map_err(|e| format!("captura da janela: {e}"))?
        };
        drop(tx);

        let mut saida: Option<Mkv<std::io::BufWriter<std::fs::File>>> = None;
        let (mut video, mut audio): (VecDeque<(i64, bool, Vec<u8>)>, VecDeque<(i64, Vec<u8>)>) = Default::default();
        // Até onde cada lado já chegou.
        let (mut v_ate, mut a_ate) = (-1i64, -1i64);
        let (mut captura, mut parou, mut erro, mut acabou) = (Some(captura), None, None, false);
        let nasceu = Instant::now();
        while !acabou {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(Peca::Video { t, chave, dados, cabecalho }) => {
                    if let Some(c) = cabecalho.filter(|_| saida.is_none()) {
                        let f = std::fs::File::create_new(arquivo).map_err(|e| format!("o arquivo não pôde ser criado: {e}"))?;
                        let faixas = Faixas { codec: if cod.hevc { "V_MPEGH/ISO/HEVC" } else { "V_MPEG4/ISO/AVC" }, cabecalho: &c, w: cod.tamanho.0, h: cod.tamanho.1, aac: &cabecalho_do_som };
                        saida = Some(Mkv::novo(std::io::BufWriter::with_capacity(1 << 18, f), &faixas).map_err(|e| e.to_string())?);
                    }
                    v_ate = v_ate.max(t);
                    video.push_back((t, chave, dados));
                }
                Ok(Peca::Som { t, dados }) => { a_ate = a_ate.max(t); audio.push_back((t, dados)); }
                Ok(Peca::FimDoVideo) => acabou = true,
                Ok(Peca::Erro(e)) => { erro.get_or_insert(e); parar.store(true, Ordering::Release); }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            let zero = inicio.load(Ordering::Acquire);
            if zero == 0 && nasceu.elapsed() > Duration::from_secs(8) { erro.get_or_insert("a janela não deu nenhum quadro".into()); }
            if captura.is_some() && (parar.load(Ordering::Acquire) || fechou.load(Ordering::Acquire) || erro.is_some()) {
                captura = None;
                calar.store(true, Ordering::Release);
                parou = Some((agora() - zero, Instant::now()));
                if let Err(e) = cod.acabou() { erro.get_or_insert(format!("o fim do vídeo não veio: {e}")); }
            }
            // O codificador que não responde não segura o arquivo: o que já veio fica.
            if parou.is_some_and(|p| p.1.elapsed() > Duration::from_secs(4)) { erro.get_or_insert("o codificador da placa não respondeu".into()); break; }
            if let Some(m) = &mut saida {
                let velho = agora() - zero - FOLGA;
                let ate = if audio.is_empty() && cabecalho_do_som.is_empty() { i64::MAX } else { v_ate.max(velho).min(a_ate.max(velho)) };
                escrever(m, &mut video, &mut audio, ate).map_err(|e| format!("o disco não aceitou a gravação: {e}"))?;
            }
        }
        if let Some(s) = som { let _ = s.join(); }
        if acabou { let _ = ouvinte.join(); }
        while let Ok(p) = rx.try_recv() { if let Peca::Som { t, dados } = p { audio.push_back((t, dados)); } }
        let ate = parou.map_or(v_ate, |p| p.0);
        audio.retain(|a| a.0 <= ate);
        let Some(mut m) = saida else { return Err(erro.unwrap_or("nenhum quadro foi gravado".into())) };
        escrever(&mut m, &mut video, &mut audio, i64::MAX).and_then(|_| m.terminar(ate)).map_err(|e| format!("o disco não aceitou o fim da gravação: {e}"))?;
        match erro { Some(e) => Err(e), None => Ok(cod.conta()) }
    }
}

/// Imagem e som na ordem do tempo, até onde os dois já chegaram.
fn escrever<W: std::io::Write + std::io::Seek>(m: &mut Mkv<W>, video: &mut VecDeque<(i64, bool, Vec<u8>)>, audio: &mut VecDeque<(i64, Vec<u8>)>, ate: i64) -> std::io::Result<()> {
    loop {
        let (v, a) = (video.front().map(|v| v.0), audio.front().map(|a| a.0));
        if v.is_some_and(|v| v <= ate && a.is_none_or(|a| v <= a)) {
            if let Some((t, chave, d)) = video.pop_front() { m.bloco(VIDEO, t, chave, &d)?; }
        } else if a.is_some_and(|a| a <= ate) {
            if let Some((t, d)) = audio.pop_front() { m.bloco(AUDIO, t, true, &d)?; }
        } else {
            return Ok(());
        }
    }
}

/// O processo da gravação. O que ele escreve na saída de erro vai para o registro ao lado do arquivo.
pub fn processo(a: &[std::ffi::OsString]) -> i32 {
    let ler = || -> Option<(HWND, u32, PathBuf)> { let [h, pid, arquivo] = a else { return None }; Some((HWND(h.to_str()?.parse::<usize>().ok()? as *mut _), pid.to_str()?.parse().ok()?, arquivo.into())) };
    let Some((h, pid, arquivo)) = ler() else { return 2 };
    static PARAR: AtomicBool = AtomicBool::new(false);
    // O `q` do Matrix, ou o Matrix que se foi.
    std::thread::spawn(|| {
        use std::io::Read;
        let mut b = [0u8; 1];
        while std::io::stdin().read(&mut b).is_ok_and(|n| n > 0) && b[0] != b'q' {}
        PARAR.store(true, Ordering::Release);
    });
    unsafe {
        let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
        let r = Janela::nova(h).map_err(|e| format!("a janela não pode ser gravada: {e}")).and_then(|mut j| gravar(&mut j, Some(pid), &arquivo, QUALIDADE, &PARAR));
        match r {
            Ok(_) => 0,
            Err(e) => { eprintln!("{e}"); 1 }
        }
    }
}

#[cfg(test)]
#[path = "gravador_testes.rs"]
mod testes;

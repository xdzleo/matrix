use super::*;

/// Quadros prontos na placa, um atrás do outro a 60 por segundo: a mesma cena que o ffmpeg recebe na bancada.
struct Quadros {
    placa: Placa,
    texturas: Vec<ID3D11Texture2D>,
    tamanho: (u32, u32),
    quantos: u32,
}
struct Junta(Option<std::thread::JoinHandle<()>>);
impl Drop for Junta {
    fn drop(&mut self) { let _ = self.0.take().map(|t| t.join()); }
}
impl Cena for Quadros {
    fn tamanho(&self) -> (u32, u32) { self.tamanho }
    fn placa(&self) -> &Placa { &self.placa }
    fn comecar(&mut self, quadro: Arc<dyn Fn(&ID3D11Texture2D, (u32, u32), i64) + Send + Sync>, fechou: Arc<AtomicBool>) -> Result<Box<dyn std::any::Any>> {
        let (texturas, tamanho, quantos) = (Livre(self.texturas.clone()), self.tamanho, self.quantos);
        Ok(Box::new(Junta(Some(std::thread::spawn(move || {
            let texturas = &texturas;
            let comeco = agora();
            for n in 0..quantos {
                let hora = comeco + n as i64 * QUADRO;
                let falta = hora - agora();
                if falta > 0 { std::thread::sleep(Duration::from_nanos(falta as u64 * 100)); }
                quadro(&texturas.0[n as usize % texturas.0.len()], tamanho, hora);
            }
            fechou.store(true, Ordering::Release);
        })))))
    }
}

unsafe fn textura(p: &Placa, w: u32, h: u32, bgra: &[u8]) -> ID3D11Texture2D {
    let mut t = None;
    p.dev.CreateTexture2D(&D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32, ..Default::default() },
        Some(&D3D11_SUBRESOURCE_DATA { pSysMem: bgra.as_ptr().cast(), SysMemPitch: w * 4, SysMemSlicePitch: 0 }), Some(&mut t)).unwrap();
    t.unwrap()
}

fn iniciar() { unsafe { let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED); let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE); } }

struct Some_(PathBuf);
impl Drop for Some_ { fn drop(&mut self) { let _ = std::fs::remove_file(&self.0); } }
fn arquivo(n: &str) -> Some_ { let p = std::env::temp_dir().join(format!("matrix-grava-{n}-{}.mkv", std::process::id())); let _ = std::fs::remove_file(&p); Some_(p) }

/// O que o próprio Windows lê do arquivo: cada quadro (hora e a cor de um ponto) ou o som inteiro.
unsafe fn ler_video(p: &Path, ponto: (usize, usize)) -> Vec<(i64, [u8; 3])> {
    let mut a = None;
    MFCreateAttributes(&mut a, 1).unwrap();
    let a = a.unwrap();
    a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1).unwrap();
    let l = MFCreateSourceReaderFromURL(&windows::core::HSTRING::from(p.as_os_str()), &a).unwrap();
    let s = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let t = MFCreateMediaType().unwrap();
    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).unwrap();
    t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).unwrap();
    l.SetCurrentMediaType(s, None, &t).unwrap();
    let w = (l.GetCurrentMediaType(s).unwrap().GetUINT64(&MF_MT_FRAME_SIZE).unwrap() >> 32) as usize;
    let mut v = Vec::new();
    loop {
        let (mut f, mut hora, mut q) = (0, 0, None);
        l.ReadSample(s, 0, None, Some(&mut f), Some(&mut hora), Some(&mut q)).unwrap();
        if let Some(q) = q { v.push((hora, com_os_bytes(&q, |b| { let i = (ponto.1 * w + ponto.0) * 4; [b[i + 2], b[i + 1], b[i]] }).unwrap())); }
        if f & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 { return v; }
    }
}
unsafe fn ler_som(p: &Path) -> Vec<i16> {
    let l = MFCreateSourceReaderFromURL(&windows::core::HSTRING::from(p.as_os_str()), None).unwrap();
    let s = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let t = MFCreateMediaType().unwrap();
    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).unwrap();
    t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).unwrap();
    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).unwrap();
    l.SetCurrentMediaType(s, None, &t).unwrap();
    let mut v: Vec<i16> = Vec::new();
    loop {
        let (mut f, mut hora, mut q) = (0, 0i64, None);
        l.ReadSample(s, 0, None, Some(&mut f), Some(&mut hora), Some(&mut q)).unwrap();
        if let Some(q) = q {
            // No lugar que o arquivo diz, só o canal da esquerda.
            v.resize(v.len().max(((hora * TAXA_DO_SOM + 5_000_000) / 10_000_000) as usize), 0);
            com_os_bytes(&q, |b| v.extend(b.chunks_exact(4).map(|c| i16::from_le_bytes([c[0], c[1]])))).unwrap();
        }
        if f & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 { return v; }
    }
}

const CORES: [[u8; 3]; 4] = [[200, 40, 40], [40, 190, 60], [50, 70, 210], [230, 230, 230]];

/// Grava uma cena de quatro cores e lê com o leitor do Windows: todos os quadros, na hora e na cor certas.
#[test]
fn grava_e_o_windows_le_de_volta() {
    iniciar();
    unsafe {
        let p = Placa::nova(None).unwrap();
        if let Err(e) = da_placa(&p, false) { eprintln!("sem codificador nesta placa: {e}"); return; }
        // Um lado ímpar, como o de uma janela qualquer.
        let (w, h) = (641u32, 361u32);
        let texturas = CORES.iter().map(|c| textura(&p, w, h, &[c[2], c[1], c[0], 255].repeat((w * h) as usize))).collect();
        let f = arquivo("cores");
        let c = gravar(&mut Quadros { placa: p, texturas, tamanho: (w, h), quantos: 90 }, None, &f.0, QUALIDADE, &AtomicBool::new(false)).unwrap();
        assert_eq!((c.gravados, c.perdidos), (90, 0));
        let v = ler_video(&f.0, (300, 200));
        assert_eq!(v.len(), 90);
        for (n, (hora, cor)) in v.iter().enumerate() {
            assert!((hora - n as i64 * QUADRO).abs() <= 10_000, "quadro {n} em {hora}");
            assert!((0..3).all(|k| cor[k].abs_diff(CORES[n % 4][k]) <= 4), "quadro {n}: {cor:?}, era {:?}", CORES[n % 4]);
        }
        assert!(gravar(&mut Quadros { placa: Placa::nova(None).unwrap(), texturas: vec![], tamanho: (0, 0), quantos: 0 }, None, &f.0, QUALIDADE, &AtomicBool::new(false)).is_err());
    }
}

/// Um estalo na amostra 24000 volta na 24000: o som não anda adiantado nem atrasado.
#[test]
fn o_som_volta_no_lugar() {
    iniciar();
    unsafe {
        let mut aac = Aac::novo().unwrap();
        let f = arquivo("estalo");
        let faixas = Faixas { codec: "V_MPEG4/ISO/AVC", cabecalho: &[1, 100, 0, 40, 0xFF, 0xE0, 0], w: 640, h: 360, aac: &aac.cabecalho };
        let mut m = Mkv::novo(std::fs::File::create(&f.0).unwrap(), &faixas).unwrap();
        let pcm: Vec<u8> = (0..48 * 1024i32).flat_map(|n| { let v = if (24000..24032).contains(&n) { 20000i16 } else { 0 }; [v, v] }).flat_map(i16::to_le_bytes).collect();
        let mut pronto = Vec::new();
        for (k, c) in pcm.chunks(4096).enumerate() { aac.por(c, k as i64 * 1024, |n, d| pronto.push((n, d))).unwrap(); }
        aac.acabar(|n, d| pronto.push((n, d))).unwrap();
        for (n, d) in pronto { let t = em_tempo(n); if t >= 0 { m.bloco(AUDIO, t, true, &d).unwrap(); } }
        drop(m.terminar(0).unwrap());
        if let Some(d) = std::env::var_os("GRAVADOR_GUARDA") { std::fs::copy(&f.0, d).unwrap(); }
        let v = ler_som(&f.0);
        let forte = v.iter().map(|x| x.unsigned_abs()).max().unwrap() / 2;
        let onde = v.iter().position(|x| x.unsigned_abs() > forte).unwrap() as i64;
        println!("o estalo voltou na amostra {onde}");
        assert!((onde - 24000).abs() < 96, "dois milésimos de segundo no máximo: {onde}");
    }
}

#[test]
fn o_ritmo_de_60_em_qualquer_monitor() {
    for hz in [59.94f64, 60.0, 75.0, 120.0, 144.0, 165.0, 240.0] {
        let mut r = Ritmo::default();
        // Dez segundos, com um tremor de meio milésimo na hora.
        let n = (0..(hz * 10.0) as i64).filter(|k| r.entra(1_000_000 + (*k as f64 * 1e7 / hz) as i64 + if k % 2 == 0 { 2500 } else { -2500 })).count();
        assert!((599..=601).contains(&n), "{hz} Hz: {n}");
    }
    // Um jogo a 30 entra inteiro, e uma pausa longa não acumula.
    let mut r = Ritmo::default();
    assert_eq!((0..300).filter(|k| r.entra(k * 333_333)).count(), 300);
    assert!(r.entra(900_000_000) && !r.entra(900_050_000) && r.entra(900_000_000 + QUADRO));
}

#[test]
fn a_janela_que_mudou_cabe_sem_deformar() {
    assert_eq!(caber((1921, 1080), (1920, 1080)), (RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, true));
    assert_eq!(caber((3840, 2160), (1920, 1080)).0, RECT { left: 0, top: 0, right: 1920, bottom: 1080 });
    assert_eq!(caber((1440, 1080), (1920, 1080)).0, RECT { left: 240, top: 0, right: 1680, bottom: 1080 });
    assert_eq!(caber((2560, 1080), (1920, 1080)).0, RECT { left: 0, top: 134, right: 1920, bottom: 944 });
}

/// O som de um processo (este, com um tom que ninguém ouve) junto da imagem: chega, e os dois terminam juntos.
#[test]
#[ignore = "toca um tom de 1/1600 do volume, na sessão da pessoa"]
fn o_som_do_processo_entra_na_gravacao() {
    use windows::Win32::Media::Audio::*;
    iniciar();
    unsafe {
        let fmt = WAVEFORMATEX { wFormatTag: 1, nChannels: 2, nSamplesPerSec: 48000, nAvgBytesPerSec: 192000, nBlockAlign: 4, wBitsPerSample: 16, cbSize: 0 };
        let mut o = HWAVEOUT::default();
        assert_eq!(waveOutOpen(Some(&mut o), WAVE_MAPPER, &fmt, 0, 0, CALLBACK_NULL), 0);
        let mut pcm: Vec<i16> = (0..48000 * 5).flat_map(|n| { let v = ((n as f64 * 440.0 * std::f64::consts::TAU / 48000.0).sin() * 20.0) as i16; [v, v] }).collect();
        let mut cab = WAVEHDR { lpData: windows::core::PSTR(pcm.as_mut_ptr().cast()), dwBufferLength: (pcm.len() * 2) as u32, ..Default::default() };
        waveOutPrepareHeader(o, &mut cab, size_of::<WAVEHDR>() as u32);
        waveOutWrite(o, &mut cab, size_of::<WAVEHDR>() as u32);
        std::thread::sleep(Duration::from_millis(300));
        let p = Placa::nova(None).unwrap();
        let t = textura(&p, 640, 360, &[90u8, 90, 90, 255].repeat(640 * 360));
        let f = arquivo("som");
        let c = gravar(&mut Quadros { placa: p, texturas: vec![t], tamanho: (640, 360), quantos: 180 }, Some(std::process::id()), &f.0, QUALIDADE, &AtomicBool::new(false)).unwrap();
        waveOutReset(o);
        waveOutUnprepareHeader(o, &mut cab, size_of::<WAVEHDR>() as u32);
        waveOutClose(o);
        let (v, s) = (ler_video(&f.0, (9, 9)), ler_som(&f.0));
        let rms = (s[s.len() / 4..s.len() / 2].iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / (s.len() / 4) as f64).sqrt();
        let comeca = s.iter().position(|x| x.unsigned_abs() > 3).map(|n| n as f64 / 48.0);
        println!("{} quadros, {} perdidos; {:.2} s de som, força {rms:.1}, o primeiro aos {comeca:.0?} ms", v.len(), c.perdidos, s.len() as f64 / 48000.0);
        assert!(rms > 5.0 && (s.len() as f64 / 48000.0 - 3.0).abs() < 0.12);
    }
}

/// A bancada contra o ffmpeg (tmp-externos/bancada.py): CENA=<quadros BGRA crus>, CENA_W, CENA_H, CENA_N, SAIDA, QUALIDADE.
#[test]
#[ignore = "chamada pela bancada"]
fn grava_a_cena() {
    iniciar();
    let v = |n: &str| std::env::var(n).unwrap();
    let n = |k: &str| v(k).parse::<u32>().unwrap();
    let (w, h) = (n("CENA_W"), n("CENA_H"));
    unsafe {
        let p = Placa::nova(None).unwrap();
        let mut f = std::fs::File::open(v("CENA")).unwrap();
        let (mut b, mut texturas) = (vec![0u8; (w * h * 4) as usize], Vec::new());
        while std::io::Read::read_exact(&mut f, &mut b).is_ok() { texturas.push(textura(&p, w, h, &b)); }
        drop(b);
        let c = gravar(&mut Quadros { placa: p, texturas, tamanho: (w, h), quantos: n("CENA_N") }, None, Path::new(&v("SAIDA")), n("QUALIDADE"), &AtomicBool::new(false)).unwrap();
        println!("gravados {} perdidos {}", c.gravados, c.perdidos);
    }
}

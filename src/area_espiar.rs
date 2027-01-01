//! ESPIAR UM ARQUIVO (Espaço): a foto, o vídeo, a música ou o texto numa janela por cima, sem abrir programa.
//!
//! O TECLADO CONTINUA NA ÁREA: a janela nunca toma a frente, e com ela aberta as setas trocam de arquivo. Some com
//! o Espaço, o Esc, um clique, ou quando outro programa vem para a frente.
//!
//! LÊ NUMA THREAD e só o que cabe: a imagem já no tamanho da janela, o começo do texto. O que está só na nuvem não é
//! aberto, porque abrir baixaria. Fechada, a janela e tudo o que ela leu somem da memória.
use super::*;
use crate::area_papel::CABER;
use std::sync::atomic::AtomicU64;
use windows::Win32::Media::MediaFoundation::*;

const JANELA: PCWSTR = w!("matrix-area-espiar");
const LEU: u32 = WM_APP + 0x70;
const FIGURA: u32 = WM_APP + 0x71;
/// O começo do texto basta para saber o que é.
const TEXTO: usize = 64 << 10;
/// O rodapé, em unidades a 100%.
const RODAPE: f32 = 34.;

const DE_TEXTO: [&str; 30] = ["txt", "md", "log", "ini", "cfg", "conf", "json", "xml", "yml", "yaml", "toml", "csv", "tsv", "bat", "cmd", "ps1", "reg", "vbs", "js", "ts", "css", "html", "py", "rs", "c", "h", "cpp", "cs", "srt", "lua"];
const DE_FOTO: [&str; 12] = ["jpg", "jpeg", "jfif", "png", "gif", "bmp", "webp", "heic", "avif", "tif", "tiff", "ico"];
const DE_VIDEO: [&str; 10] = ["mp4", "m4v", "mov", "mkv", "avi", "wmv", "webm", "mpg", "mpeg", "m2ts"];
const DE_SOM: [&str; 7] = ["mp3", "wav", "flac", "m4a", "aac", "wma", "ogg"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tipo {
    Foto,
    Texto,
    Video,
    Som,
    /// Só o ícone, ou a miniatura que o programa dele souber fazer.
    Outro,
}

fn tipo(c: &Coisa) -> Tipo {
    let e = c.ext.as_str();
    match () {
        // `.ts` é vídeo ou código, e abrir errado não faz mal: fica com o texto, que se confere.
        _ if c.pasta || c.na_nuvem || c.especial.is_some() => Tipo::Outro,
        _ if DE_FOTO.contains(&e) => Tipo::Foto,
        _ if DE_TEXTO.contains(&e) => Tipo::Texto,
        _ if DE_VIDEO.contains(&e) => Tipo::Video,
        _ if DE_SOM.contains(&e) => Tipo::Som,
        _ => Tipo::Outro,
    }
}

enum Lido {
    Foto(Pintura),
    Texto(Vec<u16>),
    Nada,
}
struct Leitura {
    n: u64,
    lido: Lido,
    tamanho: Option<u64>,
}
static LEITURA: Mutex<Option<Leitura>> = Mutex::new(None);
static VEZ: AtomicU64 = AtomicU64::new(0);

struct Vista {
    h: HWND,
    n: u64,
    chave: String,
    caminho: PathBuf,
    nome: String,
    tipo: Tipo,
    tamanho: Option<u64>,
    lido: Lido,
    /// Até onde a janela pode crescer, e a parte livre da tela.
    maior: (i32, i32),
    util: RECT,
    k: f32,
    letras: Letras,
    /// O texto rolado, em pixels.
    rolado: i32,
    toca: Option<(IMFPMediaPlayer, HWND)>,
    icones: Icones,
    /// A miniatura e o ícone.
    figuras: [Option<icones::Pedido>; 2],
}

thread_local! {
    static VISTA: RefCell<Option<Vista>> = const { RefCell::new(None) };
}

fn na_vista<T>(f: impl FnOnce(&mut Vista) -> T) -> Option<T> {
    VISTA.with(|v| v.try_borrow_mut().ok()?.as_mut().map(f))
}

pub(super) fn aberta() -> bool {
    VISTA.with(|v| v.try_borrow().map_or(true, |v| v.is_some()))
}

pub(super) unsafe fn alternar() {
    if aberta() {
        fechar();
    } else {
        espiar();
    }
}

/// O foco mudou com a janela aberta.
pub(super) unsafe fn seguir() {
    if aberta() {
        espiar();
    }
}

pub(super) unsafe fn fechar() {
    VEZ.fetch_add(1, Ordering::AcqRel);
    let Some(v) = VISTA.with(|v| v.try_borrow_mut().ok().and_then(|mut v| v.take())) else { return };
    let h = v.h;
    parar(&v);
    drop(v);
    *LEITURA.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let _ = DestroyWindow(h);
}

unsafe fn parar(v: &Vista) {
    if let Some((p, _)) = &v.toca {
        let _ = p.Stop();
        let _ = p.Shutdown();
    }
}

/// Outro programa veio para a frente.
pub(super) unsafe fn outra_na_frente() {
    if aberta() && classe_de(GetForegroundWindow()) != CLASSE {
        fechar();
    }
}

fn classe_de(h: HWND) -> String {
    let mut c = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut c) }.max(0) as usize;
    String::from_utf16_lossy(&c[..n])
}

/// Mostra o que está em foco.
unsafe fn espiar() {
    let Some(Some((c, util, k))) = com(|a| {
        let f = a.foco.clone().or_else(|| a.escolhidos.iter().next().cloned())?;
        let c = a.coisa(&f)?.clone();
        let t = a.canto(&f)?.0;
        Some((c, a.telas[t].util, a.telas[t].k))
    }) else { return };
    if na_vista(|v| v.chave == c.chave) == Some(true) {
        return;
    }
    let n = VEZ.fetch_add(1, Ordering::AcqRel) + 1;
    let maior = (((util.right - util.left) as f32 * 0.72) as i32, ((util.bottom - util.top) as f32 * 0.78) as i32);
    let qual = tipo(&c);
    if !aberta() {
        let Some(v) = nova(util, k, maior) else { return };
        VISTA.with(|x| *x.borrow_mut() = Some(v));
    }
    let lado = ((256. * k) as i32).min(maior.1 / 2);
    let figuras = [(!c.pasta && !c.na_nuvem && c.especial.is_none()).then(|| icones::da_miniatura(&c.caminho, c.data, maior.0.min(maior.1))), Some(match c.especial {
        Some(i) => icones::Pedido { chave: format!("especial:{lado}:{i}"), caminho: format!("::{}", motor::ESPECIAIS[i].clsid).into(), como: Como::Proprio, lado },
        None => icones::do_item(&c.caminho, c.pasta, &c.ext, lado),
    })];
    na_vista(|v| {
        parar(v);
        if let Some((_, filha)) = v.toca.take() {
            let _ = DestroyWindow(filha);
        }
        (v.n, v.chave, v.nome, v.tipo, v.tamanho, v.lido, v.rolado) = (n, c.chave.clone(), c.nome.clone(), qual, None, Lido::Nada, 0);
        (v.maior, v.util, v.figuras, v.caminho) = (maior, util, figuras, c.caminho.clone());
        if v.k != k {
            (v.k, v.letras) = (k, Letras::novas(k));
        }
    });
    let h = na_vista(|v| v.h).unwrap_or_default().0 as usize;
    let (caminho, na_nuvem) = (c.caminho.clone(), c.na_nuvem);
    let pe = (RODAPE * k) as i32;
    let ler = move || {
        crate::covers::init_com();
        crate::arquivos_motor::sem_perguntas();
        let lido = match qual {
            Tipo::Foto => foto(&caminho, (maior.0, maior.1 - pe)).map_or(Lido::Nada, Lido::Foto),
            Tipo::Texto => texto(&caminho).map_or(Lido::Nada, Lido::Texto),
            _ => Lido::Nada,
        };
        let tamanho = if na_nuvem { None } else { std::fs::metadata(&caminho).ok().filter(|m| m.is_file()).map(|m| m.len()) };
        // Quem anda depressa pelas setas só quer a última.
        if VEZ.load(Ordering::Acquire) == n {
            *LEITURA.lock().unwrap_or_else(|e| e.into_inner()) = Some(Leitura { n, lido, tamanho });
            let _ = PostMessageW(HWND(h as *mut _), LEU, WPARAM(0), LPARAM(0));
        }
    };
    let _ = std::thread::Builder::new().name("matrix-area-espia".into()).spawn(ler);
}

unsafe fn nova(util: RECT, k: f32, maior: (i32, i32)) -> Option<Vista> {
    let instancia = GetModuleHandleW(None).ok()?;
    let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
    // Da segunda vez falha, e não faz falta.
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(da_espiada), hInstance: instancia.into(), lpszClassName: JANELA, hCursor: cursor, ..Default::default() });
    let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, JANELA, w!("Espiar"), WS_POPUP | WS_CLIPCHILDREN, util.left, util.top, 10, 10, None, None, instancia, None).ok()?;
    let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND as *const _ as *const _, 4);
    let quem = h.0 as usize;
    let icones = Icones::novo(move || {
        let _ = unsafe { PostMessageW(HWND(quem as *mut _), FIGURA, WPARAM(0), LPARAM(0)) };
    });
    Some(Vista { h, n: 0, chave: String::new(), caminho: PathBuf::new(), nome: String::new(), tipo: Tipo::Outro, tamanho: None, lido: Lido::Nada, maior, util, k, letras: Letras::novas(k), rolado: 0, toca: None, icones, figuras: [None, None] })
}

fn foto(c: &Path, (w, h): (i32, i32)) -> Option<Pintura> {
    let tela = (0, 0, w, h);
    papel::ler(&Papel { arquivos: vec![(c.into(), Some(std::time::UNIX_EPOCH))], posicao: CABER.0, cor: [0; 3], tela, tudo: tela })
}

fn texto(c: &Path) -> Option<Vec<u16>> {
    use std::io::Read;
    let mut b = Vec::new();
    std::fs::File::open(c).ok()?.take(TEXTO as u64).read_to_end(&mut b).ok()?;
    let mut s = decifrar(&b)?;
    s.retain(|c| *c != 13);
    Some(s)
}

/// UTF-8, UTF-16 com a marca, ou o do Windows antigo. `None`: não é texto.
fn decifrar(b: &[u8]) -> Option<Vec<u16>> {
    let dois = |b: &[u8], f: fn([u8; 2]) -> u16| b.chunks_exact(2).map(|c| f([c[0], c[1]])).collect();
    match b {
        [0xff, 0xfe, r @ ..] => return Some(dois(r, u16::from_le_bytes)),
        [0xfe, 0xff, r @ ..] => return Some(dois(r, u16::from_be_bytes)),
        _ => {}
    }
    let b = b.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(b);
    if b.contains(&0) {
        return None;
    }
    let s = match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        // Cortado no meio de uma letra, pelo limite.
        Err(e) if b.len() - e.valid_up_to() < 4 && e.error_len().is_none() => String::from_utf8_lossy(&b[..e.valid_up_to()]).into_owned(),
        Err(_) => b.iter().map(|c| *c as char).collect(),
    };
    Some(s.encode_utf16().collect())
}

fn quanto_pesa(n: u64) -> String {
    let (v, u) = match n {
        1 => return "1 byte".into(),
        0..1024 => return format!("{n} bytes"),
        1024..1_048_576 => (n as f64 / 1024., "KB"),
        1_048_576..1_073_741_824 => (n as f64 / 1_048_576., "MB"),
        _ => (n as f64 / 1_073_741_824., "GB"),
    };
    format!("{v:.1} {u}").replace('.', ",")
}

/// Chegou o que se leu: a janela toma o tamanho certo e aparece.
unsafe fn leu() {
    let Some(l) = LEITURA.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    let r = na_vista(|v| {
        if v.n != l.n {
            return None;
        }
        (v.lido, v.tamanho) = (l.lido, l.tamanho);
        // A foto que o Windows não decifra, ou o "texto" que não é: a miniatura ou o ícone.
        if matches!(v.lido, Lido::Nada) && matches!(v.tipo, Tipo::Foto | Tipo::Texto) {
            v.tipo = Tipo::Outro;
        }
        if matches!(v.tipo, Tipo::Outro | Tipo::Som) {
            v.icones.querer(v.figuras.iter().flatten().cloned().collect());
        }
        Some(v.acertar_tamanho())
    });
    let Some(Some((h, r))) = r else { return };
    let _ = SetWindowPos(h, HWND_TOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    tocar();
    invalidar(h, None);
}

/// O vídeo e o som são do Windows, numa janela dentro desta.
unsafe fn tocar() {
    let Some(Some((h, area, n))) = na_vista(|v| {
        let toca = matches!(v.tipo, Tipo::Video | Tipo::Som) && v.toca.is_none();
        toca.then(|| (v.h, v.miolo(), v.n))
    }) else { return };
    let Some(caminho) = na_vista(|v| v.caminho.clone()) else { return };
    let Ok(filha) = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_CHILD | WS_DISABLED, area.left, area.top, area.right - area.left, area.bottom - area.top, h, None, None, None) else { return };
    let mut p: Option<IMFPMediaPlayer> = None;
    let feito = MFPCreateMediaPlayer(&HSTRING::from(caminho.as_os_str()), true, MFP_OPTION_NONE, None::<&IMFPMediaPlayerCallback>, filha, Some(&mut p));
    let sobra = na_vista(|v| {
        if v.n != n {
            return p.take();
        }
        match (feito, p.take()) {
            (Ok(()), Some(p)) => {
                if v.tipo == Tipo::Video {
                    let _ = ShowWindow(filha, SW_SHOWNA);
                }
                v.toca = Some((p, filha));
            }
            // Um vídeo que o Windows não sabe tocar: a miniatura dele, se houver.
            _ => {
                v.tipo = Tipo::Outro;
                v.icones.querer(v.figuras.iter().flatten().cloned().collect());
            }
        }
        None
    });
    if let Some(Some(p)) = sobra {
        let _ = p.Shutdown();
    }
    if na_vista(|v| v.toca.is_none()) != Some(false) {
        let _ = DestroyWindow(filha);
    }
}

impl Vista {
    /// O retângulo na tela, no meio da parte livre.
    fn acertar_tamanho(&self) -> (HWND, RECT) {
        let pe = (RODAPE * self.k) as i32;
        let e = |v: f32| (v * self.k) as i32;
        let (w, h) = match (&self.lido, self.tipo) {
            (Lido::Foto(p), _) => (p.w as i32, p.h as i32),
            (Lido::Texto(_), _) => (e(760.), self.maior.1 - pe),
            (_, Tipo::Video) => (self.maior.0, self.maior.0 * 9 / 16),
            (_, Tipo::Som) => (e(420.), e(300.)),
            _ => (e(560.), e(420.)),
        };
        let (w, h) = (w.max(e(320.)).min(self.maior.0), h.max(e(120.)).min(self.maior.1 - pe) + pe);
        let (x, y) = ((self.util.left + self.util.right - w) / 2, (self.util.top + self.util.bottom - h) / 2);
        (self.h, RECT { left: x, top: y, right: x + w, bottom: y + h })
    }

    fn inteira(&self) -> RECT {
        let mut r = RECT::default();
        let _ = unsafe { GetClientRect(self.h, &mut r) };
        r
    }
    fn miolo(&self) -> RECT {
        let r = self.inteira();
        RECT { bottom: r.bottom - (RODAPE * self.k) as i32, ..r }
    }

    unsafe fn pintar(&self, dc: HDC) {
        let (toda, m) = (self.inteira(), self.miolo());
        let Some(mut f) = Folha::nova(toda.right, toda.bottom) else { return };
        f.encher(toda, [0x16, 0x18, 0x1d]);
        match &self.lido {
            Lido::Foto(p) => {
                // `p.x` e `p.y` são de quem a pôs no meio do tamanho maior.
                f.papel(p, (m.right - p.w as i32) / 2 - p.x, (m.bottom - p.h as i32) / 2 - p.y);
            }
            Lido::Texto(t) => {
                let d = (18. * self.k) as i32;
                let salvo = SaveDC(f.dc);
                IntersectClipRect(f.dc, m.left, m.top, m.right, m.bottom);
                SelectObject(f.dc, self.letras.fonte);
                SetBkMode(f.dc, TRANSPARENT);
                SetTextColor(f.dc, COLORREF(0xe6e2e0));
                let mut r = RECT { left: d, top: d - self.rolado, right: m.right - d, bottom: m.bottom };
                let mut t = t.clone();
                if !t.is_empty() {
                    DrawTextW(f.dc, &mut t, &mut r, DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_EXPANDTABS | DT_NOCLIP);
                }
                let _ = RestoreDC(f.dc, salvo);
            }
            Lido::Nada => {
                if let Some(i) = self.figuras.iter().flatten().find_map(|p| self.icones.pegar(&p.chave)) {
                    f.imagem(i.pontos(), (m.right - i.w as i32) / 2, (m.bottom - i.h as i32) / 2, 256);
                }
            }
        }
        f.encher(RECT { top: m.bottom, ..toda }, [0x1e, 0x21, 0x28]);
        let peso = self.tamanho.map(|t| format!("  ·  {}", quanto_pesa(t))).unwrap_or_default();
        let y = m.bottom + (toda.bottom - m.bottom - self.letras.linha) / 2;
        self.letras.escrever(&mut f, &format!("{}{peso}", self.nome), RECT { left: 8, top: y, right: toda.right - 8, bottom: y + self.letras.linha });
        let _ = GdiFlush();
        let _ = BitBlt(dc, 0, 0, toda.right, toda.bottom, f.dc, 0, 0, SRCCOPY);
    }
}

unsafe extern "system" fn da_espiada(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut p = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut p);
            na_vista(|v| {
                v.pintar(dc);
                if let Some((p, _)) = v.toca.as_ref().filter(|_| v.tipo == Tipo::Video) {
                    let _ = p.UpdateVideo();
                }
            });
            let _ = EndPaint(h, &p);
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        LEU => leu(),
        FIGURA => invalidar(h, None),
        WM_MOUSEWHEEL => {
            let passo = (wp.0 >> 16) as u16 as i16 as i32;
            na_vista(|v| {
                let alto = if let Lido::Texto(t) = &v.lido { t.iter().filter(|c| **c == 10).count() as i32 * v.letras.linha } else { 0 };
                v.rolado = (v.rolado - passo * v.letras.linha * 3 / 120).clamp(0, alto.max(0));
            });
            invalidar(h, None);
        }
        WM_LBUTTONUP | WM_CLOSE => fechar(),
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

/// Nas provas: a janela aberta, em memória.
#[cfg(test)]
pub(super) unsafe fn retrato() -> Option<(u32, u32, Vec<u8>, bool)> {
    na_vista(|v| {
        let r = v.inteira();
        let mut f = Folha::nova(r.right, r.bottom)?;
        v.pintar(f.dc);
        let px = f.px().iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        Some((r.right as u32, r.bottom as u32, px, v.toca.is_some()))
    }).flatten()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn o_texto_de_cada_jeito() {
        let s = |b: &[u8]| decifrar(b).map(|v| String::from_utf16_lossy(&v));
        assert_eq!(s("olá ção".as_bytes()).as_deref(), Some("olá ção"));
        assert_eq!(s(b"\xef\xbb\xbfoi").as_deref(), Some("oi"));
        assert_eq!(s(b"\xff\xfeo\0i\0").as_deref(), Some("oi"));
        assert_eq!(s(b"\xfe\xff\0o\0i").as_deref(), Some("oi"));
        assert_eq!(s(b"a\xe7\xe3o de antes").as_deref(), Some("ação de antes"));
        assert_eq!(s(&"ção".as_bytes()[..3]).as_deref(), Some("ç"), "cortado no meio da letra");
        assert_eq!(s(b"MZ\0\0"), None);
        assert_eq!((quanto_pesa(12), quanto_pesa(1536), quanto_pesa(5 << 20)), ("12 bytes".into(), "1,5 KB".into(), "5,0 MB".into()));
    }

    #[test]
    fn o_que_esta_na_nuvem_nao_e_aberto() {
        let c = |ext: &str| Coisa { chave: "x".into(), nome: "x".into(), caminho: "x".into(), ext: ext.into(), pasta: false, fraco: false, na_nuvem: false, data: 0, especial: None };
        assert_eq!([tipo(&c("png")), tipo(&c("txt")), tipo(&c("mkv")), tipo(&c("mp3")), tipo(&c("exe"))], [Tipo::Foto, Tipo::Texto, Tipo::Video, Tipo::Som, Tipo::Outro]);
        assert_eq!(tipo(&Coisa { na_nuvem: true, ..c("png") }), Tipo::Outro);
        assert_eq!(tipo(&Coisa { pasta: true, ..c("txt") }), Tipo::Outro);
    }
}

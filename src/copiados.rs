//! O QUE FOI COPIADO (Win+V): os últimos textos e imagens, para colar de novo. A tela dele é `copiados_vidro`.
//!
//! SÓ NA MEMÓRIA, E COM LIMITE. Nada daqui vai para o disco nem para registro nenhum: é texto da pessoa. Ao
//! desligar a opção, ou ao sair do Matrix, some tudo. O peso é o de cada cópia já comprimida pelo Windows
//! (`XPRESS`), sem perder um ponto da imagem.
//!
//! O QUE NÃO SE GUARDA. O gerenciador de senhas marca a cópia dele com um destes formatos, e aqui ela nem é
//! lida: "ExcludeClipboardContentFromMonitorProcessing", "Clipboard Viewer Ignore", e
//! "CanIncludeInClipboardHistory" com zero (ou que não se consegue ler).
//!
//! O TEXTO DAS IMAGENS é lido pelo Windows, neste PC, e só quando a lista é aberta (`copiados_texto`).
//!
//! NUMA THREAD SÓ DELE. Ler uma cópia pode esperar o programa que copiou, e o laço do Matrix não espera por
//! ninguém. Parada, ela dorme até o Windows avisar de uma cópia nova.
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Compression::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Quantas cópias ficam, e o peso de todas juntas. A fixada não sai para dar lugar a outra.
const QUANTAS: usize = 50;
const PESO: usize = 32 << 20;
/// O que as fixadas podem pesar: as novas sempre têm onde caber.
const PESO_FIXO: usize = 24 << 20;
/// O maior texto e a maior imagem (sem comprimir). O texto é o limite do histórico do Windows; a imagem, uma
/// tela 8K inteira.
const MAIOR_TEXTO: usize = 1 << 20;
const MAIOR_IMAGEM: usize = 140 << 20;
/// A imagem pequena da lista.
const MINI: (i32, i32) = (420, 110);
const TEXTO: u32 = 13;
const DIB: u32 = 8;
const DIB_V5: u32 = 17;

/// Um formato da área de transferência, comprimido.
struct Parte {
    formato: u32,
    bytes: Vec<u8>,
    /// O tamanho sem comprimir; igual ao de `bytes`: não compensou.
    cru: usize,
}

/// O que se vê de uma cópia.
pub struct Mostra {
    pub texto: String,
    pub detalhe: String,
    /// Largura, altura e os pontos.
    pub mini: Option<(u32, u32, Vec<u8>)>,
    /// O começo do texto, pronto para a busca.
    busca: String,
}

#[derive(Clone)]
pub struct Copiado {
    pub id: u64,
    pub fixo: bool,
    pub mostra: Arc<Mostra>,
    partes: Arc<Vec<Parte>>,
    peso: usize,
    /// Para reconhecer a mesma cópia: o resumo do conteúdo e o tamanho.
    marca: (u64, usize),
    /// O texto que há numa imagem; vazio, não há. Ainda não lida: nada.
    lido: Arc<OnceLock<String>>,
}

impl Copiado {
    /// O texto da imagem, se já foi lido e há algum.
    pub fn texto_da_imagem(&self) -> Option<&str> {
        self.lido.get().map(String::as_str).filter(|s| !s.is_empty())
    }
    /// `busca`: já simplificada por `simples`. Todas as palavras, em qualquer ordem.
    pub fn tem(&self, busca: &str) -> bool {
        let lido = self.texto_da_imagem().map(simples).unwrap_or_default();
        busca.split_whitespace().all(|p| self.mostra.busca.contains(p) || lido.contains(p))
    }
}

/// Sem acentos e sem maiúsculas: "acao" acha "Ação".
pub fn simples(s: &str) -> String {
    s.chars().map(crate::sources::sem_acento).flat_map(char::to_lowercase).map(crate::sources::sem_acento).collect()
}

static GUARDADOS: Mutex<Vec<Copiado>> = Mutex::new(Vec::new());
static OUVINTE: AtomicUsize = AtomicUsize::new(0);
/// O número da área de transferência quando a última guardada entrou nela, e qual é.
static ATUAL: Mutex<(u32, u64)> = Mutex::new((0, 0));

fn com<T>(f: impl FnOnce(&mut Vec<Copiado>) -> T) -> T {
    f(&mut GUARDADOS.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn lista() -> Vec<Copiado> {
    com(|v| v.clone())
}

/* ---------------- guardar ---------------- */

/// A nova vai para o alto. Uma igual já guardada sobe, com o fixado dela.
fn entrar(v: &mut Vec<Copiado>, mut novo: Copiado) -> u64 {
    if let Some(i) = v.iter().position(|c| c.marca == novo.marca) {
        let velho = v.remove(i);
        (novo.fixo, novo.id, novo.lido) = (velho.fixo, velho.id, velho.lido);
    }
    let id = novo.id;
    v.insert(0, novo);
    podar(v);
    id
}

/// Saem as mais velhas, até caber. Fixada nunca, nem a que acabou de chegar.
fn podar(v: &mut Vec<Copiado>) {
    while v.len() > QUANTAS || v.iter().map(|c| c.peso).sum::<usize>() > PESO {
        match v.iter().rposition(|c| !c.fixo).filter(|i| *i > 0) {
            Some(i) => drop(v.remove(i)),
            None => return,
        }
    }
}

/// Fixa ou solta. `false`: as fixadas já ocupam o que podem.
pub fn fixar(id: u64) -> bool {
    com(|v| {
        let (n, peso) = v.iter().filter(|c| c.fixo && c.id != id).fold((0, 0), |a, c| (a.0 + 1, a.1 + c.peso));
        let Some(c) = v.iter_mut().find(|c| c.id == id) else { return true };
        if !c.fixo && (n + 1 >= QUANTAS || peso + c.peso > PESO_FIXO) {
            return false;
        }
        c.fixo = !c.fixo;
        true
    })
}

/// Apaga uma. A que ainda está na área de transferência sai dela também: quem apaga não quer mais colar.
pub fn apagar(id: u64) {
    com(|v| v.retain(|c| c.id != id));
    recado(APAGOU, id as usize, 0);
}

/// Apaga todas as não fixadas; se só há fixadas, elas.
pub fn apagar_tudo() {
    let foram: Vec<u64> = com(|v| {
        let so_fixas = v.iter().all(|c| c.fixo);
        let (saem, ficam) = std::mem::take(v).into_iter().partition(|c| so_fixas || !c.fixo);
        *v = ficam;
        let saem: Vec<Copiado> = saem;
        saem.iter().map(|c| c.id).collect()
    });
    for id in foram {
        recado(APAGOU, id as usize, 0);
    }
}

/* ---------------- a área de transferência ---------------- */

struct Aberta;
impl Aberta {
    fn nova(h: HWND) -> Option<Aberta> {
        // Quem copiou, ou outro que também ouve, pode estar com ela.
        (0..20)
            .any(|i| {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(15));
                }
                unsafe { OpenClipboard(h) }.is_ok()
            })
            .then_some(Aberta)
    }
}
impl Drop for Aberta {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn formato(nome: PCWSTR) -> u32 {
    unsafe { RegisterClipboardFormatW(nome) }
}

fn ha(f: u32) -> bool {
    unsafe { IsClipboardFormatAvailable(f) }.is_ok()
}

/// Os bytes de um formato, se não passarem do limite.
unsafe fn bytes(f: u32, limite: usize) -> Option<Vec<u8>> {
    let g = HGLOBAL(GetClipboardData(f).ok()?.0);
    let n = GlobalSize(g);
    if n == 0 || n > limite {
        return None;
    }
    let p = GlobalLock(g) as *const u8;
    if p.is_null() {
        return None;
    }
    let v = std::slice::from_raw_parts(p, n).to_vec();
    let _ = GlobalUnlock(g);
    Some(v)
}

/// Quem copiou pediu para não guardar? Com a área aberta.
unsafe fn proibido() -> bool {
    if ha(formato(w!("ExcludeClipboardContentFromMonitorProcessing"))) || ha(formato(w!("Clipboard Viewer Ignore"))) {
        return true;
    }
    let pode = formato(w!("CanIncludeInClipboardHistory"));
    ha(pode) && !bytes(pode, 4096).and_then(|b| Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?))).is_some_and(|n| n != 0)
}

/// O que está copiado agora, cru: o primeiro é o que manda.
unsafe fn ler() -> Option<Vec<(u32, Vec<u8>)>> {
    if proibido() {
        return None;
    }
    if ha(TEXTO) {
        let mut t = bytes(TEXTO, MAIOR_TEXTO)?;
        // O texto acaba no primeiro zero; o resto é sobra da memória de quem copiou.
        let fim = t.chunks_exact(2).position(|c| c == [0, 0]).unwrap_or(t.len() / 2);
        t.truncate(fim * 2);
        if t.is_empty() {
            return None;
        }
        t.extend([0, 0]);
        let mut v = vec![(TEXTO, t)];
        // Com as cores e os links de onde veio.
        for f in [formato(w!("HTML Format")), formato(w!("Rich Text Format"))] {
            if ha(f) {
                v.extend(bytes(f, MAIOR_TEXTO).map(|b| (f, b)));
            }
        }
        return Some(v);
    }
    // O Windows inventa um dos dois a partir do outro: o de verdade vem primeiro.
    let mut f = 0;
    let dib = loop {
        f = EnumClipboardFormats(f);
        if f == 0 || f == DIB || f == DIB_V5 {
            break f;
        }
    };
    if dib == 0 {
        return None;
    }
    let mut v = vec![(dib, bytes(dib, MAIOR_IMAGEM)?)];
    // A do navegador traz também o PNG, que guarda o fundo transparente.
    let png = formato(w!("PNG"));
    if ha(png) {
        v.extend(bytes(png, PESO / 4).map(|b| (png, b)));
    }
    Some(v)
}

unsafe fn por(formato: u32, b: &[u8]) -> Result<()> {
    let g = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
    let p = GlobalLock(g) as *mut u8;
    if !p.is_null() {
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
        let _ = GlobalUnlock(g);
        if SetClipboardData(formato, HANDLE(g.0)).is_ok() {
            return Ok(());
        }
    }
    let _ = GlobalFree(g);
    Err(Error::from(E_FAIL))
}

/// O texto copiado, para um campo daqui (ver `executar_vidro`).
pub unsafe fn texto_da_area(h: HWND) -> Option<String> {
    let _a = Aberta::nova(h)?;
    let b = bytes(TEXTO, MAIOR_TEXTO)?;
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    Some(String::from_utf16_lossy(&u))
}

pub unsafe fn por_texto(h: HWND, s: &str) -> bool {
    let b: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    let Some(_a) = Aberta::nova(h) else { return false };
    EmptyClipboard().is_ok() && por(TEXTO, &b).is_ok()
}

/* ---------------- comprimir ---------------- */

unsafe fn comprimir(b: Vec<u8>) -> (Vec<u8>, usize) {
    let cru = b.len();
    // Pouca coisa não compensa.
    if cru < 512 {
        return (b, cru);
    }
    let mut c = COMPRESSOR_HANDLE::default();
    if CreateCompressor(COMPRESS_ALGORITHM_XPRESS, None, &mut c).is_err() {
        return (b, cru);
    }
    // Do mesmo tamanho: se não couber, não compensou.
    let mut saida = vec![0u8; cru];
    let mut n = 0;
    let deu = Compress(c, Some(b.as_ptr().cast()), cru, Some(saida.as_mut_ptr().cast()), cru, &mut n).is_ok() && n < cru;
    let _ = CloseCompressor(c);
    if !deu {
        return (b, cru);
    }
    // Uma cópia do tamanho certo, em vez de encolher a grande no lugar.
    (saida[..n].to_vec(), cru)
}

unsafe fn descomprimir(p: &Parte) -> Option<Vec<u8>> {
    if p.bytes.len() == p.cru {
        return Some(p.bytes.clone());
    }
    let mut d = DECOMPRESSOR_HANDLE::default();
    CreateDecompressor(COMPRESS_ALGORITHM_XPRESS, None, &mut d).ok()?;
    let mut v = vec![0u8; p.cru];
    let mut n = 0;
    let deu = Decompress(d, Some(p.bytes.as_ptr().cast()), p.bytes.len(), Some(v.as_mut_ptr().cast()), v.len(), Some(&mut n)).is_ok() && n == p.cru;
    let _ = CloseDecompressor(d);
    deu.then_some(v)
}

/* ---------------- o que se vê ---------------- */

/// O começo do texto, com os espaços e as linhas em branco juntados, e quantas letras há.
fn resumo(t: &[u8]) -> (String, String) {
    let u: Vec<u16> = t.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    let quantas = u.len();
    let comeco = String::from_utf16_lossy(&u[..quantas.min(4000)]);
    let mut s = String::new();
    for p in comeco.split_whitespace() {
        if !s.is_empty() {
            s.push(' ');
        }
        s.extend(p.chars().take(300));
        if s.len() > 300 {
            break;
        }
    }
    if s.is_empty() {
        s = "(só espaços)".into();
    }
    (s, if quantas == 1 { "1 letra".into() } else { format!("{} letras", milhares(quantas)) })
}

fn milhares(n: usize) -> String {
    let s = n.to_string();
    let mut r = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            r.push('.');
        }
        r.push(c);
    }
    r
}

/// Onde os pontos começam num DIB e o tamanho dele. Vem de outro programa: tudo é conferido antes de usar.
fn medidas(b: &[u8]) -> Option<(usize, i32, i32)> {
    let u = |i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    let (cab, w, h) = (u(0)? as usize, u(4)? as i32, u(8)? as i32);
    let bits = u32::from(u16::from_le_bytes(b.get(14..16)?.try_into().ok()?));
    let (jeito, cores) = (u(16)?, u(32)? as usize);
    if cab < 40 || cab > 4096 || w <= 0 || h == 0 || h == i32::MIN || w > 40_000 || h.abs() > 40_000 || !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32) || !matches!(jeito, 0 | 3) {
        return None;
    }
    let mascaras = if jeito == 3 && cab == 40 { 12 } else { 0 };
    let paleta = if cores > 0 { cores } else if bits <= 8 { 1 << bits } else { 0 };
    let inicio = cab.checked_add(mascaras)?.checked_add(paleta.checked_mul(4)?)?;
    let passo = (w as usize * bits as usize).div_ceil(32) * 4;
    (b.len() >= inicio.checked_add(passo * h.unsigned_abs() as usize)?).then_some((inicio, w, h))
}

/// A imagem no tamanho que cabe em `cabe`, feita pelo Windows, que entende todos os jeitos de um DIB.
unsafe fn encolher(b: &[u8], cabe: (i32, i32)) -> Option<(u32, u32, Vec<u8>)> {
    let (inicio, w, h) = medidas(b)?;
    let k = (cabe.0 as f32 / w as f32).min(cabe.1 as f32 / h.abs() as f32).min(1.);
    let (mw, mh) = (((w as f32 * k) as i32).max(1), ((h.abs() as f32 * k) as i32).max(1));
    // O cabeçalho pode vir desalinhado.
    let mut cab = vec![0u32; inicio.div_ceil(4)];
    std::ptr::copy_nonoverlapping(b.as_ptr(), cab.as_mut_ptr().cast(), inicio);
    let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: mw, biHeight: -mh, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
    let mut pontos = std::ptr::null_mut();
    let folha = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut pontos, None, 0).ok()?;
    let dc = CreateCompatibleDC(None);
    let antes = SelectObject(dc, folha);
    SetStretchBltMode(dc, HALFTONE);
    let deu = StretchDIBits(dc, 0, 0, mw, mh, 0, 0, w, h.abs(), Some(b.as_ptr().add(inicio).cast()), cab.as_ptr().cast(), DIB_RGB_COLORS, SRCCOPY) != 0;
    let _ = GdiFlush();
    let mut v = std::slice::from_raw_parts(pontos as *const u8, (mw * mh * 4) as usize).to_vec();
    v.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    SelectObject(dc, antes);
    let _ = DeleteDC(dc);
    let _ = DeleteObject(folha);
    deu.then_some((mw as u32, mh as u32, v))
}

unsafe fn montar(cru: Vec<(u32, Vec<u8>)>) -> Option<Copiado> {
    use std::hash::Hasher;
    static N: AtomicU64 = AtomicU64::new(1);
    let (f, principal) = cru.first()?;
    let mut r = std::collections::hash_map::DefaultHasher::new();
    r.write(principal);
    let marca = (r.finish(), principal.len());
    let mostra = if *f == TEXTO {
        let (texto, detalhe) = resumo(principal);
        let u: Vec<u16> = principal.chunks_exact(2).take(4000).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        Mostra { texto, detalhe, mini: None, busca: simples(&String::from_utf16_lossy(&u)) }
    } else {
        let (_, w, h) = medidas(principal)?;
        Mostra { texto: String::new(), detalhe: format!("Imagem de {w} × {}", h.abs()), mini: Some(encolher(principal, MINI)?), busca: "imagem".into() }
    };
    let partes: Vec<Parte> = cru
        .into_iter()
        .map(|(formato, b)| {
            let (bytes, cru) = comprimir(b);
            Parte { formato, bytes, cru }
        })
        .collect();
    let peso = partes.iter().map(|p| p.bytes.len()).sum::<usize>() + mostra.mini.as_ref().map_or(0, |m| m.2.len());
    // Uma só não toma o lugar de todas.
    (peso <= PESO / 2).then(|| Copiado { id: N.fetch_add(1, Ordering::Relaxed), fixo: false, mostra: Arc::new(mostra), partes: Arc::new(partes), peso, marca, lido: Arc::default() })
}

/* ---------------- quem ouve ---------------- */

const COLAR: u32 = WM_APP + 0x40;
const APAGOU: u32 = WM_APP + 0x41;
const COLAR_TEXTO: u32 = WM_APP + 0x42;
const RELOGIO: usize = 1;
/// Um programa que copia várias vezes seguidas (planilhas fazem isso) é lido uma vez.
const JUNTA: u32 = 40;

fn recado(m: u32, w: usize, l: isize) -> bool {
    let h = OUVINTE.load(Ordering::Acquire);
    h != 0 && unsafe { PostMessageW(HWND(h as *mut _), m, WPARAM(w), LPARAM(l)) }.is_ok()
}

/// Põe esta na área de transferência e, se `alvo` voltar para a frente, cola nela.
pub fn colar(id: u64, alvo: usize) {
    recado(COLAR, id as usize, alvo as isize);
}

/// Cola só o texto que há numa imagem.
pub fn colar_texto(id: u64, alvo: usize) {
    recado(COLAR_TEXTO, id as usize, alvo as isize);
}

fn numero() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// O Windows deixa neste processo a última cópia lida, crua, até a área ser aberta de novo: 32 MB por foto 4K.
/// A que se cola daqui não sai assim: o dono dela é o Matrix, e ela fica até a próxima cópia.
fn soltar_a_crua(h: HWND, cruas: &[(u32, Vec<u8>)]) {
    if cruas.iter().map(|c| c.1.len()).sum::<usize>() > 1 << 20 {
        drop(Aberta::nova(h));
    }
}

unsafe fn guardar(h: HWND) {
    let n = numero();
    if ATUAL.lock().unwrap_or_else(|e| e.into_inner()).0 == n {
        return;
    }
    let cru = {
        let Some(_a) = Aberta::nova(h) else { return };
        ler()
    };
    soltar_a_crua(h, cru.as_deref().unwrap_or_default());
    if let Some(novo) = cru.and_then(|c| montar(c)) {
        let id = com(|v| entrar(v, novo));
        *ATUAL.lock().unwrap_or_else(|e| e.into_inner()) = (n, id);
        crate::copiados_vidro::chegou();
    }
}

unsafe fn na_area(h: HWND, id: u64) -> bool {
    let Some(c) = com(|v| {
        // A que se usa vai para o alto, como se acabasse de ser copiada.
        let i = v.iter().position(|c| c.id == id)?;
        let c = v.remove(i);
        v.insert(0, c.clone());
        Some(c)
    }) else { return false };
    let mut cruas = Vec::with_capacity(c.partes.len());
    for p in c.partes.iter() {
        cruas.extend(descomprimir(p).map(|b| (p.formato, b)));
    }
    let feito = {
        let Some(_a) = Aberta::nova(h) else { return false };
        EmptyClipboard().is_ok() && cruas.iter().filter(|(f, b)| por(*f, b).is_ok()).count() > 0
    };
    if feito {
        *ATUAL.lock().unwrap_or_else(|e| e.into_inner()) = (numero(), id);
    }
    feito
}

/// Ctrl+V na janela de onde se veio, só com ela na frente e sem nenhuma tecla do atalho ainda apertada.
unsafe fn apertar_colar(alvo: usize) {
    if alvo == 0 || cfg!(test) {
        return;
    }
    let ate = Instant::now() + Duration::from_millis(1200);
    let raiz = |h: HWND| GetAncestor(h, GA_ROOT);
    let alvo = raiz(HWND(alvo as *mut _));
    let livre = || [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_RETURN].iter().all(|k| GetAsyncKeyState(k.0 as i32) >= 0);
    while raiz(GetForegroundWindow()) != alvo || !livre() {
        if Instant::now() > ate {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let t = |k: VIRTUAL_KEY, sobe: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: k, dwFlags: if sobe { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } };
    SendInput(&[t(VK_CONTROL, false), t(VK_V, false), t(VK_V, true), t(VK_CONTROL, true)], std::mem::size_of::<INPUT>() as i32);
}

unsafe extern "system" fn ouvir(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_CLIPBOARDUPDATE => {
            SetTimer(h, RELOGIO, JUNTA, None);
        }
        WM_TIMER if wp.0 == RELOGIO => {
            let _ = KillTimer(h, RELOGIO);
            guardar(h);
        }
        COLAR => {
            if na_area(h, wp.0 as u64) {
                apertar_colar(lp.0 as usize);
            }
        }
        COLAR_TEXTO => {
            let t = com(|v| v.iter().find(|c| c.id == wp.0 as u64).and_then(|c| c.texto_da_imagem().map(str::to_string)));
            // Entra na lista como qualquer texto copiado.
            if t.is_some_and(|t| por_texto(h, &t)) {
                apertar_colar(lp.0 as usize);
            }
        }
        APAGOU => {
            let mut a = ATUAL.lock().unwrap_or_else(|e| e.into_inner());
            if a.1 == wp.0 as u64 && a.0 == numero() {
                if let Some(_a) = Aberta::nova(h) {
                    let _ = EmptyClipboard();
                }
                *a = (numero(), 0);
            }
        }
        WM_DESTROY => PostQuitMessage(0),
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

unsafe fn criar() -> Result<HWND> {
    let i = GetModuleHandleW(None)?;
    // A segunda vez falha, e não faz falta.
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(ouvir), hInstance: i.into(), lpszClassName: w!("matrix-copiados-ouvinte"), ..Default::default() });
    let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("matrix-copiados-ouvinte"), w!("Copiados do Matrix"), WINDOW_STYLE(0), 0, 0, 0, 0, HWND_MESSAGE, None, i, None)?;
    AddClipboardFormatListener(h).inspect_err(|_| {
        let _ = DestroyWindow(h);
    })?;
    Ok(h)
}

struct Vivo(usize, Option<std::thread::JoinHandle<()>>);

impl Vivo {
    fn novo() -> Option<Vivo> {
        let (tx, rx) = std::sync::mpsc::channel();
        let j = std::thread::Builder::new()
            .name("matrix-copiados".into())
            .spawn(move || unsafe {
                let h = match criar() {
                    Ok(h) => h,
                    Err(e) => {
                        eprintln!("copiados: não deu para ouvir a área de transferência ({e})");
                        return;
                    }
                };
                let _ = tx.send(h.0 as usize);
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                    DispatchMessageW(&m);
                }
            })
            .ok()?;
        let h = rx.recv().ok()?;
        OUVINTE.store(h, Ordering::Release);
        Some(Vivo(h, Some(j)))
    }
}

impl Drop for Vivo {
    fn drop(&mut self) {
        OUVINTE.store(0, Ordering::Release);
        unsafe {
            let h = HWND(self.0 as *mut _);
            let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.1.take() {
            let _ = t.join();
        }
        com(|v| *v = Vec::new());
        *ATUAL.lock().unwrap_or_else(|e| e.into_inner()) = (0, 0);
    }
}

thread_local! {
    static VIVO: RefCell<Option<Vivo>> = const { RefCell::new(None) };
}

/// Liga ou desliga. `false`: pediram para ligar e o Windows não deixou, e a tecla fica com ele.
pub fn acertar(quer: bool) -> bool {
    VIVO.with(|v| {
        let mut v = v.borrow_mut();
        if quer != v.is_some() {
            *v = None;
            if quer {
                *v = Vivo::novo();
            }
        }
        !quer || v.is_some()
    })
}

#[path = "copiados_texto.rs"]
mod texto;
pub use texto::ler_as_imagens;

#[cfg(test)]
#[path = "copiados_testes.rs"]
pub mod testes;

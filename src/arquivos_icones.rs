//! OS ÍCONES E AS MINIATURAS DOS ARQUIVOS, lidos fora do desenho. Só o que está à vista agora: cada pedido
//! novo toma o lugar do anterior, e uma pasta de cem mil fotos não deixa fila atrás de quem rola.
//!
//! O ÍCONE É O DA EXTENSÃO, lido uma vez para todos os arquivos dela. Só programa, atalho e ícone têm um
//! próprio. A MINIATURA é a do Windows, só de imagem e vídeo, e nunca de um arquivo que está na nuvem:
//! pedi-la o baixaria.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Memory::{HeapAlloc, HeapCreate, HeapDestroy, HeapFree, HEAP_FLAGS, HEAP_ZERO_MEMORY};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

/// Até onde se volta sem ler de novo, na conta das imagens abertas.
const ALCANCE: usize = 48 << 20;
/// As que saíram da vista há pouco ficam abertas; as de antes, apertadas sem perda nenhuma.
const ABERTAS: usize = 12 << 20;
/// Abaixo disto não vale apertar.
const PEQUENA: usize = 8 << 10;
/// Quantas chaves, contando as que não têm imagem: uma pasta de cem mil fotos quebradas não junta cem mil.
const GUARDA_CHAVES: usize = 1024;
/// Um ícone e uma miniatura podem ser lidos ao mesmo tempo: um vídeo lento não segura os ícones.
const THREADS: usize = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum Como {
    Pasta,
    /// O ícone de todos os desta extensão.
    Extensao,
    /// O do próprio arquivo.
    Proprio,
    Miniatura,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pedido {
    pub chave: String,
    pub caminho: PathBuf,
    pub como: Como,
    pub lado: i32,
}

/// Uma pilha de memória só das imagens. Na pilha comum elas ficariam entre outras coisas, e os buracos
/// deixados ao fechar a janela não voltariam para o Windows; esta é desfeita inteira.
struct Pilha(HANDLE);
// As funções dela têm trava própria.
unsafe impl Send for Pilha {}
unsafe impl Sync for Pilha {}
impl Drop for Pilha {
    fn drop(&mut self) {
        let _ = unsafe { HeapDestroy(self.0) };
    }
}

/// Uns bytes nessa pilha.
struct Bytes {
    p: *mut u8,
    n: usize,
    pilha: Arc<Pilha>,
}
// Um dono só, como num `Vec`.
unsafe impl Send for Bytes {}
unsafe impl Sync for Bytes {}
impl Bytes {
    fn zeros(pilha: &Arc<Pilha>, n: usize) -> Option<Bytes> {
        let p = unsafe { HeapAlloc(pilha.0, HEAP_ZERO_MEMORY, n.max(1)) } as *mut u8;
        (!p.is_null()).then(|| Bytes { p, n, pilha: pilha.clone() })
    }
}
impl Drop for Bytes {
    fn drop(&mut self) {
        let _ = unsafe { HeapFree(self.pilha.0, HEAP_FLAGS(0), Some(self.p as *const _)) };
    }
}
impl std::ops::Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.p, self.n) }
    }
}
impl std::ops::DerefMut for Bytes {
    fn deref_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.p, self.n) }
    }
}

/// Uma imagem, com a cor já multiplicada pelo alfa.
pub struct Foto {
    pub w: u32,
    pub h: u32,
    px: Bytes,
}
impl Foto {
    pub fn pontos(&self) -> (u32, u32, &[u8]) {
        (self.w, self.h, &self.px)
    }

    /// Cada ponto vira a diferença para o anterior, que num desenho é quase sempre pequena, e o compressor do
    /// próprio Windows faz o resto. `None`: não encolheu o bastante para valer.
    fn apertar(&self) -> Option<Foto> {
        let mut d = vec![0u8; self.px.len()];
        d[..4].copy_from_slice(&self.px[..4]);
        for i in 4..d.len() {
            d[i] = self.px[i].wrapping_sub(self.px[i - 4]);
        }
        let mut saida = vec![0u8; d.len() * 7 / 8];
        let mut n = 0;
        let r = unsafe { RtlCompressBuffer(XPRESS, d.as_ptr(), d.len() as u32, saida.as_mut_ptr(), saida.len() as u32, 4096, &mut n, mesa().as_mut_ptr().cast()) };
        if r != 0 {
            return None;
        }
        let mut px = Bytes::zeros(&self.px.pilha, n as usize)?;
        px.copy_from_slice(&saida[..n as usize]);
        Some(Foto { w: self.w, h: self.h, px })
    }

    fn abrir(&self) -> Option<Foto> {
        let mut px = Bytes::zeros(&self.px.pilha, (self.w * self.h * 4) as usize)?;
        let mut n = 0;
        let r = unsafe { RtlDecompressBufferEx(XPRESS, px.as_mut_ptr(), px.len() as u32, self.px.as_ptr(), self.px.len() as u32, &mut n, mesa().as_mut_ptr().cast()) };
        if r != 0 || n as usize != px.len() {
            return None;
        }
        let mut antes = 0u32;
        for p in px.chunks_exact_mut(4) {
            let d = u32::from_ne_bytes([p[0], p[1], p[2], p[3]]);
            // As quatro somas de um byte de uma vez, sem o vai-um passar de uma para a outra.
            antes = ((antes & 0x7f7f_7f7f) + (d & 0x7f7f_7f7f)) ^ ((antes ^ d) & 0x8080_8080);
            p.copy_from_slice(&antes.to_ne_bytes());
        }
        Some(Foto { w: self.w, h: self.h, px })
    }
}

const XPRESS: u16 = 3;
#[link(name = "ntdll")]
extern "system" {
    fn RtlGetCompressionWorkSpaceSize(formato: u16, para_apertar: *mut u32, para_abrir: *mut u32) -> i32;
    fn RtlCompressBuffer(formato: u16, de: *const u8, n: u32, para: *mut u8, cabe: u32, pedaco: u32, feitos: *mut u32, mesa: *mut core::ffi::c_void) -> i32;
    fn RtlDecompressBufferEx(formato: u16, para: *mut u8, cabe: u32, de: *const u8, n: u32, feitos: *mut u32, mesa: *mut core::ffi::c_void) -> i32;
}
/// O espaço de trabalho do compressor.
fn mesa() -> Vec<u64> {
    let (mut a, mut b) = (0, 0);
    let _ = unsafe { RtlGetCompressionWorkSpaceSize(XPRESS, &mut a, &mut b) };
    vec![0; (a.max(b) as usize).div_ceil(8).max(1)]
}

#[derive(Clone)]
struct Guardado {
    b: Option<Arc<Foto>>,
    apertada: bool,
    /// Não encolhe: fica aberta.
    teimosa: bool,
    uso: u64,
}
impl Guardado {
    /// Quanto ocupa, e quanto ocuparia aberta.
    fn pesa(&self) -> (usize, usize) {
        self.b.as_ref().map_or((0, 0), |b| (b.px.len(), (b.w * b.h * 4) as usize))
    }
}

#[derive(Default)]
struct Dentro {
    fila: Vec<Pedido>,
    lendo: Vec<String>,
    /// O que está à vista e ainda não foi pintado: não sai, ou seria lido sem fim.
    queridos: HashSet<String>,
    prontos: HashMap<String, Guardado>,
    bytes: usize,
    /// O que os guardados ocupariam se estivessem todos abertos.
    alcance: usize,
    uso: u64,
    acabou: bool,
}

/// As threads e o que elas leram. Largado, tudo se solta.
pub struct Icones(Arc<(Mutex<Dentro>, Condvar)>);

impl Icones {
    pub fn novo(avisar: impl Fn() + Send + Sync + 'static) -> Icones {
        let d: Arc<(Mutex<Dentro>, Condvar)> = Default::default();
        let avisar = Arc::new(avisar);
        let pilha = unsafe { HeapCreate(HEAP_FLAGS(0), 0, 0) }.ok().map(|h| Arc::new(Pilha(h)));
        for n in 0..THREADS {
            let Some(pilha) = pilha.clone() else { break };
            let (d, avisar) = (d.clone(), avisar.clone());
            let _ = std::thread::Builder::new().name("matrix-icones-pasta".into()).spawn(move || {
                crate::covers::init_com();
                crate::arquivos_motor::sem_perguntas();
                let trava = || d.0.lock().unwrap_or_else(|e| e.into_inner());
                let mut g = trava();
                while !g.acabou {
                    // A segunda thread não lê miniatura: há sempre uma livre para os ícones.
                    let serve = |p: &Pedido| n == 0 || p.como != Como::Miniatura;
                    let Some(i) = g.fila.iter().position(serve) else {
                        g = d.1.wait(g).unwrap_or_else(|e| e.into_inner());
                        continue;
                    };
                    let p = g.fila.remove(i);
                    g.lendo.push(p.chave.clone());
                    drop(g);
                    let b = unsafe { ler(&p, &pilha) }.map(Arc::new);
                    g = trava();
                    g.lendo.retain(|c| *c != p.chave);
                    if g.acabou {
                        return;
                    }
                    g.guardar(p.chave, b);
                    drop(g);
                    avisar();
                    g = trava();
                    // Fora da trava: apertar leva perto de um milissegundo, e a tela pode estar pedindo ícones.
                    while let Some((c, foto)) = g.para_apertar().filter(|_| !g.acabou) {
                        drop(g);
                        let menor = foto.apertar().map(Arc::new);
                        g = trava();
                        g.trocar(&c, &foto, menor);
                    }
                }
            });
        }
        Icones(d)
    }

    fn com<T>(&self, f: impl FnOnce(&mut Dentro) -> T) -> T {
        f(&mut self.0 .0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// O que está à vista agora, na ordem em que se quer. O que ainda esperava e saiu da vista é esquecido.
    pub fn querer(&self, v: Vec<Pedido>) {
        self.com(|g| {
            g.fila.clear();
            g.queridos.clear();
            for p in v {
                g.queridos.insert(p.chave.clone());
                if !g.prontos.contains_key(&p.chave) && !g.lendo.contains(&p.chave) && !g.fila.iter().any(|f| f.chave == p.chave) {
                    g.fila.push(p);
                }
            }
        });
        self.0 .1.notify_all();
    }

    /// Já foi pedido e ainda não chegou (nem falhou)?
    pub fn vem(&self, chave: &str) -> bool {
        self.com(|g| !g.prontos.contains_key(chave))
    }

    pub fn pegar(&self, chave: &str) -> Option<Arc<Foto>> {
        let g = self.com(|g| {
            g.uso += 1;
            let agora = g.uso;
            let p = g.prontos.get_mut(chave)?;
            p.uso = agora;
            Some(p.clone())
        })?;
        if g.apertada {
            return g.b?.abrir().map(Arc::new);
        }
        g.b
    }

    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        self.com(|g| g.bytes)
    }

    /// Falta algum?
    #[cfg(test)]
    pub fn faltam(&self) -> usize {
        self.com(|g| g.fila.len() + g.lendo.len())
    }
}

impl Drop for Icones {
    fn drop(&mut self) {
        self.com(|g| {
            g.acabou = true;
            g.fila.clear();
            g.prontos.clear();
        });
        self.0 .1.notify_all();
    }
}

impl Dentro {
    fn guardar(&mut self, chave: String, b: Option<Arc<Foto>>) {
        self.uso += 1;
        let novo = Guardado { b, apertada: false, teimosa: false, uso: self.uso };
        self.somar(novo.pesa());
        if let Some(v) = self.prontos.insert(chave, novo) {
            self.tirar(v.pesa());
        }
        // Os que não aparecem há mais tempo saem.
        while self.alcance > ALCANCE || self.prontos.len() > GUARDA_CHAVES {
            // Pesando demais, sai quem tem imagem; sobrando chaves, qualquer uma.
            let pesado = self.alcance > ALCANCE;
            let Some(c) = self.prontos.iter().filter(|p| (p.1.b.is_some() || !pesado) && !self.queridos.contains(p.0)).min_by_key(|p| p.1.uso).map(|p| p.0.clone()) else { break };
            if let Some(v) = self.prontos.remove(&c) {
                self.tirar(v.pesa());
            }
        }
    }

    fn somar(&mut self, (ocupa, aberta): (usize, usize)) {
        self.bytes += ocupa;
        self.alcance += aberta;
    }
    fn tirar(&mut self, (ocupa, aberta): (usize, usize)) {
        self.bytes -= ocupa;
        self.alcance -= aberta;
    }

    /// Passando da conta das abertas, a que não aparece há mais tempo.
    fn para_apertar(&self) -> Option<(String, Arc<Foto>)> {
        let abertas = || self.prontos.iter().filter(|p| !p.1.apertada && !p.1.teimosa);
        if abertas().map(|p| p.1.pesa().0).sum::<usize>() <= ABERTAS {
            return None;
        }
        let (c, g) = abertas().filter(|p| p.1.pesa().0 > PEQUENA && !self.queridos.contains(p.0)).min_by_key(|p| p.1.uso)?;
        Some((c.clone(), g.b.clone()?))
    }

    fn trocar(&mut self, chave: &str, era: &Arc<Foto>, menor: Option<Arc<Foto>>) {
        let Some(g) = self.prontos.get_mut(chave).filter(|g| g.b.as_ref().is_some_and(|b| Arc::ptr_eq(b, era))) else { return };
        let antes = g.pesa();
        g.apertada = menor.is_some();
        g.teimosa = menor.is_none();
        if menor.is_some() {
            g.b = menor;
        }
        let depois = g.pesa();
        self.tirar(antes);
        self.somar(depois);
    }
}

const COM_MINIATURA: [&str; 24] = ["jpg", "jpeg", "jfif", "png", "gif", "bmp", "webp", "heic", "avif", "tif", "tiff", "dds", "jxr", "mp4", "mkv", "avi", "mov", "wmv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts"];
const COM_ICONE_PROPRIO: [&str; 5] = ["exe", "lnk", "ico", "url", "cur"];

pub fn tem_miniatura(ext: &str) -> bool {
    COM_MINIATURA.contains(&ext)
}

/// O ícone de um arquivo: a chave e como lê-lo. `ext`: em minúsculas.
pub fn do_item(caminho: &Path, pasta: bool, ext: &str, lado: i32) -> Pedido {
    let (chave, como) = if pasta {
        (format!("pasta:{lado}"), Como::Pasta)
    } else if COM_ICONE_PROPRIO.contains(&ext) {
        (format!("proprio:{lado}:{}", caminho.to_string_lossy()), Como::Proprio)
    } else {
        (format!("ext:{lado}:{ext}"), Como::Extensao)
    };
    Pedido { chave, caminho: caminho.into(), como, lado }
}

/// A miniatura: a data faz parte da chave, e uma foto refeita aparece nova.
pub fn da_miniatura(caminho: &Path, data: i64, lado: i32) -> Pedido {
    Pedido { chave: format!("mini:{lado}:{data}:{}", caminho.to_string_lossy()), caminho: caminho.into(), como: Como::Miniatura, lado }
}

/// O desenho de pasta do Windows: é o ícone da janela no menu Iniciar.
pub unsafe fn da_pasta(lado: i32) -> Option<HBITMAP> {
    do_sistema(SIID_FOLDER, lado)
}

fn largo(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

unsafe fn ler(p: &Pedido, pilha: &Arc<Pilha>) -> Option<Foto> {
    let caminho = p.caminho.to_string_lossy();
    let do_icone = |h: Option<HBITMAP>| h.and_then(|h| pontos(h, false, pilha));
    match p.como {
        Como::Pasta => do_icone(do_sistema(SIID_FOLDER, p.lado)),
        Como::Extensao => {
            let ext = p.caminho.extension().map(|e| format!(".{}", e.to_string_lossy()));
            let da_ext = ext.and_then(|e| da_extensao(&e, p.lado));
            // O ícone de um app da loja não está num arquivo: o Shell o monta, a partir de um item que existe.
            let b = da_ext.or_else(|| crate::barra_icones::do_shell(&caminho, p.lado));
            do_icone(b.or_else(|| do_sistema(SIID_DOCNOASSOC, p.lado)))
        }
        Como::Proprio => do_icone(crate::barra_icones::do_arquivo(&caminho, p.lado).or_else(|| crate::barra_icones::do_shell(&caminho, p.lado)).or_else(|| do_sistema(SIID_APPLICATION, p.lado))),
        Como::Miniatura => {
            let nome = largo(&caminho);
            let item: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(nome.as_ptr()), None).ok()?;
            pontos(item.GetImage(SIZE { cx: p.lado, cy: p.lado }, SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT).ok()?, true, pilha)
        }
    }
}

unsafe fn de_um_lugar(onde: &[u16], indice: i32, lado: i32) -> Option<HBITMAP> {
    let mut icone = HICON::default();
    if onde.first().is_none_or(|c| *c == 0) || SHDefExtractIconW(PCWSTR(onde.as_ptr()), indice, 0, Some(&mut icone), None, lado as u32) != S_OK || icone.is_invalid() {
        return None;
    }
    let b = crate::barra_icones::do_hicon(icone, lado);
    let _ = DestroyIcon(icone);
    b
}

unsafe fn da_extensao(ext: &str, lado: i32) -> Option<HBITMAP> {
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
    let mut i = SHFILEINFOW::default();
    let nome = largo(ext);
    if SHGetFileInfoW(PCWSTR(nome.as_ptr()), FILE_ATTRIBUTE_NORMAL, Some(&mut i), std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_ICONLOCATION | SHGFI_USEFILEATTRIBUTES) == 0 {
        return None;
    }
    de_um_lugar(&i.szDisplayName, i.iIcon, lado)
}

unsafe fn do_sistema(qual: SHSTOCKICONID, lado: i32) -> Option<HBITMAP> {
    let mut i = SHSTOCKICONINFO { cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
    SHGetStockIconInfo(qual, SHGSI_ICONLOCATION, &mut i).ok()?;
    de_um_lugar(&i.szPath, i.iIcon, lado)
}

/// Os pontos da imagem, com a cor já multiplicada pelo alfa. A imagem do Windows é solta aqui.
unsafe fn pontos(h: HBITMAP, foto: bool, pilha: &Arc<Pilha>) -> Option<Foto> {
    let mut i = BITMAP::default();
    let li = GetObjectW(h, std::mem::size_of::<BITMAP>() as i32, Some(&mut i as *mut _ as *mut _)) != 0;
    let (w, a) = (i.bmWidth, i.bmHeight.abs());
    let feito = (li && w > 0 && a > 0 && w <= 4096 && a <= 4096).then(|| {
        let mut px = Bytes::zeros(pilha, (w * a * 4) as usize)?;
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -a, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let dc = CreateCompatibleDC(None);
        let n = GetDIBits(dc, h, 0, a as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        (n == a).then(|| {
            acertar(&mut px, foto);
            Foto { w: w as u32, h: a as u32, px }
        })
    });
    let _ = DeleteObject(h);
    feito.flatten()
}

/// O Shell dá uns com a cor multiplicada, outros crua, e a foto sem transparência vem com o alfa zerado.
fn acertar(px: &mut [u8], foto: bool) {
    if foto && px.chunks_exact(4).all(|p| p[3] == 0) {
        px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    } else if px.chunks_exact(4).any(|p| p[0].max(p[1]).max(p[2]) > p[3]) {
        for p in px.chunks_exact_mut(4) {
            let a = p[3] as u32;
            p[..3].iter_mut().for_each(|c| *c = ((*c as u32 * a + 127) / 255) as u8);
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_foto_sem_alfa_aparece_e_o_icone_cru_e_acertado() {
        let mut v = [10, 20, 30, 0, 1, 2, 3, 0];
        acertar(&mut v, true);
        assert_eq!(v, [10, 20, 30, 255, 1, 2, 3, 255]);
        let mut v = [200, 100, 0, 128, 0, 0, 0, 0];
        acertar(&mut v, false);
        assert_eq!(v, [100, 50, 0, 128, 0, 0, 0, 0]);
    }

    fn foto(pilha: &Arc<Pilha>, w: u32, h: u32, ponto: impl Fn(u32, u32) -> [u8; 4]) -> Arc<Foto> {
        let mut px = Bytes::zeros(pilha, (w * h * 4) as usize).unwrap();
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            p.copy_from_slice(&ponto(i as u32 % w, i as u32 / w));
        }
        Arc::new(Foto { w, h, px })
    }
    fn pilha() -> Arc<Pilha> {
        Arc::new(Pilha(unsafe { HeapCreate(HEAP_FLAGS(0), 0, 0) }.unwrap()))
    }

    #[test]
    fn o_guardado_nao_passa_do_limite() {
        let (mut d, p) = (Dentro::default(), pilha());
        d.queridos.insert("querido".into());
        d.guardar("querido".into(), Some(foto(&p, 16, 16, |_, _| [1; 4])));
        for n in 0..40 {
            d.guardar(n.to_string(), Some(foto(&p, 1024, 1024, |x, y| [x as u8, y as u8, n, 255])));
            d.guardar(format!("sem {n}"), None);
            while let Some((c, f)) = d.para_apertar() {
                let menor = f.apertar().map(Arc::new);
                d.trocar(&c, &f, menor);
            }
        }
        let soma = d.prontos.values().map(Guardado::pesa).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        assert!(soma == (d.bytes, d.alcance) && d.alcance <= ALCANCE && d.bytes < ALCANCE / 2, "{soma:?}");
        assert!(d.prontos.contains_key("39") && !d.prontos.contains_key("0") && d.prontos.contains_key("sem 0"));
        for n in 0..3000 {
            d.guardar(format!("quebrada {n}"), None);
        }
        assert!(d.prontos.len() <= GUARDA_CHAVES && d.prontos.contains_key("querido"), "o que está à vista não sai");
    }

    #[test]
    fn a_imagem_apertada_volta_igual() {
        let p = pilha();
        let desenho = foto(&p, 276, 155, |x, y| [(x * y / 90) as u8, (x + y) as u8, 255u8.wrapping_sub(x as u8), if x < 9 { 0 } else { 255 }]);
        let menor = desenho.apertar().expect("encolhe");
        assert!(menor.px.len() < desenho.px.len() / 2);
        assert!(menor.abrir().unwrap().px[..] == desenho.px[..]);
        let mut n = 1u32;
        let ruido = foto(&p, 64, 64, |_, _| [0; 4]);
        let mut ruido = Arc::into_inner(ruido).unwrap();
        ruido.px.iter_mut().for_each(|b| {
            n = n.wrapping_mul(1664525).wrapping_add(1013904223);
            *b = (n >> 24) as u8;
        });
        assert!(ruido.apertar().is_none(), "o que não encolhe fica como está");
    }

    /// Lê de verdade: pasta, extensão, programa e a miniatura de uma foto do Windows.
    #[test]
    fn os_icones_chegam_e_largar_nao_espera() {
        let (tx, rx) = std::sync::mpsc::channel();
        let i = Icones::novo(move || drop(tx.send(())));
        let win = Path::new(r"C:\Windows");
        let foto = win.join(r"Web\Wallpaper\Windows\img0.jpg");
        let mut v = vec![do_item(win, true, "", 48), do_item(&win.join("win.ini"), false, "ini", 48), do_item(&win.join("sem.extensao-nenhuma"), false, "extensao-nenhuma", 48), do_item(&win.join("explorer.exe"), false, "exe", 48)];
        if foto.exists() {
            v.push(da_miniatura(&foto, 1, 64));
        }
        i.querer(v.clone());
        let ate = Instant::now() + Duration::from_secs(20);
        while i.faltam() > 0 && Instant::now() < ate {
            let _ = rx.recv_timeout(Duration::from_millis(100));
        }
        for p in &v {
            let b = i.pegar(&p.chave).unwrap_or_else(|| panic!("sem {}", p.chave));
            assert!(b.w > 0 && b.w <= 64 && b.px.chunks(4).any(|p| p[3] > 0), "{}", p.chave);
        }
        i.querer(vec![da_miniatura(&foto, 2, 256)]);
        let t = Instant::now();
        drop(i);
        assert!(t.elapsed() < Duration::from_millis(100));
    }
}

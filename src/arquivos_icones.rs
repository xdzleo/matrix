//! OS ÍCONES E AS MINIATURAS DOS ARQUIVOS, lidos fora do desenho. Só o que está à vista agora: cada pedido
//! novo toma o lugar do anterior, e uma pasta de cem mil fotos não deixa fila atrás de quem rola.
//!
//! O ÍCONE É O DA EXTENSÃO, lido uma vez para todos os arquivos dela. Só programa, atalho e ícone têm um
//! próprio. A MINIATURA é a do Windows, só de imagem e vídeo, e nunca de um arquivo que está na nuvem:
//! pedi-la o baixaria.
use crate::smooth::pincel::Bitmap;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

/// Quanto de imagem pronta fica guardado com a janela aberta.
const GUARDA: usize = 48 << 20;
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

struct Guardado {
    b: Option<Arc<Bitmap>>,
    uso: u64,
}

#[derive(Default)]
struct Dentro {
    fila: Vec<Pedido>,
    lendo: Vec<String>,
    prontos: HashMap<String, Guardado>,
    bytes: usize,
    uso: u64,
    acabou: bool,
}

/// As threads e o que elas leram. Largado, tudo se solta.
pub struct Icones(Arc<(Mutex<Dentro>, Condvar)>);

fn pesa(b: &Option<Arc<Bitmap>>) -> usize {
    b.as_ref().map_or(0, |b| b.bgra.len())
}

impl Icones {
    pub fn novo(avisar: impl Fn() + Send + Sync + 'static) -> Icones {
        let d: Arc<(Mutex<Dentro>, Condvar)> = Default::default();
        let avisar = Arc::new(avisar);
        for n in 0..THREADS {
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
                    let b = unsafe { ler(&p) }.map(Arc::new);
                    g = trava();
                    g.lendo.retain(|c| *c != p.chave);
                    if g.acabou {
                        return;
                    }
                    g.guardar(p.chave, b);
                    drop(g);
                    avisar();
                    g = trava();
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
            for p in v {
                if !g.prontos.contains_key(&p.chave) && !g.lendo.contains(&p.chave) && !g.fila.iter().any(|f| f.chave == p.chave) {
                    g.fila.push(p);
                }
            }
        });
        self.0 .1.notify_all();
    }

    pub fn pegar(&self, chave: &str) -> Option<Arc<Bitmap>> {
        self.com(|g| {
            g.uso += 1;
            let agora = g.uso;
            let p = g.prontos.get_mut(chave)?;
            p.uso = agora;
            p.b.clone()
        })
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
    fn guardar(&mut self, chave: String, b: Option<Arc<Bitmap>>) {
        self.uso += 1;
        self.bytes += pesa(&b);
        if let Some(v) = self.prontos.insert(chave, Guardado { b, uso: self.uso }) {
            self.bytes -= pesa(&v.b);
        }
        // Os que não aparecem há mais tempo saem.
        while self.bytes > GUARDA && self.prontos.len() > 1 {
            let Some(c) = self.prontos.iter().filter(|p| p.1.b.is_some()).min_by_key(|p| p.1.uso).map(|p| p.0.clone()) else { break };
            self.bytes -= self.prontos.remove(&c).map_or(0, |v| pesa(&v.b));
        }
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

unsafe fn ler(p: &Pedido) -> Option<Bitmap> {
    let caminho = p.caminho.to_string_lossy();
    let do_icone = |h: Option<HBITMAP>| h.and_then(|h| pontos(h, false));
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
            pontos(item.GetImage(SIZE { cx: p.lado, cy: p.lado }, SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT).ok()?, true)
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
unsafe fn pontos(h: HBITMAP, foto: bool) -> Option<Bitmap> {
    let mut i = BITMAP::default();
    let li = GetObjectW(h, std::mem::size_of::<BITMAP>() as i32, Some(&mut i as *mut _ as *mut _)) != 0;
    let (w, a) = (i.bmWidth, i.bmHeight.abs());
    let feito = (li && w > 0 && a > 0 && w <= 4096 && a <= 4096).then(|| {
        let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -a, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (w * a * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let n = GetDIBits(dc, h, 0, a as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        (n == a).then(|| {
            acertar(&mut px, foto);
            Bitmap { w: w as u32, h: a as u32, bgra: px }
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

    #[test]
    fn o_guardado_nao_passa_do_limite() {
        let mut d = Dentro::default();
        let um = || Some(Arc::new(Bitmap { w: 1024, h: 1024, bgra: vec![0; 4 << 20] }));
        for n in 0..40 {
            d.guardar(n.to_string(), um());
            d.guardar(format!("sem {n}"), None);
        }
        d.guardar("39".into(), um());
        assert!(d.bytes <= GUARDA && d.bytes == d.prontos.values().map(|g| pesa(&g.b)).sum::<usize>());
        assert!(d.prontos.contains_key("39") && !d.prontos.contains_key("0") && d.prontos.contains_key("sem 0"));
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
            assert!(b.w > 0 && b.w <= 64 && b.bgra.chunks(4).any(|p| p[3] > 0), "{}", p.chave);
        }
        i.querer(vec![da_miniatura(&foto, 2, 256)]);
        let t = Instant::now();
        drop(i);
        assert!(t.elapsed() < Duration::from_millis(100));
    }
}

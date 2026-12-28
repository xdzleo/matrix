//! OS ÍCONES DA BARRA, LIDOS FORA DO DESENHO.
//!
//! O Shell leva de 1 a 90 ms por ícone, e a barra pedia cada um no meio do desenho, e de novo
//! em cada tamanho por que ele passa ao acender com o cursor. Aqui uma thread os lê, todos os
//! tamanhos de uma vez, e avisa a barra. Enquanto um não chega, serve o de outro tamanho; sem
//! nenhum, a inicial do nome.
use std::collections::{HashMap, HashSet};
use std::sync::{mpsc, Mutex, OnceLock};
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// O começo da chave de um ícone que é o da própria janela.
const DA_JANELA: &str = "janela:";
/// E o de um que é a capa de um jogo, do cache delas.
const DA_CAPA: &str = "capa:";
/// E a foto do perfil, do cache das artes pequenas.
const DA_FOTO: &str = "foto:";
/// E o de um app do menu Iniciar, pelo nome dele na pasta dos apps.
const DO_APP: &str = "app:";
/// E o de um arquivo achado na busca: o do tipo dele, igual para todos, ou o que o programa traz.
const DO_TIPO: &str = "app:*tipo*";
const DO_PROGRAMA: &str = "app:*exe*";

#[derive(Default)]
struct Guardados {
    /// Por ícone, cada tamanho já lido (nenhum: não há ícone).
    prontos: HashMap<String, Vec<(i32, Option<isize>)>>,
    pedidos: HashSet<(String, i32)>,
}
static GUARDADOS: Mutex<Option<Guardados>> = Mutex::new(None);
static FILA: OnceLock<Mutex<mpsc::Sender<(String, i32)>>> = OnceLock::new();

fn com<T>(f: impl FnOnce(&mut Guardados) -> T) -> T {
    f(GUARDADOS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default))
}

pub fn da_janela(h: usize) -> String {
    format!("{DA_JANELA}{h}")
}

pub fn do_app(id: &str) -> String {
    format!("{DO_APP}{id}")
}

/// Um ícone por tipo, e não por arquivo: abrir cada um para saber o dele leria o disco, e chamaria
/// extensões de outros programas para dentro do Matrix.
pub fn do_achado(caminho: &std::path::Path, pasta: bool) -> String {
    let tipo = caminho.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match tipo.as_str() {
        _ if pasta => format!("{DO_TIPO}pasta"),
        "exe" => format!("{DO_PROGRAMA}{}", caminho.display()),
        _ => format!("{DO_TIPO}.{tipo}"),
    }
}

/// Solta os ícones de app que não estão em `ficam`: o menu pode ter mostrado centenas. Só da thread
/// da janela, que é a única que os usa.
pub fn esquecer_apps(ficam: &HashSet<String>) {
    let sai = |c: &str| c.starts_with(DO_APP) && !ficam.contains(c);
    let soltos: Vec<isize> = com(|g| {
        let saem: Vec<String> = g.prontos.keys().filter(|c| sai(c)).cloned().collect();
        saem.iter()
            .filter_map(|c| g.prontos.remove(c).map(|v| (c, v)))
            .flat_map(|(c, v)| {
                for (lado, _) in &v {
                    g.pedidos.remove(&(c.clone(), *lado));
                }
                v.into_iter().filter_map(|(_, b)| b).collect::<Vec<_>>()
            })
            .collect()
    });
    for b in soltos {
        unsafe {
            let _ = DeleteObject(HBITMAP(b as *mut _));
        }
    }
}

pub fn da_capa(chave: &str) -> String {
    format!("{DA_CAPA}{chave}")
}

pub fn da_foto(endereco: &str) -> String {
    format!("{DA_FOTO}{endereco}")
}

/// Pede o ícone nestes tamanhos. O que já foi pedido não entra de novo.
pub fn pedir(chave: &str, lados: &[i32]) {
    if chave.is_empty() {
        return;
    }
    let novos: Vec<i32> = com(|g| lados.iter().copied().filter(|l| g.pedidos.insert((chave.to_string(), *l))).collect());
    if novos.is_empty() {
        return;
    }
    let fila = FILA.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(String, i32)>();
        let _ = std::thread::Builder::new().name("matrix-icones-barra".into()).spawn(move || {
            crate::covers::init_com();
            while let Ok((chave, lado)) = rx.recv() {
                let b = unsafe { ler(&chave, lado) }.map(|b| b.0 as isize);
                com(|g| g.prontos.entry(chave).or_default().push((lado, b)));
                crate::barra_console::chegou_icone();
                crate::iniciar::chegou_icone();
                crate::tarefas_painel::chegou_icone();
                crate::troca_vidro::chegou_icone();
                crate::central_avisos::chegou_icone();
            }
        });
        Mutex::new(tx)
    });
    let fila = fila.lock().unwrap_or_else(|e| e.into_inner());
    for l in novos {
        let _ = fila.send((chave.to_string(), l));
    }
}

/// O ícone neste tamanho ou, enquanto ele não chega, o do tamanho mais perto.
pub fn pegar(chave: &str, lado: i32) -> Option<HBITMAP> {
    com(|g| mais_perto(g.prontos.get(chave)?, lado)).map(|b| HBITMAP(b as *mut _))
}

fn mais_perto(prontos: &[(i32, Option<isize>)], lado: i32) -> Option<isize> {
    prontos.iter().filter(|p| p.1.is_some()).min_by_key(|p| (p.0 - lado).abs()).and_then(|p| p.1)
}

/// Falta algum dos pedidos?
#[cfg(test)]
pub fn faltam() -> usize {
    com(|g| g.pedidos.len() - g.prontos.values().map(Vec::len).sum::<usize>())
}

unsafe fn ler(chave: &str, lado: i32) -> Option<HBITMAP> {
    if let Some(capa) = chave.strip_prefix(DA_CAPA) {
        use crate::covers::{Cache, COVER_HEIGHT, COVER_WIDTH};
        let (w, h) = (COVER_WIDTH as usize, COVER_HEIGHT as usize);
        return bitmap(&quadrado_da_capa(&crate::bc7::decode(&Cache::open().get(capa)?, w, h), w, h, lado.max(1) as usize, 0.22), lado.max(1));
    }
    if let Some(foto) = chave.strip_prefix(DA_FOTO) {
        let s = crate::covers::ICON_SIDE as usize;
        return bitmap(&quadrado_da_capa(&crate::bc7::decode(&crate::covers::Cache::icons().get(foto)?, s, s), s, s, lado.max(1) as usize, 0.5), lado.max(1));
    }
    if let Some(tipo) = chave.strip_prefix(DO_TIPO) {
        return do_tipo(tipo, lado);
    }
    if let Some(exe) = chave.strip_prefix(DO_PROGRAMA) {
        return do_arquivo(exe, lado).or_else(|| do_tipo(".exe", lado));
    }
    if let Some(id) = chave.strip_prefix(DO_APP) {
        if id == crate::iniciar_apps::ARQUIVOS {
            return crate::arquivos_icones::da_pasta(lado);
        }
        if id == crate::iniciar_apps::PROGRAMAS {
            // O desenho de "Programas e Recursos" do Windows.
            let dele = "::{26EE0668-A00A-44D7-9371-BEB064C98683}\\8\\::{7B81BE6A-CE2B-4676-A29E-EB907A5126C5}";
            return do_arquivo(dele, lado).or_else(|| do_shell(dele, lado));
        }
        let caminho = format!(r"shell:AppsFolder\{id}");
        return do_arquivo(&caminho, lado).or_else(|| do_shell(&caminho, lado));
    }
    match chave.strip_prefix(DA_JANELA) {
        Some(h) => icone_da_janela(HWND(h.parse::<usize>().ok()? as *mut _), lado),
        None => do_shell(chave, lado),
    }
}

/// O quadrado da capa que vira ícone: um pouco acima do meio, onde costuma estar o rosto, de
/// cantos redondos (`canto`: o raio, em partes do lado; a metade é um círculo). Devolve BGRA já
/// multiplicado pelo alfa.
fn quadrado_da_capa(rgba: &[u8], w: usize, h: usize, lado: usize, canto: f32) -> Vec<u8> {
    let (de, topo) = (w.min(h), h.saturating_sub(w) / 4);
    let (raio, meio) = (lado as f32 * canto, lado as f32 / 2.);
    let mut out = Vec::with_capacity(lado * lado * 4);
    for y in 0..lado {
        for x in 0..lado {
            // A média de todos os pontos que caem neste.
            let faixa = |i: usize| i * de / lado..((i + 1) * de / lado).max(i * de / lado + 1);
            let (mut soma, mut n) = ([0u32; 3], 0);
            for sy in faixa(y) {
                for sx in faixa(x) {
                    let p = ((topo + sy) * w + sx) * 4;
                    (0..3).for_each(|c| soma[c] += rgba[p + c] as u32);
                    n += 1;
                }
            }
            // Quanto o ponto está para dentro do canto redondo.
            let fora = |v: usize| ((v as f32 + 0.5 - meio).abs() - (meio - raio)).max(0.);
            let a = (raio + 0.5 - fora(x).hypot(fora(y))).clamp(0., 1.);
            let canal = |c: usize| (soma[c] as f32 / n as f32 * a).round() as u8;
            out.extend([canal(2), canal(1), canal(0), (a * 255.).round() as u8]);
        }
    }
    out
}

unsafe fn bitmap(bgra: &[u8], lado: i32) -> Option<HBITMAP> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: lado, biHeight: -lado, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let b = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
    std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len().min((lado * lado * 4) as usize));
    Some(b)
}

/// O ícone do arquivo (atalho ou executável) ou do app, já com o alfa multiplicado, como o Shell dá.
pub unsafe fn do_shell(caminho: &str, lado: i32) -> Option<HBITMAP> {
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT};
    let largo: Vec<u16> = caminho.encode_utf16().chain(Some(0)).collect();
    let item: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(largo.as_ptr()), None).ok()?;
    item.GetImage(SIZE { cx: lado, cy: lado }, SIIGBF_ICONONLY | SIIGBF_RESIZETOFIT).ok()
}

/// O ícone direto do arquivo em que ele está. O caminho comum (`do_shell`) deixa cada ícone numa
/// lista do Windows, a 256x256 e enquanto o programa viver: o autor do Smooth, de onde isto veio
/// (`crates/platform/src/apps.rs`, GPL-3.0), mediu 48 MB para os apps todos.
pub(crate) unsafe fn do_arquivo(caminho: &str, lado: i32) -> Option<HBITMAP> {
    use windows::Win32::UI::Shell::*;
    let largo: Vec<u16> = caminho.encode_utf16().chain(Some(0)).collect();
    let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(largo.as_ptr()), None).ok()?;
    let x: IExtractIconW = item.BindToHandler(None, &BHID_SFUIObject).ok()?;
    let (mut onde, mut indice, mut marcas) = ([0u16; 1024], 0, 0);
    x.GetIconLocation(GIL_FORSHELL, &mut onde, &mut indice, &mut marcas).ok()?;
    let mut icone = HICON::default();
    if marcas & GIL_NOTFILENAME == 0 {
        SHDefExtractIconW(PCWSTR(onde.as_ptr()), indice, 0, Some(&mut icone), None, lado as u32).ok().ok()?;
    } else {
        x.Extract(PCWSTR(onde.as_ptr()), indice as u32, Some(&mut icone), None, lado as u32).ok()?;
    }
    if icone.is_invalid() {
        return None;
    }
    let b = do_hicon(icone, lado);
    let _ = DestroyIcon(icone);
    b
}

/// O ícone de `pasta` ou de um tipo (`.pdf`), pelo que o Windows tem registrado: nenhum arquivo é aberto.
unsafe fn do_tipo(tipo: &str, lado: i32) -> Option<HBITMAP> {
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
    use windows::Win32::UI::Shell::*;
    let nome: Vec<u16> = if tipo == "pasta" { "pasta" } else { tipo }.encode_utf16().chain(Some(0)).collect();
    let marcas = if tipo == "pasta" { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    let perguntar = |o_que: SHGFI_FLAGS| {
        let mut r = SHFILEINFOW::default();
        (SHGetFileInfoW(PCWSTR(nome.as_ptr()), marcas, Some(&mut r), std::mem::size_of_val(&r) as u32, o_que | SHGFI_USEFILEATTRIBUTES) != 0).then_some(r)
    };
    let mut icone = HICON::default();
    // No tamanho certo, direto de onde ele está; os que não dizem onde vêm da lista do Windows.
    if let Some(r) = perguntar(SHGFI_ICONLOCATION).filter(|r| r.szDisplayName[0] != 0) {
        let _ = SHDefExtractIconW(PCWSTR(r.szDisplayName.as_ptr()), r.iIcon, 0, Some(&mut icone), None, lado as u32);
    }
    if icone.is_invalid() {
        let r = perguntar(SHGFI_SYSICONINDEX)?;
        let lista: IImageList = SHGetImageList(if lado > 48 { SHIL_JUMBO } else { SHIL_EXTRALARGE } as i32).ok()?;
        icone = lista.GetIcon(r.iIcon, ILD_TRANSPARENT.0 as u32).ok()?;
    }
    let b = do_hicon(icone, lado);
    let _ = DestroyIcon(icone);
    b
}

/// O ícone que a janela diz ter. Quem responde é o programa, e com prazo: um travado não
/// segura os ícones dos outros.
unsafe fn icone_da_janela(h: HWND, lado: i32) -> Option<HBITMAP> {
    let pergunta = |tipo: u32| {
        let mut r = 0usize;
        SendMessageTimeoutW(h, WM_GETICON, WPARAM(tipo as usize), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 200, Some(&mut r));
        r
    };
    let mut icone = pergunta(ICON_BIG);
    if icone == 0 {
        icone = GetClassLongPtrW(h, GCLP_HICON);
    }
    if icone == 0 {
        icone = pergunta(ICON_SMALL2);
    }
    if icone == 0 {
        return None;
    }
    do_hicon(HICON(icone as *mut _), lado)
}

pub(crate) unsafe fn do_hicon(icone: HICON, lado: i32) -> Option<HBITMAP> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: lado, biHeight: -lado, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bmp = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
    let dc = CreateCompatibleDC(None);
    let antes = SelectObject(dc, bmp);
    let feito = DrawIconEx(dc, 0, 0, icone, lado, lado, 0, None, DI_NORMAL).is_ok();
    let _ = GdiFlush();
    SelectObject(dc, antes);
    let _ = DeleteDC(dc);
    if !feito || bits.is_null() {
        let _ = DeleteObject(bmp);
        return None;
    }
    // Ícone antigo, sem alfa: tudo o que foi pintado vale por inteiro.
    let px = std::slice::from_raw_parts_mut(bits as *mut u32, (lado * lado) as usize);
    if px.iter().all(|p| p >> 24 == 0) {
        for p in px.iter_mut().filter(|p| **p != 0) {
            *p |= 0xff00_0000;
        }
    }
    Some(bmp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serve_o_tamanho_certo_ou_o_mais_perto() {
        let p = [(30, Some(1)), (34, Some(3)), (32, None)];
        assert_eq!(mais_perto(&p, 34), Some(3));
        assert_eq!(mais_perto(&p, 32).is_some(), true, "o que falhou não apaga o ícone");
        assert_eq!(mais_perto(&p, 24), Some(1));
        assert_eq!(mais_perto(&[(30, None)], 30), None);
    }

    #[test]
    fn a_capa_vira_um_quadrado_de_cantos_redondos() {
        // Em cima verde, no quadrado escolhido vermelho, embaixo azul.
        let (w, h) = (64, 96);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| match i / w { 0..8 => [0, 255, 0, 255], 8..72 => [255, 0, 0, 255], _ => [0, 0, 255, 255] }).collect();
        let q = quadrado_da_capa(&rgba, w, h, 20, 0.22);
        assert_eq!(q.len(), 20 * 20 * 4);
        let em = |x: usize, y: usize| &q[(y * 20 + x) * 4..][..4];
        assert_eq!((em(10, 0), em(10, 10), em(10, 19)), (&[0, 0, 255, 255][..], &[0, 0, 255, 255][..], &[0, 0, 255, 255][..]));
        assert_eq!(em(0, 0), [0, 0, 0, 0], "o canto é vazado");
        assert!(q.chunks(4).all(|p| p[2] <= p[3]));
        // Para aumentar também serve.
        assert_eq!(quadrado_da_capa(&rgba, w, h, 200, 0.22).len(), 200 * 200 * 4);
        // A foto do perfil é um círculo: a beirada do meio é cheia, e a diagonal, vazia.
        let c = quadrado_da_capa(&rgba, w, h, 20, 0.5);
        assert!(c[(10 * 20) * 4 + 3] > 240 && c[(2 * 20 + 2) * 4 + 3] == 0);
    }

    /// `CAPAS_PARA=<pasta>`: grava as capas do cache desta máquina como ícones crus, para as fotos.
    #[test]
    #[ignore = "lê as capas desta máquina"]
    fn capas_de_verdade() {
        let (Some(pasta), lado) = (std::env::var_os("CAPAS_PARA").map(std::path::PathBuf::from), 125) else { return };
        let c = crate::covers::Cache::open();
        for (n, f) in c.files().iter().take(400).step_by(60).enumerate() {
            let Some(b) = crate::covers::read_any(f, crate::covers::COVER_BYTES) else { continue };
            std::fs::write(pasta.join(format!("capa{n}.bgra")), quadrado_da_capa(&crate::bc7::decode(&b, 512, 768), 512, 768, lado, 0.22)).unwrap();
        }
    }

    #[test]
    fn a_janela_sem_programa_mostra_o_icone_dela() {
        unsafe {
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), windows::core::w!("icone"), WS_POPUP, 0, 0, 10, 10, None, None, None, None).unwrap();
            assert!(icone_da_janela(h, 32).is_none());
            let i = LoadIconW(None, IDI_WARNING).unwrap();
            SendMessageW(h, WM_SETICON, WPARAM(ICON_BIG as usize), LPARAM(i.0 as isize));
            let b = icone_da_janela(h, 32).expect("o ícone da janela");
            let mut info = BITMAP::default();
            GetObjectW(b, std::mem::size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _));
            assert_eq!((info.bmWidth, info.bmHeight), (32, 32));
            let _ = DeleteObject(b);
            DestroyWindow(h).unwrap();
            assert!(icone_da_janela(h, 32).is_none(), "a janela foi embora");
        }
    }
}

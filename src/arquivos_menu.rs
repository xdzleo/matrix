//! AS OPÇÕES DOS OUTROS PROGRAMAS (7-Zip, "Enviar para", "Abrir com", Propriedades): o menu do botão direito do
//! Windows, lido no ajudante e mostrado pela janela dos arquivos, com o nosso desenho, controle e teclado.
//!
//! Quem põe um item ali é uma DLL do programa dele, e ela carrega em quem pergunta. Por isso tudo aqui roda no
//! ajudante (`arquivos_ajudante`): a janela só recebe textos e números, e devolve o número escolhido. Travou
//! ou caiu, some o ajudante, e a janela diz que não houve resposta.
use crate::arquivos_ajudante::{self as ajudante, Recado};
use crate::recado;
use std::cell::RefCell;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PRIMEIRO: u32 = 1;
const ULTIMO: u32 = 0x7fff;
/// O que a nossa janela já faz (e do nosso jeito: apagar é sempre para a Lixeira).
const NOSSOS: [&str; 7] = ["delete", "cut", "copy", "paste", "rename", "pastelink", "properties"];

/// Uma opção, do jeito que a janela a recebe.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub nome: String,
    /// O número dela, ou o do menu que ela abre.
    pub qual: i32,
    pub abre: bool,
}
/// Lê um `menu` do ajudante.
pub fn itens(r: &Recado) -> Vec<Item> {
    r[1..].chunks_exact(3).map(|p| Item { abre: p[0] == "m", qual: ajudante::numero(&p.to_vec(), 1), nome: p[2].to_string_lossy().into_owned() }).collect()
}

/// Os itens da casca do Windows com estes caminhos.
pub unsafe fn da_casca(v: &[PathBuf]) -> Result<IShellItemArray> {
    struct Lista(Vec<*const ITEMIDLIST>);
    impl Drop for Lista {
        fn drop(&mut self) {
            self.0.iter().for_each(|p| unsafe { CoTaskMemFree(Some(*p as *const _)) });
        }
    }
    let mut l = Lista(Vec::with_capacity(v.len()));
    for p in v {
        let mut id = std::ptr::null_mut();
        SHParseDisplayName(&HSTRING::from(p.as_os_str()), None, &mut id, 0, None)?;
        l.0.push(id);
    }
    if l.0.is_empty() {
        return Err(Error::from(E_INVALIDARG));
    }
    SHCreateShellItemArrayFromIDLists(&l.0)
}

/* ---------------- no ajudante ---------------- */

struct Aberto {
    menu: IContextMenu,
    /// O primeiro é o de fora; os outros, os que saem dele, na ordem em que foram achados.
    menus: Vec<(HMENU, u32)>,
    pasta: PathBuf,
}
thread_local!(static ABERTO: RefCell<Option<Aberto>> = const { RefCell::new(None) });

unsafe fn montar(modo: &str, v: &[PathBuf], h: HWND) -> Result<Aberto> {
    let menu: IContextMenu = if modo == "fundo" {
        let i: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(v.first().ok_or(E_INVALIDARG)?.as_os_str()), None)?;
        let pasta: IShellFolder = i.BindToHandler(None, &BHID_SFObject)?;
        pasta.CreateViewObject(h)?
    } else {
        da_casca(v)?.BindToHandler(None, &BHID_SFUIObject)?
    };
    let m = CreatePopupMenu()?;
    menu.QueryContextMenu(m, 0, PRIMEIRO, ULTIMO, CMF_NORMAL | if modo == "fundo" { 0 } else { CMF_ITEMMENU })?;
    let pasta = if modo == "fundo" { v[0].clone() } else { v[0].parent().unwrap_or(&v[0]).to_path_buf() };
    Ok(Aberto { menu, menus: vec![(m, 0)], pasta })
}

impl Aberto {
    /// O nome interno da opção, que não muda com a língua.
    unsafe fn verbo(&self, id: u32) -> String {
        let mut b = [0u16; 128];
        match self.menu.GetCommandString((id - PRIMEIRO) as usize, GCS_VERBW, None, PSTR(b.as_mut_ptr().cast()), b.len() as u32 - 1) {
            Ok(()) => String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]).to_lowercase(),
            Err(_) => String::new(),
        }
    }

    /// O que há no menu `n`. Os que saem de outro só se enchem quando o Windows avisa que vão abrir.
    unsafe fn ler(&mut self, n: usize) -> Recado {
        let mut r = recado!["menu"];
        let Some(&(m, pos)) = self.menus.get(n) else { return r };
        let aviso = (WM_INITMENUPOPUP, WPARAM(m.0 as usize), LPARAM(pos as isize));
        if let Ok(c) = self.menu.cast::<IContextMenu3>() {
            let mut l = LRESULT(0);
            let _ = c.HandleMenuMsg2(aviso.0, aviso.1, aviso.2, Some(&mut l));
        } else if let Ok(c) = self.menu.cast::<IContextMenu2>() {
            let _ = c.HandleMenuMsg(aviso.0, aviso.1, aviso.2);
        }
        for i in 0..GetMenuItemCount(m).max(0) as u32 {
            let mut b = [0u16; 260];
            let mut d = MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE | MIIM_STATE | MIIM_ID | MIIM_SUBMENU | MIIM_STRING, dwTypeData: PWSTR(b.as_mut_ptr()), cch: b.len() as u32 - 1, ..Default::default() };
            if GetMenuItemInfoW(m, i, true, &mut d).is_err() || d.fType.0 & MFT_SEPARATOR.0 != 0 || d.fState.0 & MFS_DISABLED.0 != 0 {
                continue;
            }
            let mut nome = limpo(&String::from_utf16_lossy(&b[..(d.cch as usize).min(b.len())]));
            if nome.is_empty() {
                continue;
            }
            if d.fState.0 & MFS_CHECKED.0 != 0 {
                nome = format!("✓ {nome}");
            }
            if !d.hSubMenu.is_invalid() {
                let q = self.menus.iter().position(|x| x.0 == d.hSubMenu).unwrap_or_else(|| {
                    self.menus.push((d.hSubMenu, i));
                    self.menus.len() - 1
                });
                r.extend(recado!["m", q.to_string(), nome]);
            } else if (PRIMEIRO..=ULTIMO).contains(&d.wID) && (n > 0 || !NOSSOS.contains(&self.verbo(d.wID).as_str())) {
                r.extend(recado!["i", d.wID.to_string(), nome]);
            }
        }
        r
    }

    unsafe fn usar(&self, verbo: PCSTR, verbo_w: PCWSTR, h: HWND) -> Result<()> {
        let pasta = HSTRING::from(self.pasta.as_os_str());
        let mut em = POINT::default();
        let _ = GetCursorPos(&mut em);
        // Sem Shift nem Ctrl: apagar com o Shift seria de vez.
        let c = CMINVOKECOMMANDINFOEX { cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32, fMask: SEE_MASK_UNICODE | CMIC_MASK_PTINVOKE, hwnd: h, lpVerb: verbo, lpVerbW: verbo_w, lpDirectoryW: PCWSTR(pasta.as_ptr()), nShow: SW_SHOWNORMAL.0, ptInvoke: em, ..Default::default() };
        self.menu.InvokeCommand(&c as *const _ as *const CMINVOKECOMMANDINFO)
    }
}

/// O texto sem a letra sublinhada e sem a tecla de atalho.
fn limpo(s: &str) -> String {
    let s = s.split('\t').next().unwrap_or("").replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&");
    s.trim().to_string()
}

/// Quem ainda trabalha neste processo segura isto (o Windows chama de "a referência do Explorer").
#[implement(IAgileObject)]
struct Segura;
impl IAgileObject_Impl for Segura_Impl {}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if m == ajudante::CHEGOU {
        for r in ajudante::recebidos() {
            atender(h, r);
        }
        return LRESULT(0);
    }
    // Os itens de alguns programas são desenhados por eles, e perguntam por aqui.
    DefWindowProcW(h, m, wp, lp)
}

thread_local!(static USOU: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

unsafe fn atender(h: HWND, r: Option<Recado>) {
    let Some(r) = r else {
        // A janela fechou. Se nada foi escolhido, acabou; senão, acaba quando o escolhido acabar.
        if !USOU.get() {
            PostQuitMessage(0);
        }
        return;
    };
    let feito = |r: Result<()>| {
        USOU.set(true);
        // O programa pode pedir desculpas ele mesmo, e desistir não é erro.
        ajudante::dizer(recado!["usado", r.map_or_else(|e| e.code().0, |()| 0).to_string()]);
        PostMessageW(h, WM_NULL, WPARAM(0), LPARAM(0)).ok();
    };
    match r[0].to_str().unwrap_or("") {
        "menu" => {
            let v = ajudante::caminhos(&r, 2);
            match montar(&ajudante::dito(&r, 1), &v, h) {
                Ok(mut a) => {
                    let lido = a.ler(0);
                    ABERTO.with(|c| *c.borrow_mut() = Some(a));
                    ajudante::dizer(lido);
                }
                Err(e) => {
                    ajudante::dizer(recado!["erro", e.code().0.to_string()]);
                }
            }
        }
        "abrir" => {
            let n = ajudante::numero(&r, 1).max(0) as usize;
            let lido = ABERTO.with(|c| c.borrow_mut().as_mut().map(|a| a.ler(n)));
            ajudante::dizer(lido.unwrap_or_else(|| recado!["menu"]));
        }
        "usar" => {
            let a = ABERTO.with(|c| c.borrow_mut().take());
            let id = (ajudante::numero(&r, 1) as u32).wrapping_sub(PRIMEIRO) as usize;
            if let Some(a) = a {
                feito(a.usar(PCSTR(id as *const u8), PCWSTR(id as *const u16), h));
                // A extensão pode estar trabalhando com ele: fica até o processo sair.
                std::mem::forget(a);
            }
        }
        // Direto, sem ler menu nenhum: as Propriedades.
        "verbo" => {
            let v = ajudante::caminhos(&r, 2);
            let verbo = ajudante::dito(&r, 1);
            let (a, w) = (std::ffi::CString::new(verbo.clone()).unwrap_or_default(), HSTRING::from(verbo));
            feito(montar("itens", &v, h).and_then(|m| {
                let r = m.usar(PCSTR(a.as_ptr().cast()), PCWSTR(w.as_ptr()), h);
                std::mem::forget(m);
                r
            }));
        }
        "abrir com" => {
            if let Some(p) = ajudante::caminhos(&r, 1).first() {
                let p = HSTRING::from(p.as_os_str());
                let i = OPENASINFO { pcszFile: PCWSTR(p.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_EXEC | OAIF_ALLOW_REGISTRATION };
                feito(SHOpenWithDialog(None, &i));
            }
        }
        // A janela do Windows, para quando a nossa não pode ser montada.
        "escolher" => {
            let v = janela_do_windows(&r).unwrap_or_default();
            ajudante::dizer(recado!["escolhidos"].into_iter().chain(v.into_iter().map(OsString::from)).collect());
            PostQuitMessage(0);
        }
        _ => {}
    }
}

/// `escolher`, o título, o que é (`um`, `varios`, `pasta`, `salvar`), o nome proposto e o filtro.
unsafe fn janela_do_windows(r: &Recado) -> Result<Vec<PathBuf>> {
    let (titulo, tipo, nome, filtro) = (HSTRING::from(ajudante::dito(r, 1)), ajudante::dito(r, 2), HSTRING::from(ajudante::dito(r, 3)), HSTRING::from(ajudante::dito(r, 4)));
    let caminho = |i: IShellItem| -> Result<PathBuf> {
        let n = i.GetDisplayName(SIGDN_FILESYSPATH)?;
        let p = PathBuf::from(n.to_string().unwrap_or_default());
        CoTaskMemFree(Some(n.0 as *const _));
        Ok(p)
    };
    let d: IFileDialog = CoCreateInstance(if tipo == "salvar" { &FileSaveDialog } else { &FileOpenDialog }, None, CLSCTX_INPROC_SERVER)?;
    d.SetTitle(&titulo)?;
    d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | match tipo.as_str() { "varios" => FOS_ALLOWMULTISELECT, "pasta" => FOS_PICKFOLDERS, _ => FILEOPENDIALOGOPTIONS(0) })?;
    if !nome.is_empty() {
        d.SetFileName(&nome)?;
    }
    if !filtro.is_empty() {
        d.SetFileTypes(&[Common::COMDLG_FILTERSPEC { pszName: PCWSTR(filtro.as_ptr()), pszSpec: PCWSTR(filtro.as_ptr()) }])?;
    }
    d.Show(None)?;
    if tipo != "varios" {
        return Ok(vec![caminho(d.GetResult()?)?]);
    }
    let l = d.cast::<IFileOpenDialog>()?.GetResults()?;
    (0..l.GetCount()?).map(|i| caminho(l.GetItemAt(i)?)).collect()
}

/// Há janela, conta da casca ou programa ainda usando este processo?
unsafe fn em_uso(segura: &IUnknown) -> bool {
    let v = segura.vtable();
    (v.AddRef)(segura.as_raw());
    // O nosso é um; mais do que isso, alguém pediu para o processo esperar.
    (v.Release)(segura.as_raw()) > 1 || !ajudante::janelas_a_vista().is_empty()
}

pub unsafe fn servir() -> i32 {
    let Ok(h) = ajudante::janela(WINDOW_EX_STYLE(0), Some(procedimento), w!("matrix-arquivos-menu")) else { return 2 };
    let segura: IUnknown = Segura.into();
    SHSetInstanceExplorer(&segura);
    ajudante::ouvir(h, |_| ());
    ajudante::vigiar_janelas();
    ajudante::dizer(recado!["pronto"]);
    let mut m = MSG::default();
    let mut parado = Instant::now();
    SetTimer(h, 1, 200, None);
    while GetMessageW(&mut m, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
        // Escolhido e já sem nada na tela: dois segundos de folga, porque uma janela pode demorar a nascer.
        if USOU.get() {
            if em_uso(&segura) {
                parado = Instant::now();
            } else if parado.elapsed() > Duration::from_secs(2) {
                break;
            }
        } else {
            parado = Instant::now();
        }
    }
    // Sem descarregar as extensões uma a uma: uma que trave ao sair prenderia o processo.
    std::process::exit(0)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn os_textos_do_menu() {
        assert_eq!(limpo("&Abrir\tEnter"), "Abrir");
        assert_eq!(limpo("P&&B  "), "P&B");
        assert_eq!(limpo("\t"), "");
        let r = recado!["menu", "i", "12", "Extrair", "m", "3", "7-Zip"];
        assert_eq!(itens(&r), [Item { nome: "Extrair".into(), qual: 12, abre: false }, Item { nome: "7-Zip".into(), qual: 3, abre: true }]);
        assert!(itens(&recado!["menu"]).is_empty());
    }
}

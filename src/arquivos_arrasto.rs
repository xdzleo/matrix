//! ARRASTAR E SOLTAR COM OS OUTROS PROGRAMAS, nos dois sentidos.
//!
//! O PROBLEMA: o Matrix é administrador, e o Windows não deixa um programa comum soltar nada numa janela de
//! administrador (é a proteção dele, e ela fica ligada). E quem arrasta para fora daqui estaria entregando a
//! outro programa um objeto que roda com poderes demais.
//!
//! A SAÍDA: quem fala com os outros é o ajudante (`arquivos_ajudante`), que é um programa comum. Ele tem duas
//! janelas que ninguém vê:
//! - o ALVO, em cima da nossa enquanto há um arrasto: é nele que o outro programa solta. Ele conta à nossa
//!   janela onde o cursor está, e ela responde se pode, e para qual pasta;
//! - o PUXADOR, um quadrado debaixo do cursor quando se arrasta daqui para fora: o botão do mouse é passado
//!   da nossa janela para ele, e dali em diante o arrasto é dele, como o de qualquer programa.
//! O arrasto dentro da nossa janela não passa por aqui: é todo de `arquivos`, e começa na hora.
//!
//! SÓ CAMINHOS atravessam. Quem copia e move é sempre `arquivos_acoes`, também sem administrador.
use crate::arquivos_ajudante::{self as ajudante, Recado, Uso};
use crate::recado;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, INFINITE};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const COPIAR: u32 = 1;
pub const MOVER: u32 = 2;

/* ---------------- o que acontece ao soltar ---------------- */

/// O mesmo caminho, sem ligar para a caixa das letras. Podem ser cem mil: o tamanho resolve quase todos.
fn mesmo(a: &Path, b: &Path) -> bool {
    let (a, b) = (a.as_os_str(), b.as_os_str());
    a.len() == b.len() && (a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase())
}
fn mesmo_disco(a: &Path, b: &Path) -> bool {
    let disco = |p: &Path| p.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase());
    disco(a) == disco(b)
}

/// O que soltar `itens` em `para` faz, como no Explorer: no mesmo disco move, entre discos copia, Ctrl copia e
/// Shift move. `deixa`: o que o programa de origem permite. Zero: ali não.
pub fn efeito(itens: &[PathBuf], para: &Path, (ctrl, shift): (bool, bool), deixa: u32) -> u32 {
    // Uma pasta não cabe dentro dela mesma.
    let acima: Vec<&Path> = para.ancestors().collect();
    if itens.iter().any(|i| acima.iter().any(|a| mesmo(i, a))) {
        return 0;
    }
    let e = match (ctrl, shift) {
        // O Explorer faria um atalho.
        (true, true) => 0,
        (true, _) => deixa & COPIAR,
        (_, true) => deixa & MOVER,
        _ if deixa & MOVER != 0 && itens.first().is_some_and(|i| mesmo_disco(i, para)) => MOVER,
        _ if deixa & COPIAR != 0 => COPIAR,
        _ => deixa & MOVER,
    };
    // Mover para onde já está não é nada.
    let ja_esta = || !itens.is_empty() && itens.iter().all(|i| i.parent().is_some_and(|p| mesmo(p, para)));
    if e == MOVER && ja_esta() { 0 } else { e }
}

/* ---------------- no ajudante ---------------- */

/// A última resposta da janela: a de qual pergunta, o que se pode ali e em que pasta.
static PODE: Mutex<(i32, u32, PathBuf)> = Mutex::new((0, 0, PathBuf::new()));
static RESPONDEU: Condvar = Condvar::new();
static DESISTIR: AtomicBool = AtomicBool::new(false);
/// O evento de "a cópia do que foi solto acabou".
static ACABOU: AtomicIsize = AtomicIsize::new(0);
/// Ainda há um trabalho do Windows neste processo: ele não sai com a janela.
static ENTREGOU: AtomicBool = AtomicBool::new(false);

fn pode() -> std::sync::MutexGuard<'static, (i32, u32, PathBuf)> {
    PODE.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    static ALVO: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static PUXADOR: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static CARGA: RefCell<Option<IDataObject>> = const { RefCell::new(None) };
    /// O que se arrasta agora saiu daqui?
    static NOSSA: Cell<bool> = const { Cell::new(false) };
    /// Quem deixou a gente copiar depois de soltar, e espera saber que acabou.
    static ESPERAM: RefCell<Vec<(IDataObjectAsyncCapability, u32)>> = const { RefCell::new(Vec::new()) };
}

fn formato(nome: PCWSTR) -> FORMATETC {
    FORMATETC { cfFormat: unsafe { RegisterClipboardFormatW(nome) } as u16, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

/// Os arquivos que vêm no arrasto.
pub(crate) unsafe fn arquivos(d: &IDataObject) -> Vec<PathBuf> {
    let f = FORMATETC { cfFormat: CF_HDROP.0, ..formato(w!("Shell IDList Array")) };
    let Ok(mut m) = d.GetData(&f) else { return Vec::new() };
    let v = crate::arquivos_acoes::do_hdrop(HDROP(m.u.hGlobal.0));
    ReleaseStgMedium(&mut m);
    v
}

/// Há arquivos que ainda não existem no disco (de dentro de um zip aberto, de uma página)?
pub(crate) unsafe fn por_nascer(d: &IDataObject) -> bool {
    let f = FORMATETC { tymed: (TYMED_HGLOBAL.0 | TYMED_ISTREAM.0) as u32, ..formato(w!("FileGroupDescriptorW")) };
    d.QueryGetData(&f) == S_OK
}

/// Conta a quem arrastou que mover já foi resolvido aqui: sem isto alguns programas apagariam o original.
pub(crate) unsafe fn dizer_que_moveu(d: &IDataObject) {
    for (nome, valor) in [(CFSTR_PERFORMEDDROPEFFECT, 0u32), (CFSTR_LOGICALPERFORMEDDROPEFFECT, MOVER)] {
        let Ok(g) = GlobalAlloc(GMEM_MOVEABLE, 4) else { return };
        let p = GlobalLock(g) as *mut u32;
        if !p.is_null() {
            p.write_unaligned(valor);
            let _ = GlobalUnlock(g);
        }
        let mut m = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, ..Default::default() };
        m.u.hGlobal = g;
        // Aceito, o pedaço de memória passa a ser dele.
        if d.SetData(&formato(nome), &m, true).is_err() {
            let _ = GlobalFree(g);
        }
    }
}

#[implement(IDropTarget)]
struct Alvo {
    dados: RefCell<Option<IDataObject>>,
    /// Quem desenha a figura do que vem arrastado.
    figura: Option<IDropTargetHelper>,
    /// Onde se estava na última conta à janela, e o número dela.
    onde: Cell<(i32, i32, bool, bool)>,
    vez: Cell<i32>,
}
impl Alvo {
    fn novo() -> Alvo {
        Alvo { dados: RefCell::new(None), figura: unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok(), onde: Cell::new((i32::MIN, 0, false, false)), vez: Cell::new(0) }
    }
    /// Conta à janela onde o cursor está. Parado, não repete.
    fn contar(&self, teclas: MODIFIERKEYS_FLAGS, p: &POINTL, sempre: bool) -> i32 {
        let agora = (p.x, p.y, teclas.0 & MK_CONTROL.0 != 0, teclas.0 & MK_SHIFT.0 != 0);
        if self.onde.replace(agora) != agora || sempre {
            self.vez.set(self.vez.get() + 1);
            ajudante::dizer(recado!["sobre", self.vez.get().to_string(), agora.0.to_string(), agora.1.to_string(), (agora.2 as i32).to_string(), (agora.3 as i32).to_string()]);
        }
        self.vez.get()
    }
}
#[allow(non_snake_case)]
impl IDropTarget_Impl for Alvo_Impl {
    fn DragEnter(&self, d: Option<&IDataObject>, teclas: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            let deixa = (*e).0;
            *e = DROPEFFECT_NONE;
            let Some(d) = d else { return Ok(()) };
            {
                let mut p = pode();
                (p.1, p.2) = (0, PathBuf::new());
            }
            let v = arquivos(d);
            let nascer = v.is_empty() && por_nascer(d);
            *self.dados.borrow_mut() = Some(d.clone());
            ajudante::dizer(recado!["entrou", deixa.to_string(), (nascer as i32).to_string()].into_iter().chain(v.into_iter().map(Into::into)).collect());
            self.contar(teclas, p, true);
            if let Some(f) = &self.figura {
                let _ = f.DragEnter(ALVO.get(), d, &POINT { x: p.x, y: p.y }, *e);
            }
        }
        Ok(())
    }
    fn DragOver(&self, teclas: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        self.contar(teclas, p, false);
        // A resposta desta vem na próxima: o Windows pergunta sem parar enquanto se arrasta.
        unsafe {
            *e = DROPEFFECT(pode().1 & (*e).0);
            if let Some(f) = &self.figura {
                let _ = f.DragOver(&POINT { x: p.x, y: p.y }, *e);
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        *self.dados.borrow_mut() = None;
        if let Some(f) = &self.figura {
            let _ = unsafe { f.DragLeave() };
        }
        ajudante::dizer(recado!["saiu"]);
        Ok(())
    }
    fn Drop(&self, d: Option<&IDataObject>, teclas: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            let deixa = (*e).0;
            *e = DROPEFFECT_NONE;
            *self.dados.borrow_mut() = None;
            let Some(d) = d else { return Ok(()) };
            // Soltar vale para onde o cursor está agora, e não para a última resposta.
            let vez = self.contar(teclas, p, true);
            let (efeito, para) = {
                let (g, _) = RESPONDEU.wait_timeout_while(pode(), Duration::from_millis(800), |g| g.0 < vez).unwrap_or_else(|e| e.into_inner());
                if g.0 < vez { (0, PathBuf::new()) } else { (g.1 & deixa, g.2.clone()) }
            };
            if let Some(f) = &self.figura {
                let _ = f.Drop(d, &POINT { x: p.x, y: p.y }, DROPEFFECT(efeito));
            }
            let v = arquivos(d);
            if efeito == 0 || v.is_empty() && !por_nascer(d) {
                ajudante::dizer(recado!["saiu"]);
                return Ok(());
            }
            if v.is_empty() {
                // Eles só nascem ao serem pedidos, e isso o próprio Windows sabe fazer com qualquer pasta.
                ENTREGOU.store(true, Ordering::Release);
                let feito = entregar(d, &para, teclas, p);
                ajudante::dizer(recado!["entregue", (feito.is_ok() as i32).to_string()]);
                *e = feito.unwrap_or(DROPEFFECT_NONE);
                return Ok(());
            }
            if efeito == MOVER {
                // Quem move é a gente, e o original some sozinho: responder "movido" faria o outro apagá-lo.
                dizer_que_moveu(d);
            } else {
                *e = DROPEFFECT(efeito);
            }
            let evento = HANDLE(ACABOU.load(Ordering::Acquire) as *mut _);
            let _ = windows::Win32::System::Threading::ResetEvent(evento);
            ajudante::dizer(recado!["soltou", efeito.to_string()].into_iter().chain(v.into_iter().map(Into::into)).collect());
            if NOSSA.get() {
                return Ok(());
            }
            // Alguns programas dão um arquivo de passagem e o apagam quando o arrasto acaba: a resposta só vai
            // com a cópia pronta. Quem sabe esperar solto (o Explorer) não fica parado.
            if let Ok(a) = d.cast::<IDataObjectAsyncCapability>() {
                if a.GetAsyncMode().is_ok_and(|s| s.as_bool()) && a.StartOperation(None).is_ok() {
                    ENTREGOU.store(true, Ordering::Release);
                    ESPERAM.with(|v| v.borrow_mut().push((a, (*e).0)));
                    return Ok(());
                }
            }
            let _ = CoWaitForMultipleHandles(0, INFINITE, &[evento]);
        }
        Ok(())
    }
}

/// Solta na pasta como o Explorer soltaria. Só copiar: tirar de lá é com a pessoa.
pub(crate) unsafe fn entregar(d: &IDataObject, para: &Path, teclas: MODIFIERKEYS_FLAGS, p: &POINTL) -> Result<DROPEFFECT> {
    let pasta: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(para.as_os_str()), None)?;
    let alvo: IDropTarget = pasta.BindToHandler(None, &BHID_SFUIObject)?;
    let mut e = DROPEFFECT_COPY;
    let com_botao = MODIFIERKEYS_FLAGS(teclas.0 | MK_LBUTTON.0);
    alvo.DragEnter(d, com_botao, *p, &mut e)?;
    e = DROPEFFECT_COPY;
    alvo.DragOver(com_botao, *p, &mut e)?;
    e = DROPEFFECT_COPY;
    alvo.Drop(d, teclas, *p, &mut e)?;
    Ok(e)
}

/// O arrasto que sai daqui.
#[implement(IDropSource)]
struct Origem {
    /// O botão já foi visto apertado: solto antes disso não é "soltar aqui".
    viu: Cell<bool>,
}
#[allow(non_snake_case)]
impl IDropSource_Impl for Origem_Impl {
    fn QueryContinueDrag(&self, esc: BOOL, teclas: MODIFIERKEYS_FLAGS) -> HRESULT {
        if esc.as_bool() || DESISTIR.load(Ordering::Acquire) {
            return DRAGDROP_S_CANCEL;
        }
        match (teclas.0 & MK_LBUTTON.0 != 0, self.viu.get()) {
            (true, _) => {
                self.viu.set(true);
                S_OK
            }
            (_, true) => DRAGDROP_S_DROP,
            _ => DRAGDROP_S_CANCEL,
        }
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

const PUXADOR_LADO: i32 = 200;
/// Longe de qualquer tela: some da frente sem que o Windows passe a frente a outro.
const LONGE: i32 = -32000;

/// O puxador debaixo do cursor.
unsafe fn por_o_puxador() {
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    let l = PUXADOR_LADO;
    let _ = SetWindowPos(PUXADOR.get(), HWND_TOPMOST, p.x - l / 2, p.y - l / 2, l, l, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    ajudante::dizer(recado!["pegue", (PUXADOR.get().0 as isize).to_string()]);
}

/// O botão do mouse chegou ao puxador: daqui até soltar, o arrasto é do Windows.
unsafe fn levar(h: HWND) {
    let _ = KillTimer(h, 1);
    let Some(d) = CARGA.with(|c| c.borrow_mut().take()) else { return };
    let _ = SetWindowPos(h, None, LONGE, LONGE, 1, 1, SWP_NOZORDER | SWP_NOACTIVATE);
    NOSSA.set(true);
    let o: IDropSource = Origem { viu: Cell::new(false) }.into();
    let r = SHDoDragDrop(h, &d, &o, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK);
    NOSSA.set(false);
    // Ele fica, longe da tela e com a frente: a nossa janela a toma de volta, e escondê-lo a daria a outro.
    ajudante::dizer(recado!["levado", r.map_or(0, |e| e.0).to_string()]);
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        ajudante::CHEGOU => {
            ajudante::recebidos().into_iter().for_each(|r| atender(r));
            return LRESULT(0);
        }
        WM_MOUSEACTIVATE if h == ALVO.get() => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN if h == PUXADOR.get() => {
            levar(h);
            return LRESULT(0);
        }
        // O botão não veio: a pessoa soltou antes.
        WM_TIMER if h == PUXADOR.get() => {
            let _ = KillTimer(h, 1);
            let _ = ShowWindow(h, SW_HIDE);
            if CARGA.with(|c| c.borrow_mut().take()).is_some() {
                ajudante::dizer(recado!["levado", "0"]);
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

unsafe fn atender(r: Option<Recado>) {
    let Some(r) = r else {
        // A janela fechou: as nossas somem já, e o processo assim que o último trabalho dele acabar.
        let _ = ShowWindow(ALVO.get(), SW_HIDE);
        let _ = ShowWindow(PUXADOR.get(), SW_HIDE);
        PostQuitMessage(0);
        return;
    };
    let n = |i| ajudante::numero(&r, i);
    match r[0].to_str().unwrap_or("") {
        "alvo" => {
            let _ = SetWindowPos(ALVO.get(), HWND_TOPMOST, n(1), n(2), n(3), n(4), SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        "sem alvo" => {
            let _ = ShowWindow(ALVO.get(), SW_HIDE);
        }
        "levar" => {
            DESISTIR.store(false, Ordering::Release);
            let d = crate::arquivos_menu::da_casca(&ajudante::caminhos(&r, 1)).and_then(|a| a.BindToHandler::<_, IDataObject>(None, &BHID_DataObject));
            match d {
                Ok(d) => {
                    CARGA.with(|c| *c.borrow_mut() = Some(d));
                    SetTimer(PUXADOR.get(), 1, 2000, None);
                    por_o_puxador();
                }
                Err(_) => drop(ajudante::dizer(recado!["levado", "0"])),
            }
        }
        // O cursor já tinha andado para fora dele.
        "aqui" if CARGA.with(|c| c.borrow().is_some()) => por_o_puxador(),
        "acabou" => {
            for (a, e) in ESPERAM.with(|v| std::mem::take(&mut *v.borrow_mut())) {
                let _ = a.EndOperation(S_OK, None, e);
            }
        }
        _ => {}
    }
}

/// O que não pode esperar a thread principal, que pode estar no meio de um arrasto.
fn na_hora(r: Option<&Recado>) {
    let acabou = || unsafe {
        let _ = SetEvent(HANDLE(ACABOU.load(Ordering::Acquire) as *mut _));
    };
    match r.map(|r| (r, r[0].to_str().unwrap_or(""))) {
        Some((r, "pode")) => {
            *pode() = (ajudante::numero(r, 1), ajudante::numero(r, 2) as u32, r.get(3).map(PathBuf::from).unwrap_or_default());
            RESPONDEU.notify_all();
        }
        Some((_, "desistir")) => DESISTIR.store(true, Ordering::Release),
        Some((_, "acabou")) => acabou(),
        Some(_) => {}
        None => {
            DESISTIR.store(true, Ordering::Release);
            acabou();
            // Preso no programa de alguém, ele não fica para trás.
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(5));
                if !ENTREGOU.load(Ordering::Acquire) {
                    std::process::exit(0);
                }
            });
        }
    }
}

/// As duas janelas, por cima de tudo e quase transparentes: com zero o cursor passaria por elas.
unsafe fn montar() -> Result<()> {
    let nova = || -> Result<HWND> {
        let h = ajudante::janela(WS_EX_LAYERED | WS_EX_TOPMOST, Some(procedimento), w!("matrix-arquivos-arrasto"))?;
        SetLayeredWindowAttributes(h, COLORREF(0), 1, LWA_ALPHA)?;
        Ok(h)
    };
    ALVO.set(nova()?);
    PUXADOR.set(nova()?);
    ACABOU.store(CreateEventW(None, true, false, None)?.0 as isize, Ordering::Release);
    RegisterDragDrop(ALVO.get(), &IDropTarget::from(Alvo::novo()))
}

pub unsafe fn servir() -> i32 {
    if montar().is_err() {
        return 2;
    }
    let uso = Uso::novo();
    ajudante::ouvir(ALVO.get(), na_hora);
    ajudante::dizer(recado!["pronto"]);
    let mut m = MSG::default();
    while GetMessageW(&mut m, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    let _ = RevokeDragDrop(ALVO.get());
    if ENTREGOU.load(Ordering::Acquire) {
        uso.esperar();
    }
    0
}

#[cfg(test)]
#[path = "arquivos_arrasto_testes.rs"]
mod testes;

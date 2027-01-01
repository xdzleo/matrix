//! A ÁREA DE TRABALHO E OS OUTROS PROGRAMAS: arrastar para eles, receber deles, e as opções que eles põem no menu.
//!
//! O ARRASTO É UM SÓ, o do Windows: ao andar com o botão apertado, os arquivos já estão nas mãos dele, e cada tela
//! daqui é um dos destinos. Solto aqui, arruma os ícones como sempre; solto noutro programa, é com ele. Dá para ser
//! direto, sem o ajudante que a janela dos arquivos usa, porque este processo já é comum.
//!
//! AS OPÇÕES (7-Zip, "Abrir com") são código de outros programas: essas ficam no ajudante (`arquivos_menu`).
use super::*;
use crate::arquivos_ajudante::{self as ajudante, Distante, Recado};
use crate::arquivos_arrasto::{self as arrasto, COPIAR, MOVER};
use crate::{arquivos_menu as programas, recado};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::*;

thread_local! {
    /// O arrasto do Windows em andamento começou aqui.
    static LEVANDO: Cell<bool> = const { Cell::new(false) };
    /// Quem deixou a gente copiar depois de soltar, e espera saber que acabou.
    static ESPERAM: RefCell<Vec<(u32, IDataObjectAsyncCapability, u32)>> = const { RefCell::new(Vec::new()) };
    static PROGRAMAS: RefCell<Option<Programas>> = const { RefCell::new(None) };
    static VEZ: Cell<u32> = const { Cell::new(0) };
}
fn vez() -> u32 {
    VEZ.set(VEZ.get() + 1);
    VEZ.get()
}
pub(super) fn levando() -> bool {
    LEVANDO.get()
}

/* ---------------- para fora ---------------- */

/// Entrega ao Windows o arrasto que começou em `h`, e volta quando ele acaba. `false`: não deu, e segue o daqui.
pub(super) unsafe fn levar(h: HWND, itens: &[PathBuf]) -> bool {
    // Só a Lixeira ou o Este Computador: esses não saem daqui.
    let Ok(d) = programas::da_casca(itens).and_then(|a| a.BindToHandler::<_, IDataObject>(None, &BHID_DataObject)) else { return false };
    LEVANDO.set(true);
    let _ = ReleaseCapture();
    ajudante::deixar_na_frente();
    let r = SHDoDragDrop(h, &d, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK);
    LEVANDO.set(false);
    if r.is_err() {
        SetCapture(h);
    }
    r.is_ok()
}

/* ---------------- para dentro ---------------- */

/// Em que se está em cima.
#[derive(Clone, Debug, PartialEq)]
enum Onde {
    Livre(Casa),
    Pasta(String, PathBuf),
    Lixeira(String),
    /// Numa caixa: a pasta dela, ou a da área se ela só junta ícones.
    Caixa(u32, Option<PathBuf>),
}
struct Vindo {
    itens: Vec<PathBuf>,
    /// Ainda não existem no disco (de dentro de um zip aberto, de uma página).
    por_nascer: bool,
}

impl Area {
    fn onde_cai(&self, h: HWND, p: &POINTL) -> Option<Onde> {
        let t = self.tela_de(h)?;
        let aqui = (p.x - self.telas[t].r.left, p.y - self.telas[t].r.top);
        let coisa = self.em(t, aqui).filter(|c| !(levando() && self.escolhidos.contains(c))).and_then(|c| self.coisa(&c));
        Some(match coisa {
            Some(c) if c.especial == Some(LIXEIRA) => Onde::Lixeira(c.chave.clone()),
            Some(c) if c.pasta => Onde::Pasta(c.chave.clone(), c.caminho.clone()),
            _ if self.caixa_em(t, aqui).is_some() => {
                let id = self.caixa_em(t, aqui)?;
                Onde::Caixa(id, self.pasta_da(id))
            }
            _ => {
                let (c, l) = self.grades.get(t)?.casa_em(aqui.0 as f32, aqui.1 as f32);
                Onde::Livre(Casa { tela: t, c, l })
            }
        })
    }
    /// Acende a pasta que vai receber.
    fn acender(&mut self, quem: Option<String>) {
        if quem != self.sobre {
            let era = std::mem::replace(&mut self.sobre, quem);
            self.repintar_estes(era.iter().chain(&self.sobre));
        }
    }
    /// O arrasto saiu das nossas telas: os fantasmas também.
    fn fantasmas_fora(&mut self) {
        if let Some(ate) = self.arrasto.as_ref().filter(|a| a.andou).map(|a| a.ate) {
            self.repintar_fantasmas(ate);
        }
        if let Some(a) = &mut self.arrasto {
            a.ate = POINT { x: -32000, y: -32000 };
        }
        self.acender(None);
    }
}

fn teclas_de(t: MODIFIERKEYS_FLAGS) -> (bool, bool) {
    (t.0 & MK_CONTROL.0 != 0, t.0 & MK_SHIFT.0 != 0)
}

/// O que soltar ali faz. `pessoa`: a pasta da área de trabalho dela.
fn efeito(v: &Vindo, onde: &Onde, pessoa: Option<&Path>, teclas: (bool, bool), deixa: u32) -> u32 {
    let em = |p: &Path| if v.por_nascer { deixa & COPIAR } else if v.itens.is_empty() { 0 } else { arrasto::efeito(&v.itens, p, teclas, deixa) };
    match onde {
        // Os daqui só mudam de casa.
        Onde::Livre(_) | Onde::Caixa(_, None) if levando() => MOVER,
        Onde::Livre(_) | Onde::Caixa(_, None) => pessoa.map_or(0, em),
        Onde::Pasta(_, p) | Onde::Caixa(_, Some(p)) => em(p),
        Onde::Lixeira(_) if v.itens.is_empty() => 0,
        Onde::Lixeira(_) => deixa & MOVER,
    }
}

#[implement(IDropTarget)]
struct Alvo {
    h: HWND,
    vindo: RefCell<Option<Vindo>>,
    /// Quem desenha a figura do que vem arrastado. O que sai daqui já tem os fantasmas.
    figura: Option<IDropTargetHelper>,
}
impl Alvo {
    fn em(&self, teclas: MODIFIERKEYS_FLAGS, p: &POINTL, deixa: u32) -> Option<(Onde, u32)> {
        let v = self.vindo.borrow();
        com(|a| {
            let onde = a.onde_cai(self.h, p)?;
            let mut e = efeito(v.as_ref()?, &onde, da_pessoa(a).as_deref(), teclas_de(teclas), deixa);
            // Da pasta de uma caixa para a área, o arquivo sai do lugar: vale o que valeria entre duas pastas.
            let de_fora = if levando() && matches!(onde, Onde::Livre(_) | Onde::Caixa(_, None)) { a.de_fora() } else { Vec::new() };
            if let Some(p) = da_pessoa(a).filter(|_| !de_fora.is_empty()) {
                e = arrasto::efeito(&de_fora, &p, teclas_de(teclas), deixa);
            }
            Some((onde, e))
        }).flatten()
    }
    fn passar(&self, teclas: MODIFIERKEYS_FLAGS, p: &POINTL, deixa: u32) -> u32 {
        let r = self.em(teclas, p, deixa);
        com(|a| {
            if levando() {
                let Some(t) = a.tela_de(self.h) else { return };
                let aqui = (p.x - a.telas[t].r.left, p.y - a.telas[t].r.top);
                a.moveu(t, aqui);
            } else {
                a.acender(match &r {
                    Some((Onde::Pasta(c, _) | Onde::Lixeira(c), e)) if *e != 0 => Some(c.clone()),
                    _ => None,
                });
            }
        });
        r.map_or(0, |r| r.1)
    }
}
#[allow(non_snake_case)]
impl IDropTarget_Impl for Alvo_Impl {
    fn DragEnter(&self, d: Option<&IDataObject>, teclas: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            let deixa = (*e).0;
            *e = DROPEFFECT_NONE;
            let Some(d) = d else { return Ok(()) };
            let itens = if levando() { com(|a| a.arquivos_escolhidos()).unwrap_or_default() } else { arrasto::arquivos(d) };
            let por_nascer = itens.is_empty() && arrasto::por_nascer(d);
            *self.vindo.borrow_mut() = Some(Vindo { itens, por_nascer });
            *e = DROPEFFECT(self.passar(teclas, p, deixa));
            if let Some(f) = self.figura.as_ref().filter(|_| !levando()) {
                let _ = f.DragEnter(self.h, d, &POINT { x: p.x, y: p.y }, *e);
            }
        }
        Ok(())
    }
    fn DragOver(&self, teclas: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *e = DROPEFFECT(self.passar(teclas, p, (*e).0));
            if let Some(f) = self.figura.as_ref().filter(|_| !levando()) {
                let _ = f.DragOver(&POINT { x: p.x, y: p.y }, *e);
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        *self.vindo.borrow_mut() = None;
        com(Area::fantasmas_fora);
        if let Some(f) = self.figura.as_ref().filter(|_| !levando()) {
            let _ = unsafe { f.DragLeave() };
        }
        Ok(())
    }
    fn Drop(&self, d: Option<&IDataObject>, teclas: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            let r = self.em(teclas, p, (*e).0);
            *e = DROPEFFECT_NONE;
            let vindo = self.vindo.borrow_mut().take();
            let nossa = levando();
            if let (Some(f), Some(d), false) = (&self.figura, d, nossa) {
                let _ = f.Drop(d, &POINT { x: p.x, y: p.y }, DROPEFFECT(r.as_ref().map_or(0, |r| r.1)));
            }
            com(|a| a.acender(None));
            let (Some((onde, ef)), Some(v), Some(d)) = (r.filter(|r| r.1 != 0), vindo, d) else {
                com(Area::largar);
                return Ok(());
            };
            if nossa {
                // Numa casa, já mudou de lugar; numa pasta ou na Lixeira, volta o que fazer.
                if let Some(mut q) = com(|a| a.soltar_em(POINT { x: p.x, y: p.y })).flatten() {
                    if ef == COPIAR && q.fazer == Fazer::Mover {
                        q.fazer = Fazer::Copiar;
                    }
                    pedir(q);
                }
                *e = DROPEFFECT(ef);
                return Ok(());
            }
            let (fazer, para) = match onde {
                Onde::Lixeira(_) => (Fazer::Lixeira, PathBuf::new()),
                Onde::Pasta(_, p) | Onde::Caixa(_, Some(p)) => (if ef == MOVER { Fazer::Mover } else { Fazer::Copiar }, p),
                Onde::Livre(_) | Onde::Caixa(..) => {
                    let Some(p) = com(|a| {
                        let ate = Instant::now() + Duration::from_secs(3600);
                        (a.perto, a.cx.perto) = match onde {
                            Onde::Livre(casa) => (Some((casa, ate)), None),
                            Onde::Caixa(id, _) => (Some((a.casa_do_foco(), ate)), Some((id, ate))),
                            _ => (None, None),
                        };
                        da_pessoa(a)
                    }).flatten() else { return Ok(()) };
                    (if ef == MOVER { Fazer::Mover } else { Fazer::Copiar }, p)
                }
            };
            if v.por_nascer {
                // Eles só nascem ao serem pedidos, e isso o próprio Windows sabe fazer com qualquer pasta.
                let r = arrasto::entregar(d, &para, teclas, p);
                entregar(Volta::Fez(if r.is_ok() { Fim::Feito } else { Fim::Falhou }));
                *e = r.unwrap_or(DROPEFFECT_NONE);
                return Ok(());
            }
            if ef == MOVER {
                // Quem move é a gente, e o original some sozinho: responder "movido" faria o outro apagá-lo.
                arrasto::dizer_que_moveu(d);
            } else {
                *e = DROPEFFECT(ef);
            }
            let q = acoes::Pedido { fazer, itens: v.itens, para, nome: OsString::new() };
            // Alguns programas dão um arquivo de passagem e o apagam quando o arrasto acaba: a resposta só vai com a
            // cópia pronta. Quem sabe esperar solto (o Explorer) não fica parado.
            if let Ok(a) = d.cast::<IDataObjectAsyncCapability>() {
                if a.GetAsyncMode().is_ok_and(|s| s.as_bool()) && a.StartOperation(None).is_ok() {
                    let n = vez();
                    ESPERAM.with(|v| v.borrow_mut().push((n, a, (*e).0)));
                    acoes::fazer(q, |_| (), move |f| entregar(Volta::Soltou(n, f)));
                    return Ok(());
                }
            }
            let Ok(evento) = CreateEventW(None, true, false, None) else {
                pedir(q);
                return Ok(());
            };
            let n = evento.0 as usize;
            acoes::fazer(q, |_| (), move |f| {
                entregar(Volta::Fez(f));
                let _ = SetEvent(HANDLE(n as *mut _));
            });
            // A área segue desenhando enquanto isso.
            let ok = CoWaitForMultipleHandles(COWAIT_DISPATCH_WINDOW_MESSAGES.0 as u32, INFINITE, &[evento]).is_ok();
            // Sem ter esperado, a thread ainda vai usá-lo.
            if ok {
                let _ = CloseHandle(evento);
            }
        }
        Ok(())
    }
}

/// Acabou o que se soltou: quem deu os arquivos já pode dispor deles.
pub(super) unsafe fn acabou(n: u32) {
    let v = ESPERAM.with(|v| {
        let mut v = v.borrow_mut();
        v.iter().position(|x| x.0 == n).map(|i| v.remove(i))
    });
    if let Some((_, a, e)) = v {
        let _ = a.EndOperation(S_OK, None, e);
    }
}

pub(in super::super) fn alvo(h: HWND) -> IDropTarget {
    Alvo { h, vindo: RefCell::new(None), figura: unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok() }.into()
}
/// Esta tela passa a receber o que se solta.
pub(super) unsafe fn receber(h: HWND) {
    if let Err(e) = RegisterDragDrop(h, &alvo(h)) {
        eprintln!("area: não recebe arquivos arrastados ({e})");
    }
}
pub(super) unsafe fn nao_receber(h: HWND) {
    let _ = RevokeDragDrop(h);
}
/// Nas provas: como se o arrasto fosse daqui.
#[cfg(test)]
pub(in super::super) fn fingir_que_leva(sim: bool) {
    LEVANDO.set(sim);
}

/* ---------------- as opções dos outros programas ---------------- */

/// Uma extensão que não responde em tanto tempo não vai responder.
const ESPERA_MS: u32 = 8000;
struct Programas {
    vez: u32,
    d: Distante,
    h: HWND,
    onde: POINT,
    /// Já se escolheu: dali em diante ele acaba quando quiser.
    usou: bool,
}

unsafe fn contar_o_tempo(sim: bool) {
    let m = HWND(MESTRA.load(Ordering::Acquire) as *mut _);
    if sim {
        SetTimer(m, RELOGIO_PROGRAMAS, ESPERA_MS, None);
    } else {
        let _ = KillTimer(m, RELOGIO_PROGRAMAS);
    }
}

/// Pede as opções para estes, ou para a própria área de trabalho.
pub(super) unsafe fn mais_opcoes(h: HWND, itens: Vec<PathBuf>, onde: POINT) {
    let (modo, v) = if itens.is_empty() { ("fundo", com(|a| da_pessoa(a)).flatten().into_iter().collect()) } else { ("itens", itens) };
    let n = vez();
    ajudante::deixar_na_frente();
    let d = Distante::novo("menu", move |r| entregar(Volta::Programas(n, r)));
    d.dizer(recado!["menu", modo].into_iter().chain(v.into_iter().map(Into::into)).collect());
    contar_o_tempo(true);
    PROGRAMAS.with(|p| *p.borrow_mut() = Some(Programas { vez: n, d, h, onde, usou: false }));
}

unsafe fn desistir(porque: PCWSTR) {
    contar_o_tempo(false);
    // Largado, ele é derrubado, a não ser que já esteja fazendo o que se pediu.
    let Some(p) = PROGRAMAS.with(|p| p.borrow_mut().take()) else { return };
    let h = p.h;
    drop(p);
    if !porque.is_null() {
        MessageBoxW(h, porque, w!("Área de trabalho"), MB_OK | MB_ICONINFORMATION);
    }
}
pub(super) unsafe fn demorou() {
    desistir(w!("Uma extensão de outro programa não respondeu."));
}

pub(super) unsafe fn dos_programas(n: u32, r: Option<Recado>) {
    let Some((d, h, onde, usou)) = PROGRAMAS.with(|p| p.borrow().as_ref().filter(|p| p.vez == n).map(|p| (p.d.clone(), p.h, p.onde, p.usou))) else { return };
    let Some(r) = r else {
        return desistir(if usou { PCWSTR::null() } else { w!("Uma extensão de outro programa caiu, e o menu dela foi junto.") });
    };
    match r[0].to_str().unwrap_or("") {
        "menu" => {
            contar_o_tempo(false);
            let v = programas::itens(&r);
            if v.is_empty() {
                return desistir(w!("Nenhum programa tem opções para isto."));
            }
            menu_escuro();
            let Ok(m) = CreatePopupMenu() else { return desistir(PCWSTR::null()) };
            for (i, x) in v.iter().enumerate() {
                // Um `&` só sublinharia a letra seguinte.
                let nome = x.nome.replace('&', "&&");
                let _ = AppendMenuW(m, MF_STRING, i + 1, &HSTRING::from(if x.abre { format!("{nome}\t›") } else { nome }));
            }
            let _ = SetForegroundWindow(h);
            let q = TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, onde.x, onde.y, h, None).0 as usize;
            let _ = DestroyMenu(m);
            match q.checked_sub(1).and_then(|q| v.get(q)) {
                // O ajudante caiu com o menu aberto, ou se pediu outro.
                _ if PROGRAMAS.with(|p| p.borrow().as_ref().map(|p| p.vez)) != Some(n) => {}
                None => desistir(PCWSTR::null()),
                Some(x) if x.abre => {
                    contar_o_tempo(true);
                    d.dizer(recado!["abrir", x.qual.to_string()]);
                }
                Some(x) => {
                    PROGRAMAS.with(|p| p.borrow_mut().iter_mut().for_each(|p| p.usou = true));
                    ajudante::deixar_na_frente();
                    d.dizer(recado!["usar", x.qual.to_string()]);
                    d.soltar();
                }
            }
        }
        "erro" => desistir(w!("O Windows não conseguiu ler as opções.")),
        "usado" => {
            // Desistir não é erro.
            const DESISTIU: [i32; 3] = [0, 0x8007_04C7u32 as i32, 0x8027_0000u32 as i32];
            desistir(if DESISTIU.contains(&ajudante::numero(&r, 1)) { PCWSTR::null() } else { w!("O programa não conseguiu fazer isso.") });
        }
        _ => {}
    }
}

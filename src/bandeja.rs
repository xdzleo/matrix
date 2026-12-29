//! OS ÍCONES PERTO DO RELÓGIO (Discord, Steam, antivírus): quem os recebe.
//!
//! COMO CHEGAM: o programa chama `Shell_NotifyIcon`, e o Windows procura a primeira janela da classe
//! `Shell_TrayWnd`, na ordem de cima para baixo, e manda a ela um `WM_COPYDATA`. Não há outro caminho
//! nem aviso. Aqui há uma janela dessa classe, escondida e acima da do Explorer: ela anota e REPASSA,
//! e a resposta do Explorer é a que o programa recebe. A bandeja dele segue igual.
//!
//! SE O MATRIX CAIR, a janela morre com ele, e a próxima da fila é de novo a do Explorer, que nunca
//! deixou de saber de nada.
//!
//! O QUE MAIS PASSA POR ESSA JANELA, e quebraria calado: a reserva de faixa da tela
//! (`SHAppBarMessage`, com um bloco de memória que só o processo dono da janela abre, ver
//! `faixa_da_tela`), "onde está o meu ícone?", os botões e o progresso na barra (o Windows acha a lista
//! dela pela propriedade `TaskbandHWND`, copiada para cá) e comandos soltos, repassados como vieram.
//!
//! OUTRO PROGRAMA IGUAL A ESTE (o Smooth) também tem a sua janela da classe e a põe por cima de tempos
//! em tempos. A daqui volta na hora (`EVENT_OBJECT_REORDER` só do processo dele) e repassa a ele o que
//! chega, para a bandeja dele também seguir. Um pedido que voltar para cá dando a volta segue direto
//! para o Explorer: não há laço.
//!
//! THREAD PRÓPRIA: quem chama espera a resposta, e não pode esperar pelo desenho do Matrix.
//!
//! O MATRIX É ADMINISTRADOR, e tudo o que chega é de programas comuns. Só entram as mensagens da lista
//! de `montar`, nada é lido fora do que chegou, e a janela de um programa elevado só recebe daqui
//! mensagens da faixa particular dela (`aceita`): senão um programa comum usaria o clique para mandar
//! nela pela mão do Matrix.
//!
//! OS QUE JÁ ESTAVAM ABERTOS só se apresentam quando ouvem `TaskbarCreated`, que é como o Explorer diz
//! que nasceu de novo. `chamar_os_de_antes` diz isso às janelas dos programas, menos às do Explorer.
use crate::bandeja_dados::*;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASSE: PCWSTR = w!("Shell_TrayWnd");
/// A marca da nossa janela: quem procura a barra do Windows a pula (`nossa`).
const MARCA: PCWSTR = w!("Matrix.Bandeja");
/// Por onde o Windows acha a lista de botões da barra.
const LISTA_DE_BOTOES: PCWSTR = w!("TaskbandHWND");

const SUBIR: u32 = WM_APP + 1;
const SAIR: u32 = WM_APP + 2;
const RELOGIO_DO_AVISO: usize = 1;
const RELOGIO_DOS_DE_ANTES: usize = 2;

/// Um ícone animado muda dezenas de vezes por segundo: a barra é avisada no máximo a cada tanto.
const ENTRE_AVISOS: Duration = Duration::from_millis(60);
/// Quanto se espera por um Explorer ocupado (o travado de vez é percebido antes).
const ESPERA: u32 = 4000;
/// Nada legítimo chega perto disto.
const MAIOR: usize = 1 << 16;

#[derive(Default)]
struct Estado {
    lista: Lista,
    /// Onde a barra mostra cada um, para quem pergunta.
    lugares: Vec<(u32, RECT)>,
    baloes: Vec<Aviso>,
    limpou: Option<Instant>,
}

/// O que há de novo num balão.
pub enum Aviso {
    Chegou { balao: Balao, imagem: Option<std::sync::Arc<Imagem>>, de: String },
    /// O programa o retirou.
    Calou(u32),
}

static ESTADO: Mutex<Option<Estado>> = Mutex::new(None);
static JANELA: AtomicUsize = AtomicUsize::new(0);
static LIGADA: AtomicBool = AtomicBool::new(false);
/// O Matrix mostra os balões: o Explorer recebe o pedido sem ele, para não sair em dobro.
static BALOES_AQUI: AtomicBool = AtomicBool::new(false);
static CONFERIU: AtomicU32 = AtomicU32::new(0);

fn com<T>(f: impl FnOnce(&mut Estado) -> T) -> T {
    f(ESTADO.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default))
}

/// Esta janela da classe da barra é a de um Matrix? De qualquer processo.
pub fn nossa(h: HWND) -> bool {
    unsafe { !GetPropW(h, MARCA).0.is_null() }
}

/// Chamada a cada volta do laço, barata. Uma cópia de teste nunca entra na área da pessoa.
pub fn ligar(quer: bool, baloes_aqui: bool) {
    BALOES_AQUI.store(quer && baloes_aqui, Ordering::Release);
    if quer != LIGADA.load(Ordering::Acquire) {
        if quer && crate::area_da_pessoa::copia_de_teste() && crate::area_da_pessoa::desta_thread().is_none_or(|a| a.eq_ignore_ascii_case("Default")) {
            return;
        }
        LIGADA.store(quer, Ordering::Release);
        if quer {
            if std::thread::Builder::new().name("matrix-bandeja".into()).spawn(|| unsafe { rodar() }).is_err() {
                LIGADA.store(false, Ordering::Release);
            }
        } else {
            desligar();
        }
        return;
    }
    // Se alguém ficou por cima sem o Windows avisar, a volta do laço percebe.
    let h = JANELA.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let agora = windows::Win32::System::SystemInformation::GetTickCount();
            if agora.wrapping_sub(CONFERIU.load(Ordering::Relaxed)) >= 1000 {
                CONFERIU.store(agora, Ordering::Relaxed);
                if FindWindowW(CLASSE, None).unwrap_or_default().0 as usize != h {
                    let _ = PostMessageW(HWND(h as *mut _), SUBIR, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}

fn desligar() {
    let h = JANELA.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), SAIR, WPARAM(0), LPARAM(0));
        }
    }
}

/// O Matrix está saindo: a janela vai embora já, e não com o processo.
pub fn destruir() {
    LIGADA.store(false, Ordering::Release);
    desligar();
    let ate = Instant::now() + Duration::from_millis(500);
    while JANELA.load(Ordering::Acquire) != 0 && Instant::now() < ate {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Os que se mostram agora, na ordem em que chegaram. O de um programa que morreu sai aqui.
pub fn icones() -> Vec<Icone> {
    if !LIGADA.load(Ordering::Acquire) {
        return Vec::new();
    }
    com(|e| {
        if e.limpou.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            e.limpou = Some(Instant::now());
            e.lista.limpar(|i| i.pid == unsafe { dono(HWND(i.janela as *mut _)) });
        }
        e.lista.a_vista()
    })
}

/// Onde a barra os mostra; vazio com ela escondida, e quem responde é o Explorer.
pub fn lugares(v: Vec<(u32, RECT)>) {
    if LIGADA.load(Ordering::Acquire) {
        com(|e| e.lugares = v);
    }
}

pub fn avisos() -> Vec<Aviso> {
    if !LIGADA.load(Ordering::Acquire) {
        return Vec::new();
    }
    com(|e| std::mem::take(&mut e.baloes))
}

/// Diz ao dono o que a pessoa fez com o ícone. `onde`: o ponto da tela. Da thread das janelas do
/// Matrix: foi ela que recebeu o clique, e só ela pode ceder a frente ao menu do programa.
pub fn gesto(id: u32, g: Gesto, onde: (i32, i32)) {
    let Some(i) = com(|e| e.lista.pegar(id).cloned()) else { return };
    unsafe {
        let h = HWND(i.janela as *mut _);
        if i.aviso == 0 || dono(h) != i.pid || !aceita(i.aviso, || elevado(i.pid)) {
            return;
        }
        if !matches!(g, Gesto::Chegou | Gesto::Andou | Gesto::Saiu | Gesto::BalaoAbriu | Gesto::BalaoAcabou) {
            let _ = AllowSetForegroundWindow(i.pid);
        }
        for m in mensagens(g, i.versao, i.dica_do_dono()) {
            let (w, l) = embrulhar(m, i.versao, i.uid, onde);
            let _ = PostMessageW(h, i.aviso, WPARAM(w), LPARAM(l));
        }
    }
}

/// A mensagem que o dono pediu pode ir para a janela dele? Ver o começo do arquivo.
fn aceita(aviso: u32, elevado: impl FnOnce() -> bool) -> bool {
    aviso >= WM_USER || !elevado()
}

unsafe fn elevado(pid: u32) -> bool {
    use windows::Win32::Security::*;
    use windows::Win32::System::Threading::*;
    let mut e = TOKEN_ELEVATION { TokenIsElevated: 1 };
    // O que não se deixa perguntar conta como elevado.
    if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
        let mut t = HANDLE::default();
        if OpenProcessToken(p, TOKEN_QUERY, &mut t).is_ok() {
            let mut n = 0;
            let _ = GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as *mut _), std::mem::size_of_val(&e) as u32, &mut n);
            let _ = CloseHandle(t);
        }
        let _ = CloseHandle(p);
    }
    e.TokenIsElevated != 0
}

/// O processo da janela; 0, ela não existe.
unsafe fn dono(h: HWND) -> u32 {
    let mut pid = 0;
    if !h.0.is_null() {
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    pid
}

/* ---------------- a janela, na thread dela ---------------- */

thread_local! {
    static EXPLORER: Cell<HWND> = Cell::default();
    /// Outro programa que faz o mesmo que este.
    static VIZINHO: Cell<HWND> = Cell::default();
    /// Quem pode passar à frente: os processos vigiados e o gancho de cada um.
    static VIGIADOS: RefCell<Vec<(u32, HWINEVENTHOOK)>> = const { RefCell::new(Vec::new()) };
    /// O que está sendo repassado agora: o mesmo chegando de novo deu a volta.
    static NO_CAMINHO: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
    static AVISOU: Cell<Option<Instant>> = const { Cell::new(None) };
    static ARMADO: Cell<bool> = const { Cell::new(false) };
}

fn barra_nova() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

unsafe fn rodar() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
    // Quem chama está parado esperando: a resposta passa na frente do desenho.
    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    match montar() {
        Ok(h) => {
            // Antes de se dizer pronta: quem a achasse sem os botões do Explorer não acharia os dele.
            procurar(h);
            JANELA.store(h.0 as usize, Ordering::Release);
            subir(h);
            // As duas ordens de desligar podem ter vindo antes de haver janela.
            if LIGADA.load(Ordering::Acquire) {
                chamar_os_de_antes();
            } else {
                let _ = PostMessageW(h, SAIR, WPARAM(0), LPARAM(0));
            }
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                DispatchMessageW(&m);
            }
        }
        Err(e) => eprintln!("bandeja: a janela não nasceu ({e})"),
    }
    JANELA.store(0, Ordering::Release);
    VIGIADOS.with(|v| v.borrow_mut().drain(..).for_each(|(_, g)| { let _ = UnhookWinEvent(g); }));
    com(|e| {
        e.lista.esvaziar();
        (e.lugares, e.baloes) = Default::default();
    });
    crate::barra_console::chegou_icone();
}

unsafe fn montar() -> windows::core::Result<HWND> {
    let instancia = GetModuleHandleW(None)?;
    // A segunda vez falha, e não faz falta.
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: CLASSE, ..Default::default() });
    let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASSE, None, WS_POPUP, 0, 0, 0, 0, None, None, instancia, None)?;
    if let Err(e) = SetPropW(h, MARCA, HANDLE(1 as _)) {
        let _ = DestroyWindow(h);
        return Err(e);
    }
    // De um programa comum para um elevado, só passa o que se diz aqui.
    for m in [WM_COPYDATA, WM_COMMAND, WM_HOTKEY, barra_nova()].into_iter().chain(WM_USER..WM_USER + 0x400) {
        let _ = ChangeWindowMessageFilterEx(h, m, MSGFLT_ALLOW, None);
    }
    Ok(h)
}

/// Volta para cima de todas da classe, e olha de novo quem são as outras.
unsafe fn subir(h: HWND) {
    let _ = SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOSENDCHANGING);
    procurar(h);
    // Quem mede a barra do Windows por esta janela tem de achar a medida dela, e a lista de botões.
    let e = EXPLORER.get();
    let mut r = RECT::default();
    if !e.0.is_null() && GetWindowRect(e, &mut r).is_ok() {
        let mut minha = RECT::default();
        let _ = GetWindowRect(h, &mut minha);
        if r != minha {
            let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSENDCHANGING);
        }
    }
    let botoes = if e.0.is_null() { HANDLE::default() } else { GetPropW(e, LISTA_DE_BOTOES) };
    if botoes.0.is_null() {
        let _ = RemovePropW(h, LISTA_DE_BOTOES);
    } else {
        let _ = SetPropW(h, LISTA_DE_BOTOES, botoes);
    }
}

/// A do Explorer é a do processo que tem a área de trabalho ou, sem ela, a do programa dele.
unsafe fn do_explorer(h: HWND, casca: u32) -> bool {
    if cfg!(test) {
        return !GetPropW(h, w!("Explorer.DeMentira")).0.is_null();
    }
    let pid = dono(h);
    if casca != 0 { pid == casca } else { crate::aviso::exe_de(pid) == "explorer.exe" }
}

unsafe fn procurar(minha: HWND) {
    let casca = dono(GetShellWindow());
    let (mut explorer, mut vizinho) = (HWND::default(), HWND::default());
    let mut antes = HWND::default();
    for _ in 0..32 {
        let Ok(h) = FindWindowExW(None, antes, CLASSE, None) else { break };
        if h.0.is_null() {
            break;
        }
        antes = h;
        if h == minha || nossa(h) {
            continue;
        }
        if do_explorer(h, casca) {
            if explorer.0.is_null() { explorer = h }
        } else if vizinho.0.is_null() {
            vizinho = h;
        }
    }
    EXPLORER.set(explorer);
    VIZINHO.set(vizinho);
    let pids: Vec<u32> = [explorer, vizinho].into_iter().map(|h| unsafe { dono(h) }).filter(|p| *p != 0).collect();
    VIGIADOS.with(|v| {
        let mut v = v.borrow_mut();
        v.retain(|(p, g)| {
            let fica = pids.contains(p);
            if !fica {
                let _ = unsafe { UnhookWinEvent(*g) };
            }
            fica
        });
        for p in pids {
            if !v.iter().any(|(q, _)| *q == p) {
                let g = unsafe { SetWinEventHook(EVENT_OBJECT_REORDER, EVENT_OBJECT_REORDER, None, Some(mudou_a_ordem), p, 0, WINEVENT_OUTOFCONTEXT) };
                if !g.is_invalid() {
                    v.push((p, g));
                }
            }
        }
    });
}

unsafe extern "system" fn mudou_a_ordem(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    let h = JANELA.load(Ordering::Acquire);
    if h != 0 && FindWindowW(CLASSE, None).unwrap_or_default().0 as usize != h {
        subir(HWND(h as *mut _));
    }
}

/// Para quem vai o que chegou.
unsafe fn explorer(minha: HWND) -> Option<HWND> {
    let mut e = EXPLORER.get();
    if e.0.is_null() || !IsWindow(e).as_bool() {
        procurar(minha);
        e = EXPLORER.get();
    }
    (!e.0.is_null()).then_some(e)
}

unsafe fn mandar(para: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<isize> {
    let mut r = 0usize;
    (SendMessageTimeoutW(para, m, w, l, SMTO_ABORTIFHUNG, ESPERA, Some(&mut r)).0 != 0).then_some(r as isize)
}

unsafe fn repassar(para: HWND, w: WPARAM, qual: usize, b: &[u8]) -> Option<isize> {
    let c = COPYDATASTRUCT { dwData: qual, cbData: b.len() as u32, lpData: if b.is_empty() { std::ptr::null_mut() } else { b.as_ptr() as *mut _ } };
    mandar(para, WM_COPYDATA, w, LPARAM(&c as *const _ as isize))
}

unsafe fn chegou(h: HWND, w: WPARAM, l: LPARAM) -> isize {
    let Some(c) = (l.0 as *const COPYDATASTRUCT).as_ref() else { return 0 };
    let n = c.cbData as usize;
    if n > MAIOR || (n > 0 && c.lpData.is_null()) {
        return 0;
    }
    // Uma cópia: durante o repasse esta thread atende outros pedidos.
    let b = if n == 0 { Vec::new() } else { std::slice::from_raw_parts(c.lpData as *const u8, n).to_vec() };
    match c.dwData {
        0 => faixa_da_tela(h, w, b),
        1 => icone(h, w, b),
        3 => onde_esta(h, w, b),
        outro => explorer(h).and_then(|e| repassar(e, w, outro, &b)).unwrap_or(0),
    }
}

unsafe fn icone(h: HWND, w: WPARAM, b: Vec<u8>) -> isize {
    if NO_CAMINHO.with(|c| c.borrow().contains(&b)) {
        return explorer(h).and_then(|e| repassar(e, w, 1, &b)).unwrap_or(0);
    }
    let pedido = ler(&b);
    // Antes de responder: depois disso o programa pode destruir o ícone.
    let imagem = pedido.as_ref().filter(|p| p.fazer <= MUDAR && p.marcas & COM_ICONE != 0).and_then(|p| ler_icone(p.icone));
    let vizinho = Some(VIZINHO.get()).filter(|v| IsWindow(*v).as_bool());
    let mut vai = b;
    if BALOES_AQUI.load(Ordering::Acquire) && pedido.as_ref().is_some_and(Pedido::tem_balao) {
        sem_balao(&mut vai);
    }
    NO_CAMINHO.with(|c| c.borrow_mut().push(vai.clone()));
    let mut resposta = vizinho.and_then(|v| repassar(v, w, 1, &vai));
    if resposta.is_none() {
        resposta = explorer(h).and_then(|e| repassar(e, w, 1, &vai));
    }
    NO_CAMINHO.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(i) = c.iter().rposition(|x| *x == vai) {
            c.swap_remove(i);
        }
    });
    let Some(p) = pedido else { return resposta.unwrap_or(0) };
    let pid = dono(HWND(p.janela as *mut _));
    let (aceito, mudou, avisou) = com(|e| {
        /* O EXPLORER RECUSOU. "Juntar" de quem ele já tinha é o programa que estava aberto antes do
         * Matrix se apresentando de novo, e aqui vale; o resto que ninguém conhece, não. */
        if resposta == Some(0) && !e.lista.conhece(&p) && (p.fazer != JUNTAR || p.guid() != 0) {
            return (false, false, false);
        }
        let f = e.lista.aplicar(&p, pid, imagem);
        let avisou = f.balao.is_some() || f.calou.is_some();
        // Ninguém os mostrando, não se guarda o texto de ninguém.
        if BALOES_AQUI.load(Ordering::Acquire) && e.baloes.len() < 50 {
            e.baloes.extend(f.calou.map(Aviso::Calou));
            if let Some(balao) = f.balao {
                let de = e.lista.pegar(balao.icone);
                let (imagem, de) = (de.and_then(|i| i.imagem.clone()), de.map(|i| i.dica.clone()).unwrap_or_default());
                e.baloes.push(Aviso::Chegou { balao, imagem, de });
            }
        }
        (f.aceito, f.mudou, avisou)
    });
    if mudou {
        avisar(h);
    }
    if avisou && BALOES_AQUI.load(Ordering::Acquire) {
        crate::wake::notify();
    }
    resposta.unwrap_or(aceito as isize)
}

/// A barra se repinta: já, ou assim que passar o intervalo.
unsafe fn avisar(h: HWND) {
    let passou = AVISOU.get().map_or(ENTRE_AVISOS, |t| t.elapsed());
    if passou >= ENTRE_AVISOS {
        AVISOU.set(Some(Instant::now()));
        crate::barra_console::chegou_icone();
        #[cfg(test)]
        tests::MUDANCAS.fetch_add(1, Ordering::AcqRel);
    } else if !ARMADO.replace(true) {
        SetTimer(h, RELOGIO_DO_AVISO, (ENTRE_AVISOS - passou).as_millis() as u32 + 1, None);
    }
}

unsafe fn onde_esta(h: HWND, w: WPARAM, b: Vec<u8>) -> isize {
    let daqui = ler_onde(&b).and_then(|o| com(|e| {
        let id = e.lista.quem(&o)?;
        let r = e.lugares.iter().find(|l| l.0 == id)?.1;
        match o.o_que {
            1 => Some((r.left, r.top)),
            2 => Some((r.right - r.left, r.bottom - r.top)),
            _ => None,
        }
    }));
    match daqui {
        Some((a, b)) => (a & 0xffff | (b & 0xffff) << 16) as u32 as i32 as isize,
        None => explorer(h).and_then(|e| repassar(e, w, 3, &b)).unwrap_or(0),
    }
}

/// O tamanho do pedido de reserva de faixa e onde nele estão a alça do bloco e o dono dela.
const PEDIDO_DE_FAIXA: usize = 64;
const ALCA_DO_BLOCO: usize = 48;
const DONO_DO_BLOCO: usize = 56;
const BLOCO: usize = 40;

/// A alça vem em OITO bytes. De outro programa é um número pequeno; quando quem pede é o próprio Matrix
/// (`encaixe`), o Windows não divide memória nenhuma e ela é o ENDEREÇO do bloco. Lida pela metade, derrubava
/// o programa inteiro (5 quedas em 29/12/2026, em `SHLockShared`).
fn alca_do_bloco(b: &[u8]) -> HANDLE {
    HANDLE(b.get(ALCA_DO_BLOCO..ALCA_DO_BLOCO + 8).map_or(0, |x| u64::from_le_bytes(x.try_into().unwrap())) as usize as *mut _)
}

/// A RESERVA DE FAIXA (`SHAppBarMessage`) traz um bloco de memória feito para o dono DESTA janela, e a
/// resposta volta nele. O Explorer não o abre: ele recebe outro, feito para ele, e o que escrever volta
/// para o do programa.
unsafe fn faixa_da_tela(h: HWND, w: WPARAM, mut b: Vec<u8>) -> isize {
    use windows::Win32::UI::Shell::{SHAllocShared, SHFreeShared, SHLockShared, SHUnlockShared};
    let Some(e) = explorer(h) else { return 0 };
    let meu = std::process::id();
    let u32_em = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    if b.len() != PEDIDO_DE_FAIXA || alca_do_bloco(&b).is_invalid() || u32_em(&b, DONO_DO_BLOCO) != meu {
        return repassar(e, w, 0, &b).unwrap_or(0);
    }
    let alca = alca_do_bloco(&b);
    // Um endereço, e não um número de alça: o pedido é do próprio Matrix. Endereço que não se lê, não se abre.
    if alca.0 as usize > u32::MAX as usize && !cabe(alca.0, BLOCO) {
        return 0;
    }
    let bloco = SHLockShared(alca, meu);
    if bloco.is_null() {
        return 0;
    }
    let pid = dono(e);
    let mut r = 0;
    if cabe(bloco, BLOCO) {
        let dele = SHAllocShared(Some(bloco), BLOCO as u32, pid);
        if !dele.is_invalid() {
            b[ALCA_DO_BLOCO..ALCA_DO_BLOCO + 8].copy_from_slice(&(dele.0 as usize as u64).to_le_bytes());
            b[DONO_DO_BLOCO..DONO_DO_BLOCO + 4].copy_from_slice(&pid.to_le_bytes());
            if let Some(v) = repassar(e, w, 0, &b) {
                r = v;
                let volta = SHLockShared(dele, pid);
                if !volta.is_null() {
                    std::ptr::copy_nonoverlapping(volta as *const u8, bloco as *mut u8, BLOCO);
                    let _ = SHUnlockShared(volta);
                }
            }
            let _ = SHFreeShared(dele, pid);
        }
    }
    let _ = SHUnlockShared(bloco);
    r
}

/// Há `n` bytes que se leem e escrevem a partir daqui? A alça veio de fora.
unsafe fn cabe(p: *const std::ffi::c_void, n: usize) -> bool {
    use windows::Win32::System::Memory::*;
    let mut m = MEMORY_BASIC_INFORMATION::default();
    VirtualQuery(Some(p), &mut m, std::mem::size_of_val(&m)) != 0
        && m.State == MEM_COMMIT
        && m.Protect == PAGE_READWRITE
        && m.BaseAddress as usize + m.RegionSize - p as usize >= n
}

/// Pede aos programas já abertos que se apresentem de novo, como quando o Explorer renasce. O Explorer
/// e o vizinho ficam de fora: eles não perderam nada.
unsafe fn chamar_os_de_antes() {
    unsafe extern "system" fn uma(h: HWND, l: LPARAM) -> BOOL {
        let fora = &*(l.0 as *const [u32; 3]);
        if !fora.contains(&dono(h)) {
            let _ = PostMessageW(h, barra_nova(), WPARAM(0), LPARAM(0));
        }
        BOOL(1)
    }
    let fora = [std::process::id(), dono(EXPLORER.get()), dono(VIZINHO.get())];
    let _ = EnumWindows(Some(uma), LPARAM(&fora as *const _ as isize));
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        // Um defeito aqui não pode levar o Matrix junto.
        WM_COPYDATA => LRESULT(std::panic::catch_unwind(|| chegou(h, w, l)).unwrap_or(0)),
        WM_TIMER => {
            let _ = KillTimer(h, w.0);
            match w.0 {
                RELOGIO_DO_AVISO => {
                    ARMADO.set(false);
                    avisar(h);
                }
                RELOGIO_DOS_DE_ANTES => chamar_os_de_antes(),
                _ => {}
            }
            LRESULT(0)
        }
        SUBIR if !InSendMessage().as_bool() => {
            subir(h);
            LRESULT(0)
        }
        SAIR if !InSendMessage().as_bool() => {
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        WM_DESTROY => {
            for p in [MARCA, LISTA_DE_BOTOES] {
                let _ = RemovePropW(h, p);
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        // O Explorer renasceu, por cima: quem se apresentou a ele antes de esta janela voltar é chamado.
        _ if m == barra_nova() => {
            subir(h);
            SetTimer(h, RELOGIO_DOS_DE_ANTES, 3000, None);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            subir(h);
            DefWindowProcW(h, m, w, l)
        }
        // Os comandos que os programas mandam à barra do Windows.
        WM_COMMAND | WM_HOTKEY | WM_USER..=0x7fff => {
            let Some(e) = explorer(h) else { return LRESULT(0) };
            if InSendMessage().as_bool() {
                return LRESULT(mandar(e, m, w, l).unwrap_or(0));
            }
            let _ = PostMessageW(e, m, w, l);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::mpsc::{channel, Receiver};
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    use windows::Win32::System::StationsAndDesktops::*;
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::Shell::*;

    pub static MUDANCAS: AtomicU32 = AtomicU32::new(0);
    const PAPEL: &str = "MATRIX_TESTE_BANDEJA";
    const AREA: &str = "matrix-teste-bandeja";

    fn relogio() -> i64 {
        let mut t = 0;
        unsafe { QueryPerformanceCounter(&mut t).unwrap() };
        t
    }
    fn ms(ticks: i64) -> f64 {
        let mut f = 0;
        unsafe { QueryPerformanceFrequency(&mut f).unwrap() };
        ticks as f64 * 1000. / f as f64
    }
    fn espera(o_que: &str, f: impl Fn() -> bool) {
        let ate = Instant::now() + Duration::from_secs(10);
        while !f() {
            assert!(Instant::now() < ate, "não aconteceu: {o_que}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn resumo(mut v: Vec<f64>) -> String {
        v.sort_by(f64::total_cmp);
        format!("mediana {:.3} ms, p99 {:.3} ms, pior {:.3} ms", v[v.len() / 2], v[v.len() * 99 / 100], v[v.len() - 1])
    }

    #[test]
    fn quem_e_elevado_so_recebe_na_faixa_dele() {
        assert!(aceita(0x8001, || true) && aceita(WM_USER, || true));
        assert!(!aceita(WM_COMMAND, || true) && !aceita(WM_CLOSE, || true));
        assert!(aceita(0x200, || false));
        assert!(unsafe { elevado(0) }, "na dúvida, sim");
    }

    #[test]
    fn um_teste_nunca_entra_na_area_da_pessoa() {
        if crate::area_da_pessoa::desta_thread().is_none_or(|a| a.eq_ignore_ascii_case("Default")) {
            ligar(true, false);
            assert!(!LIGADA.load(Ordering::Acquire) && JANELA.load(Ordering::Acquire) == 0);
        }
    }

    /* ---- os papéis, cada um num processo ---- */

    static RECEBIDOS: AtomicU32 = AtomicU32::new(0);
    static COMANDOS: AtomicU32 = AtomicU32::new(0);
    static COM_BALAO: AtomicU32 = AtomicU32::new(0);
    static TEM: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

    /// Um Explorer de mentira: guarda quem tem ícone e recusa o que ele recusaria.
    unsafe extern "system" fn explorer_de_mentira(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match m {
            WM_COPYDATA => {
                let c = &*(l.0 as *const COPYDATASTRUCT);
                if c.cbData < 40 { return LRESULT(0) }
                let b = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize);
                LRESULT(match c.dwData {
                    1 if ler(b).is_some() => {
                        RECEBIDOS.fetch_add(1, Ordering::AcqRel);
                        let p = ler(b).unwrap();
                        COM_BALAO.fetch_add(p.tem_balao() as u32, Ordering::AcqRel);
                        let mut t = TEM.lock().unwrap();
                        let em = t.iter().position(|x| *x == (p.janela, p.uid));
                        match (p.fazer, em) {
                            (JUNTAR, None) => { t.push((p.janela, p.uid)); 1 }
                            (JUNTAR, Some(_)) | (_, None) => 0,
                            (TIRAR, Some(i)) => { t.remove(i); 1 }
                            _ => 1,
                        }
                    }
                    3 => if b[4] == 1 { 200 << 16 | 100 } else { 24 << 16 | 16 },
                    0 if b.len() == PEDIDO_DE_FAIXA && b[0] != 0xff => {
                        let v = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
                        assert_eq!(v(DONO_DO_BLOCO), std::process::id(), "o bloco não é para mim");
                        let p = SHLockShared(alca_do_bloco(b), v(DONO_DO_BLOCO));
                        if p.is_null() { return LRESULT(0) }
                        [11, 22, 33, 44].iter().enumerate().for_each(|(i, x)| *(p as *mut i32).add(4 + i) = *x);
                        let _ = SHUnlockShared(p);
                        1
                    }
                    _ => 0,
                })
            }
            WM_COMMAND => { COMANDOS.fetch_add(1, Ordering::AcqRel); LRESULT(0) }
            WM_APP => LRESULT(match w.0 { 0 => RECEBIDOS.load(Ordering::Acquire) as isize, 1 => TEM.lock().unwrap().len() as isize, 2 => COMANDOS.load(Ordering::Acquire) as isize, _ => COM_BALAO.load(Ordering::Acquire) as isize }),
            _ => DefWindowProcW(h, m, w, l),
        }
    }

    /// Outro programa que faz o mesmo: sobe a cada 300 ms e repassa. `volta`: repassa à primeira janela
    /// que não é a dele, a nossa inclusive.
    unsafe extern "system" fn vizinho_de_mentira(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        static VISTOS: AtomicU32 = AtomicU32::new(0);
        match m {
            WM_TIMER => {
                if FindWindowW(CLASSE, None).unwrap_or_default() != h {
                    let _ = SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
                LRESULT(0)
            }
            WM_COPYDATA => {
                VISTOS.fetch_add(1, Ordering::AcqRel);
                let volta = std::env::var(PAPEL).is_ok_and(|p| p == "volta");
                let mut antes = HWND::default();
                while let Ok(o) = FindWindowExW(None, antes, CLASSE, None) {
                    if o != h && (volta || !GetPropW(o, w!("Explorer.DeMentira")).0.is_null()) {
                        return LRESULT(mandar(o, m, w, l).unwrap_or(0));
                    }
                    antes = o;
                }
                LRESULT(0)
            }
            WM_APP => LRESULT(VISTOS.load(Ordering::Acquire) as isize),
            _ => DefWindowProcW(h, m, w, l),
        }
    }

    static OUVIU: Mutex<Vec<(usize, isize)>> = Mutex::new(Vec::new());
    unsafe extern "system" fn programa_de_mentira(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        static CHAMADO: AtomicU32 = AtomicU32::new(0);
        if m == barra_nova() {
            CHAMADO.fetch_add(1, Ordering::AcqRel);
        }
        match m {
            0x8001 => { OUVIU.lock().unwrap().push((w.0, l.0)); LRESULT(0) }
            0x8002 => LRESULT(CHAMADO.load(Ordering::Acquire) as isize),
            _ => DefWindowProcW(h, m, w, l),
        }
    }

    fn diga(s: String) {
        let mut o = std::io::stdout();
        let _ = writeln!(o, "@{s}");
        let _ = o.flush();
    }

    #[test]
    #[ignore = "é aberto pelo teste a_bandeja_numa_area_separada"]
    fn papel() {
        let Ok(papel) = std::env::var(PAPEL) else { return };
        assert_ne!(crate::area_da_pessoa::desta_thread().as_deref(), Some("Default"));
        unsafe {
            let (classe, f): (PCWSTR, WNDPROC) = match papel.as_str() {
                "explorer" => (CLASSE, Some(explorer_de_mentira)),
                "vizinho" | "volta" => (CLASSE, Some(vizinho_de_mentira)),
                "programa" => (w!("programa-de-mentira"), Some(programa_de_mentira)),
                "so" => return sozinha(),
                "matrix" => {
                    ligar(true, false);
                    espera("a janela do outro Matrix", || JANELA.load(Ordering::Acquire) != 0);
                    diga(JANELA.load(Ordering::Acquire).to_string());
                    let _ = std::io::stdin().lock().lines().count();
                    std::process::exit(0)
                }
                _ => return na_area(),
            };
            RegisterClassW(&WNDCLASSW { lpfnWndProc: f, lpszClassName: classe, ..Default::default() });
            let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, classe, None, WS_POPUP, 0, 0, 0, 0, None, None, None, None).unwrap();
            if papel == "explorer" {
                SetPropW(h, w!("Explorer.DeMentira"), HANDLE(1 as _)).unwrap();
                SetPropW(h, LISTA_DE_BOTOES, HANDLE(h.0)).unwrap();
                SetWindowPos(h, None, 0, 700, 1000, 40, SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
            }
            if papel == "vizinho" || papel == "volta" {
                SetTimer(h, 9, 300, None);
            }
            let (tx, rx) = channel::<String>();
            std::thread::spawn(move || {
                for l in std::io::stdin().lock().lines().map_while(Result::ok) { if tx.send(l).is_err() { break } }
                // O pai acabou.
                std::process::exit(0);
            });
            diga(format!("{}", h.0 as usize));
            let mut m = MSG::default();
            loop {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&m); }
                match rx.try_recv() { Ok(l) => diga(pedido(h, &l)), Err(_) => { MsgWaitForMultipleObjects(None, false, 1, QS_ALLINPUT); } }
            }
        }
    }

    /// O que o programa de mentira faz, com a API de verdade.
    unsafe fn pedido(h: HWND, linha: &str) -> String {
        let p: Vec<&str> = linha.split(' ').collect();
        let uid = p.get(1).and_then(|v| v.parse().ok()).unwrap_or(1);
        let mut d = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: uid, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP, uCallbackMessage: 0x8001, ..Default::default() };
        d.hIcon = LoadIconW(None, if p.get(2) == Some(&"outro") { IDI_ERROR } else { IDI_WARNING }).unwrap();
        let dica = |d: &mut NOTIFYICONDATAW, s: &str| s.encode_utf16().take(127).enumerate().for_each(|(i, c)| d.szTip[i] = c);
        dica(&mut d, p.get(2).unwrap_or(&""));
        match p[0] {
            "juntar" => Shell_NotifyIconW(NIM_ADD, &d).as_bool().to_string(),
            "mudar" => Shell_NotifyIconW(NIM_MODIFY, &d).as_bool().to_string(),
            "tirar" => Shell_NotifyIconW(NIM_DELETE, &d).as_bool().to_string(),
            "versao" => { d.Anonymous.uVersion = 4; Shell_NotifyIconW(NIM_SETVERSION, &d).as_bool().to_string() }
            "balao" => { d.uFlags = NIF_INFO; d.szInfo[0] = 66; d.szInfoTitle[0] = 67; Shell_NotifyIconW(NIM_MODIFY, &d).as_bool().to_string() }
            "onde" => format!("{:?}", Shell_NotifyIconGetRect(&NOTIFYICONIDENTIFIER { cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: h, uID: uid, ..Default::default() }).map(|r| (r.left, r.top, r.right, r.bottom)).ok()),
            "faixa" => {
                let mut a = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: h, uEdge: 3, ..Default::default() };
                let r = SHAppBarMessage(ABM_QUERYPOS, &mut a);
                let v = a.rc;
                format!("{r} {} {} {} {}", v.left, v.top, v.right, v.bottom)
            }
            "comando" => PostMessageW(FindWindowW(CLASSE, None).unwrap(), WM_COMMAND, WPARAM(419), LPARAM(0)).is_ok().to_string(),
            "ouviu" => format!("{:?}", std::mem::take(&mut *OUVIU.lock().unwrap())),
            // A hora de sair daqui viaja na dica, e quem recebe mede o caminho todo.
            "hora" => { dica(&mut d, &relogio().to_string()); Shell_NotifyIconW(NIM_MODIFY, &d).as_bool().to_string() }
            "medir" => {
                let v = (0..1000).map(|i| { dica(&mut d, &format!("n{i}")); let t = relogio(); let _ = Shell_NotifyIconW(NIM_MODIFY, &d); ms(relogio() - t) }).collect();
                resumo(v)
            }
            _ => String::new(),
        }
    }

    struct Outro { c: Child, entra: ChildStdin, sai: Receiver<String>, h: HWND }
    impl Outro {
        fn abrir(papel: &str) -> Outro {
            let mut c = Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--nocapture", "--exact", "bandeja::tests::papel"]).env(PAPEL, papel).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            let (tx, sai) = channel();
            let o = c.stdout.take().unwrap();
            std::thread::spawn(move || for l in BufReader::new(o).lines().map_while(Result::ok) {
                if let Some((_, l)) = l.split_once('@') { let _ = tx.send(l.to_string()); }
            });
            let mut o = Outro { entra: c.stdin.take().unwrap(), c, sai, h: HWND::default() };
            o.h = HWND(o.ouvir().parse::<usize>().unwrap() as *mut _);
            o
        }
        fn ouvir(&self) -> String { self.sai.recv_timeout(Duration::from_secs(20)).expect("o outro processo calou") }
        fn peca(&mut self, s: &str) -> String { writeln!(self.entra, "{s}").unwrap(); self.ouvir() }
        fn diz(&self, m: u32, w: usize) -> isize { unsafe { SendMessageW(self.h, m, WPARAM(w), LPARAM(0)).0 } }
    }
    impl Drop for Outro { fn drop(&mut self) { let _ = self.c.kill(); let _ = self.c.wait(); } }

    /// Tudo de uma vez, noutra área que ninguém vê: um Explorer, um vizinho e um programa de mentira,
    /// cada um no seu processo, com a API de verdade do Windows. O Explorer do PC não é tocado.
    #[test]
    fn a_bandeja_numa_area_separada() {
        unsafe {
            let area = CreateDesktopW(&HSTRING::from(AREA), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None).expect("área separada");
            let largo = |s: String| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
            let mut onde = largo(format!("WinSta0\\{AREA}"));
            let mut nome = [0u16; 64];
            // Pelo ssh a estação é outra: a área é dela.
            if GetUserObjectInformationW(HANDLE(GetProcessWindowStation().unwrap().0), UOI_NAME, Some(nome.as_mut_ptr() as *mut _), 128, None).is_ok() {
                let n = nome.iter().position(|c| *c == 0).unwrap_or(0);
                onde = largo(format!("{}\\{AREA}", String::from_utf16_lossy(&nome[..n])));
            }
            let mut linha = largo(format!("\"{}\" --ignored --nocapture --exact bandeja::tests::papel", std::env::current_exe().unwrap().display()));
            let sa = windows::Win32::Security::SECURITY_ATTRIBUTES { nLength: 24, bInheritHandle: true.into(), ..Default::default() };
            let saida = std::env::temp_dir().join(format!("matrix-bandeja-{}.txt", std::process::id()));
            let f = windows::Win32::Storage::FileSystem::CreateFileW(&HSTRING::from(saida.as_path()), GENERIC_WRITE.0, windows::Win32::Storage::FileSystem::FILE_SHARE_READ, Some(&sa), windows::Win32::Storage::FileSystem::CREATE_ALWAYS, Default::default(), None).unwrap();
            let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(onde.as_mut_ptr()), dwFlags: STARTF_USESTDHANDLES, hStdOutput: f, hStdError: f, ..Default::default() };
            let mut pi = PROCESS_INFORMATION::default();
            let ambiente: Vec<u16> = std::env::vars().filter(|(k, _)| k != PAPEL).chain([(PAPEL.to_string(), "area".to_string())]).flat_map(|(k, v)| format!("{k}={v}\0").encode_utf16().collect::<Vec<_>>()).chain(Some(0)).collect();
            CreateProcessW(None, PWSTR(linha.as_mut_ptr()), None, None, true, CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT, Some(ambiente.as_ptr() as *const _), None, &si, &mut pi).expect("a área");
            let acabou = WaitForSingleObject(pi.hProcess, 60_000);
            let mut codigo = 99;
            let _ = GetExitCodeProcess(pi.hProcess, &mut codigo);
            let _ = TerminateProcess(pi.hProcess, 9);
            for h in [pi.hProcess, pi.hThread, f] { let _ = CloseHandle(h); }
            let _ = CloseDesktop(area);
            let texto = std::fs::read_to_string(&saida).unwrap_or_default();
            let _ = std::fs::remove_file(&saida);
            println!("{texto}");
            assert!(acabou == WAIT_OBJECT_0 && codigo == 0, "a prova na área separada falhou ({codigo})");
        }
    }

    /// Só o Explorer de mentira e a bandeja, por uns segundos: para um programa de fora (32 bits, sem
    /// administrador) falar com eles.
    unsafe fn sozinha() {
        let explorer = Outro::abrir("explorer");
        ligar(true, false);
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(50));
            ligar(true, false);
            icones().iter().for_each(|i| println!("{} v{} {:?} imagem={}", i.uid, i.versao, i.dica, i.imagem.is_some()));
        }
        println!("o Explorer recebeu {}", explorer.diz(WM_APP, 0));
    }

    unsafe fn na_area() {
        let mut explorer = Outro::abrir("explorer");
        let mut prog = Outro::abrir("programa");
        let primeira = || FindWindowW(CLASSE, None).unwrap_or_default();
        assert_eq!(primeira(), explorer.h);
        assert_eq!(prog.peca("juntar 1 antes"), "true", "aberto antes do Matrix");
        println!("sem a bandeja do Matrix: {}", prog.peca("medir 1"));

        ligar(true, false);
        espera("a nossa janela por cima", || primeira().0 as usize == JANELA.load(Ordering::Acquire) && nossa(primeira()));
        let minha = primeira();
        // Ela sobe e só depois recebe a lista: é outra thread.
        espera("os botões da barra continuarem do Explorer", || GetPropW(minha, LISTA_DE_BOTOES).0 == explorer.h.0);
        let (mut a, mut b) = (RECT::default(), RECT::default());
        let _ = (GetWindowRect(minha, &mut a), GetWindowRect(explorer.h, &mut b));
        assert_eq!(a, b, "a medida da barra é a dele");
        espera("quem já estava aberto ser chamado", || prog.diz(0x8002, 0) == 1);
        assert_eq!(explorer.diz(WM_APP, 2), 0);

        // Quem já estava aberto se apresenta: o Explorer recusa (já o tem), e aqui ele entra.
        assert_eq!(prog.peca("juntar 1 Um"), "false");
        espera("o ícone de antes", || icones().len() == 1);
        assert_eq!(prog.peca("juntar 2 Dois"), "true");
        let v = icones();
        assert_eq!((v.len(), v[1].dica.as_str(), v[1].aviso), (2, "Dois", 0x8001));
        assert!(v[1].imagem.as_ref().is_some_and(|i| i.w >= 16 && i.bgra.iter().any(|x| *x != 0)));
        assert_eq!(explorer.diz(WM_APP, 1), 2, "o Explorer também o tem");
        assert_eq!(prog.peca("mudar 9 x"), "false", "ninguém o conhece");
        assert_eq!(icones().len(), 2);
        let antes = icones()[1].imagem.clone().unwrap();
        prog.peca("mudar 2 outro");
        assert!(*icones()[1].imagem.clone().unwrap() != *antes, "o desenho novo");

        // O clique, na versão velha e na nova.
        let id = icones()[1].id;
        gesto(id, Gesto::Subiu(Botao::Direito), (30, 40));
        assert_eq!(prog.peca("ouviu"), "[(2, 517)]");
        assert_eq!(prog.peca("versao 2"), "true");
        gesto(id, Gesto::Subiu(Botao::Direito), (30, 40));
        assert_eq!(prog.peca("ouviu"), format!("[({p}, {}), ({p}, {})]", 2 << 16 | 0x205, 2 << 16 | 0x7b, p = 40 << 16 | 30));

        // Onde ele está: o Explorer responde enquanto a nossa barra não o mostra.
        assert_eq!(prog.peca("onde 2"), "Some((100, 200, 116, 224))");
        lugares(vec![(id, RECT { left: -50, top: 7, right: -20, bottom: 47 })]);
        assert_eq!(prog.peca("onde 2"), "Some((-50, 7, -20, 47))");
        lugares(Vec::new());

        assert_eq!(prog.peca("faixa"), "1 11 22 33 44", "a reserva de faixa vai ao Explorer e volta");
        // E a que sai daqui mesmo, como a de `encaixe`: a alça é um endereço, e lida pela metade derrubava tudo.
        for _ in 0..200 {
            assert_eq!(unsafe { pedido(HWND::default(), "faixa") }, "1 11 22 33 44", "a reserva de faixa do próprio Matrix");
        }
        assert_eq!(prog.peca("comando"), "true");
        espera("o comando chegar ao Explorer", || explorer.diz(WM_APP, 2) == 1);

        // O balão: sem ninguém o mostrando aqui, o Explorer o recebe inteiro.
        prog.peca("balao 2");
        assert!(avisos().is_empty() && explorer.diz(WM_APP, 3) == 1);
        ligar(true, true);
        prog.peca("balao 2");
        assert!(matches!(&avisos()[..], [Aviso::Chegou { balao, .. }] if balao.texto == "B" && balao.titulo == "C"));
        assert_eq!(explorer.diz(WM_APP, 3), 1, "e aqui, não sai em dobro");
        ligar(true, false);

        // Lixo de outro processo não derruba nada.
        for n in [0usize, 3, 40, 64, 963, 1484, 70_000] {
            for qual in [0usize, 1, 2, 3, 77] {
                let lixo = vec![0xffu8; n];
                repassar(minha, WPARAM(0), qual, &lixo);
            }
        }
        assert!(IsWindow(minha).as_bool() && icones().len() == 2);

        // Mil mudanças seguidas: o que o programa espera, e quantas vezes a barra se pinta.
        println!("com a bandeja do Matrix: {}", prog.peca("medir 2"));
        let (n, t) = (MUDANCAS.load(Ordering::Acquire), Instant::now());
        prog.peca("medir 2");
        std::thread::sleep(ENTRE_AVISOS * 2);
        let vezes = MUDANCAS.load(Ordering::Acquire) - n;
        println!("mil mudanças em {:?}: a barra foi avisada {vezes} vezes", t.elapsed());
        assert!(vezes >= 1 && vezes as u128 <= t.elapsed().as_millis() / ENTRE_AVISOS.as_millis() + 2);

        // Do pedido até o ícone estar na lista, e a barra avisada.
        let v = (0..100).map(|_| {
            std::thread::sleep(Duration::from_millis(1));
            let n = MUDANCAS.load(Ordering::Acquire);
            passar_o_intervalo();
            prog.peca("hora 2");
            espera("o aviso", || MUDANCAS.load(Ordering::Acquire) != n);
            let saiu: i64 = icones()[1].dica.parse().unwrap();
            ms(relogio() - saiu)
        }).collect();
        println!("do pedido do programa ao aviso na barra (inclui a volta pelo teste): {}", resumo(v));

        // Quarenta ícones a mais: quanto isso ocupa.
        let memoria = || {
            use windows::Win32::System::ProcessStatus::*;
            let mut c = PROCESS_MEMORY_COUNTERS_EX::default();
            let n = std::mem::size_of_val(&c) as u32;
            assert!(K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, n).as_bool());
            c.PrivateUsage as f64 / 1024.
        };
        let antes = memoria();
        (100..140).for_each(|i| assert_eq!(prog.peca(&format!("juntar {i} x")), "true"));
        println!("40 ícones a mais: {:.0} KB", memoria() - antes);
        (100..140).for_each(|i| assert_eq!(prog.peca(&format!("tirar {i}")), "true"));
        assert_eq!(icones().len(), 2);

        // Parada, ela não gasta nada.
        let uso = || { let (mut a, mut b, mut c, mut d) = Default::default(); GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut c, &mut d).unwrap(); let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64; (n(c) + n(d)) as f64 / 10_000. };
        let antes = uso();
        std::thread::sleep(Duration::from_secs(3));
        println!("parada por 3 s: {:.1} ms de processador", uso() - antes);

        // O vizinho sobe a cada 300 ms: a nossa volta, os dois recebem e o Explorer também.
        for papel in ["vizinho", "volta"] {
            let viz = Outro::abrir(papel);
            espera("o vizinho subir", || primeira() == viz.h);
            // Um vizinho novo é notado pela volta do laço; daí em diante, pelo Windows.
            espera("voltar para cima do vizinho", || { ligar(true, false); primeira() == minha });
            let (mut dele, mut fora) = (0, 0);
            let ate = Instant::now() + Duration::from_millis(1600);
            while Instant::now() < ate {
                if primeira() == minha { dele += 1 } else { fora += 1 }
                std::thread::sleep(Duration::from_millis(1));
            }
            println!("{papel}: por cima em {dele} de {} olhadas", dele + fora);
            assert!(fora * 20 < dele, "o vizinho ficou por cima");
            espera("o vizinho ser visto", || primeira() == minha);
            let (r, v) = (explorer.diz(WM_APP, 0), viz.diz(WM_APP, 0));
            assert_eq!(prog.peca(&format!("mudar 2 {papel}")), "true");
            assert_eq!(icones()[1].dica, papel);
            assert_eq!((explorer.diz(WM_APP, 0) - r, viz.diz(WM_APP, 0) - v), (1, 1), "{papel}: cada um uma vez");
            println!("com o {papel}: {}", prog.peca("medir 2"));
        }
        espera("o vizinho sair", || { let _ = prog.h; primeira() == minha });
        assert_eq!(prog.peca("mudar 2 so"), "true", "o vizinho morreu, e o Explorer responde");

        // O Explorer morre e renasce: enquanto isso a lista responde, e depois ele é achado de novo.
        drop(explorer);
        assert_eq!(prog.peca("mudar 2 sozinho"), "true");
        explorer = Outro::abrir("explorer");
        let _ = PostMessageW(minha, barra_nova(), WPARAM(0), LPARAM(0));
        espera("voltar para cima do Explorer novo", || primeira() == minha && GetPropW(minha, LISTA_DE_BOTOES).0 == explorer.h.0);
        assert_eq!(prog.peca("juntar 2 novo"), "true");
        assert_eq!((icones().len(), explorer.diz(WM_APP, 1)), (2, 1));
        espera("quem ficou de fora ser chamado", || prog.diz(0x8002, 0) == 2);

        // O programa sai: um pede, o outro só morre.
        assert_eq!(prog.peca("tirar 1"), "false");
        assert_eq!(icones().len(), 1);
        drop(prog);
        espera("o do programa morto sair", || icones().is_empty());

        // E o Matrix: a janela vai embora, e o Explorer volta a ser o primeiro.
        destruir();
        assert!(primeira() == explorer.h && !nossa(primeira()));

        // E um que morre sem se despedir, no meio de mil pedidos: ninguém trava, e o Explorer segue inteiro.
        let mut prog = Outro::abrir("programa");
        let mut outro = Outro::abrir("matrix");
        espera("o outro Matrix por cima", || primeira() == outro.h);
        assert_eq!(prog.peca("juntar 5 x"), "true");
        writeln!(prog.entra, "medir 5").unwrap();
        std::thread::sleep(Duration::from_millis(25));
        outro.c.kill().unwrap();
        println!("o Matrix morto no meio de mil pedidos: {}", prog.ouvir());
        espera("o Explorer ser o primeiro", || primeira() == explorer.h);
        assert_eq!((prog.peca("mudar 5 y"), prog.peca("juntar 6 z"), prog.peca("tirar 5")), ("true".into(), "true".into(), "true".into()));
        println!("tudo certo");
        std::process::exit(0);
    }

    /// Entre uma medida e outra o intervalo dos avisos já passou.
    fn passar_o_intervalo() {
        std::thread::sleep(ENTRE_AVISOS + Duration::from_millis(5));
    }
}

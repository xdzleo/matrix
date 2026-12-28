//! OS AVISOS DOS OUTROS PROGRAMAS: os balões dos ícones de perto do relógio (`bandeja`) e as notificações
//! do Windows. Quem os mostra é `avisos_vidro` (o cartão) e `central_avisos` (a lista).
//!
//! SÓ NA MEMÓRIA, e só com a opção ligada: o texto é da pessoa. Nada daqui vai para log nem para disco.
//!
//! AS DO WINDOWS vêm do `UserNotificationListener`, que atende um programa sem pacote, menos no aviso de
//! novidade (`NotificationChanged` devolve 0x80070490). Quem diz que há novidade é o registro, onde o
//! Windows anota cada programa que avisou, e uma leitura de tempos em tempos só com elas ligadas. Desligadas
//! nas Configurações do Windows, a thread dorme.
//!
//! QUEM AS LÊ É OUTRO PROCESSO, o próprio Matrix com `ARG`: há relato de versões do Windows 11 em que pedir o
//! texto delas derruba o programa que pede (não deu para repetir aqui, com elas desligadas). Se ele cair, a
//! lista fica como estava; na terceira vez seguida, o Matrix para de tentar. Com elas desligadas, ele nem fica
//! aberto. Os dois conversam por um cano de memória, sem arquivo.
//!
//! O CARTÃO DELAS é o do próprio Windows enquanto o Explorer está de pé: outro nosso sairia em dobro. O dos
//! balões é sempre daqui, porque a bandeja os tira do pedido que segue para o Explorer.
//!
//! COM JOGO ABERTO, ou algo em tela cheia, nada aparece: vai para a lista, e a hora muda de cor.
use crate::bandeja::{self, Aviso};
use crate::bandeja_dados::{Gesto, Imagem};
use crate::barra_console::Acao;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

/// Mais que isto, os mais velhos saem.
const GUARDA: usize = 100;
/// De quanto em quanto se confere, com as notificações do Windows ligadas (a leitura custa uns 2 ms).
const CONFERIR_MS: u32 = 30_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Origem {
    /// De um ícone de perto do relógio.
    Balao(u32),
    /// Do Windows: o número dela e o nome do app na pasta dos apps.
    Windows { id: u32, app: String },
}

#[derive(Clone)]
pub struct DeFora {
    pub id: u64,
    pub origem: Origem,
    pub de: String,
    pub titulo: String,
    pub texto: String,
    /// Os minutos do dia em que chegou.
    pub minuto: u16,
    pub imagem: Option<Arc<Imagem>>,
}

/// Uma notificação lida do Windows.
#[derive(Clone, Default)]
struct Lida {
    id: u32,
    app: String,
    de: String,
    titulo: String,
    texto: String,
    minuto: u16,
}

#[derive(Default)]
struct Caixa {
    /// O mais novo primeiro.
    avisos: Vec<DeFora>,
    novas: usize,
    ultimo: u64,
    /// Já houve uma leitura: as que estavam lá antes não são novidade.
    leu: bool,
    /// Dispensadas aqui e ainda não tiradas pelo Windows.
    tirando: HashSet<u32>,
}

impl Caixa {
    fn por(&mut self, mut a: DeFora) -> DeFora {
        self.ultimo += 1;
        a.id = self.ultimo;
        self.avisos.insert(0, a.clone());
        self.avisos.truncate(GUARDA);
        self.novas = (self.novas + 1).min(self.avisos.len());
        a
    }

    /// O que está na central do Windows agora. Devolve as que não estavam.
    fn lidas(&mut self, v: Vec<Lida>) -> Vec<DeFora> {
        let ha: HashSet<u32> = v.iter().map(|l| l.id).collect();
        self.tirando.retain(|i| ha.contains(i));
        self.avisos.retain(|a| !matches!(a.origem, Origem::Windows { id, .. } if !ha.contains(&id)));
        let primeira = !std::mem::replace(&mut self.leu, true);
        let antes = self.novas;
        let mut chegaram = Vec::new();
        // O Windows as dá da mais nova para a mais velha.
        for l in v.into_iter().rev() {
            if self.tirando.contains(&l.id) || self.avisos.iter().any(|a| matches!(a.origem, Origem::Windows { id, .. } if id == l.id)) {
                continue;
            }
            let a = DeFora { id: 0, origem: Origem::Windows { id: l.id, app: l.app }, de: l.de, titulo: l.titulo, texto: l.texto, minuto: l.minuto, imagem: None };
            chegaram.push(self.por(a));
        }
        if primeira {
            self.novas = antes;
            chegaram.clear();
        }
        self.novas = self.novas.min(self.avisos.len());
        chegaram
    }

    fn tirar(&mut self, id: u64) -> Option<DeFora> {
        let i = self.avisos.iter().position(|a| a.id == id)?;
        let a = self.avisos.remove(i);
        if let Origem::Windows { id, .. } = a.origem {
            self.tirando.insert(id);
        }
        self.novas = self.novas.min(self.avisos.len());
        Some(a)
    }
}

/// O texto de um aviso num tamanho que cabe, numa linha só. Vem de outro programa.
fn aparar(s: &str, maximo: usize) -> String {
    let mut r = String::new();
    for p in s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|p| !p.is_empty()) {
        if !r.is_empty() {
            r.push(' ');
        }
        r.push_str(p);
        if r.chars().count() >= maximo {
            return r.chars().take(maximo).collect();
        }
    }
    r
}

/* ---------------- a thread que lê as do Windows ---------------- */

/// O que se sabe das notificações do Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Estado {
    Lendo,
    Ligadas,
    /// Nas Configurações do Windows, pela pessoa ou por quem cuida do PC.
    Desligadas,
    /// O Windows não deixa este programa ler.
    SemPermissao,
    NaoDeu,
}

static ESTADO: AtomicU8 = AtomicU8::new(0);
static LIGADAS: AtomicBool = AtomicBool::new(false);
static ACORDA: AtomicUsize = AtomicUsize::new(0);
static LIDAS: Mutex<Option<Vec<Lida>>> = Mutex::new(None);
/// Quem lê, para se poder fechá-lo de fora.
static LEITOR: Mutex<Option<Child>> = Mutex::new(None);
static TIRAR: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static THREAD: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);

fn tranca<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn estado() -> Estado {
    estado_de(ESTADO.load(Ordering::Acquire))
}

fn estado_de(n: u8) -> Estado {
    match n {
        1 => Estado::Ligadas,
        2 => Estado::Desligadas,
        3 => Estado::SemPermissao,
        4 => Estado::NaoDeu,
        _ => Estado::Lendo,
    }
}

fn acordar() {
    let e = ACORDA.load(Ordering::Acquire);
    if e != 0 {
        unsafe {
            let _ = SetEvent(HANDLE(e as *mut _));
        }
    }
}

fn agora() -> u16 {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    t.wHour * 60 + t.wMinute
}

fn minuto_de(universal: i64) -> Option<u16> {
    use windows::Win32::System::Time::*;
    let f = FILETIME { dwLowDateTime: universal as u32, dwHighDateTime: (universal >> 32) as u32 };
    unsafe {
        let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
        FileTimeToSystemTime(&f, &mut u).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &u, &mut l).ok()?;
        Some(l.wHour * 60 + l.wMinute)
    }
}

fn ler_uma(n: &windows::UI::Notifications::UserNotification) -> windows::core::Result<Lida> {
    use windows::UI::Notifications::KnownNotificationBindings;
    let app = n.AppInfo();
    let textos: Vec<String> = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?.GetTextElements()?.into_iter().filter_map(|t| Some(t.Text().ok()?.to_string())).collect();
    Ok(Lida {
        id: n.Id()?,
        app: app.as_ref().ok().and_then(|a| a.AppUserModelId().ok()).map(|s| aparar(&s.to_string(), 200)).unwrap_or_default(),
        de: app.ok().and_then(|a| a.DisplayInfo().ok()?.DisplayName().ok()).map(|s| aparar(&s.to_string(), 60)).unwrap_or_default(),
        titulo: aparar(textos.first().map_or("", String::as_str), 120),
        texto: aparar(&textos.get(1..).unwrap_or_default().join(" "), 400),
        minuto: n.CreationTime().ok().and_then(|t| minuto_de(t.UniversalTime)).unwrap_or_else(agora),
    })
}

/// As que estão na central do Windows.
fn ler(tirar: &[u32]) -> (Estado, Vec<Lida>) {
    use windows::UI::Notifications::Management::*;
    use windows::UI::Notifications::*;
    let desligadas = ToastNotificationManager::CreateToastNotifierWithId(&windows::core::HSTRING::from(crate::notificacoes::AUMID))
        .and_then(|n| n.Setting())
        .is_ok_and(|s| matches!(s, NotificationSetting::DisabledForUser | NotificationSetting::DisabledByGroupPolicy));
    let Ok(l) = UserNotificationListener::Current() else { return (Estado::NaoDeu, Vec::new()) };
    if l.GetAccessStatus().is_ok_and(|s| s == UserNotificationListenerAccessStatus::Denied) {
        return (Estado::SemPermissao, Vec::new());
    }
    for id in tirar {
        let _ = l.RemoveNotification(*id);
    }
    match l.GetNotificationsAsync(NotificationKinds::Toast).and_then(|o| o.get()) {
        // Uma que não se deixa ler não leva as outras junto.
        Ok(v) => (if desligadas { Estado::Desligadas } else { Estado::Ligadas }, v.into_iter().filter_map(|n| ler_uma(&n).ok()).collect()),
        Err(_) => (Estado::NaoDeu, Vec::new()),
    }
}

/* ---------------- o processo que lê ---------------- */

pub const ARG: &str = "--ler-avisos";
/// Antes de uma resposta, depois de cada aviso e de cada parte dele. `aparar` tira os três do texto.
const RESPOSTA: char = '\u{2}';
const AVISO: char = '\u{1e}';
const PARTE: char = '\u{1f}';

fn responder(e: Estado, v: &[Lida]) -> String {
    let mut s = format!("{RESPOSTA}{}", e as u8);
    for l in v {
        s.push(AVISO);
        s.push_str(&[&l.id.to_string(), &l.app, &l.de, &l.titulo, &l.texto, &l.minuto.to_string() as &str].join(&PARTE.to_string()));
    }
    s.push('\n');
    s
}

fn entender(linha: &str) -> Option<(Estado, Vec<Lida>)> {
    let mut v = linha.split_once(RESPOSTA)?.1.trim_end().split(AVISO);
    let e = estado_de(v.next()?.parse().ok()?);
    let lidas = v.filter_map(|l| {
        let p: Vec<&str> = l.split(PARTE).collect();
        let [id, app, de, titulo, texto, minuto] = p[..] else { return None };
        Some(Lida { id: id.parse().ok()?, app: app.into(), de: de.into(), titulo: titulo.into(), texto: texto.into(), minuto: minuto.parse().ok()? })
    });
    Some((e, lidas.collect()))
}

/// O papel de quem lê: a cada linha que chega (os números a dispensar), uma resposta. O Matrix fechou, o
/// cano acaba e ele sai.
pub fn processo() {
    use windows::Win32::System::WinRT::*;
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    servir(ler);
}

fn servir(ler: impl Fn(&[u32]) -> (Estado, Vec<Lida>)) {
    for l in std::io::stdin().lock().lines().map_while(Result::ok) {
        let tirar: Vec<u32> = l.split(' ').filter_map(|n| n.parse().ok()).collect();
        let (e, v) = ler(&tirar);
        let mut o = std::io::stdout().lock();
        if o.write_all(responder(e, &v).as_bytes()).and_then(|_| o.flush()).is_err() {
            return;
        }
    }
}

type Canos = (ChildStdin, BufReader<ChildStdout>);

fn abrir_leitor() -> Option<Canos> {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new(std::env::current_exe().ok()?);
    if cfg!(test) {
        c.args(["--ignored", "--nocapture", "--exact", "avisos_de_fora::tests::papel_de_quem_le"]);
    } else {
        c.arg(ARG);
    }
    let mut c = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().ok()?;
    let canos = (c.stdin.take()?, BufReader::new(c.stdout.take()?));
    *tranca(&LEITOR) = Some(c);
    // Desligaram enquanto ele nascia: quem desligou não o viu para fechar.
    if !LIGADAS.load(Ordering::Acquire) {
        fechar_leitor();
    }
    Some(canos)
}

fn fechar_leitor() {
    if let Some(mut c) = tranca(&LEITOR).take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// `None`: quem lê caiu.
fn perguntar(canos: &mut Option<Canos>) -> Option<(Estado, Vec<Lida>)> {
    if canos.is_none() {
        *canos = abrir_leitor();
    }
    let (entra, sai) = canos.as_mut()?;
    let ids: Vec<String> = std::mem::take(&mut *tranca(&TIRAR)).iter().map(u32::to_string).collect();
    writeln!(entra, "{}", ids.join(" ")).ok()?;
    loop {
        let mut l = String::new();
        if sai.read_line(&mut l).ok()? == 0 {
            return None;
        }
        if let Some(r) = entender(&l) {
            return Some(r);
        }
    }
}

/// Quantas quedas seguidas de quem lê até desistir.
const QUEDAS: u32 = 3;

unsafe fn vigiar(acorda: HANDLE) {
    use windows::Win32::System::Registry::*;
    let (mut canos, mut quedas) = (None, 0);
    let mudou = CreateEventW(None, false, false, None).unwrap_or_default();
    // A primeira diz de cada programa; a segunda, se a pessoa as ligou ou desligou.
    let chaves: Vec<HKEY> = [w!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings"), w!(r"Software\Microsoft\Windows\CurrentVersion\PushNotifications")]
        .into_iter()
        .filter_map(|n| {
            let mut k = HKEY::default();
            RegOpenKeyExW(HKEY_CURRENT_USER, n, 0, KEY_NOTIFY, &mut k).is_ok().then_some(k)
        })
        .collect();
    let mut armadas = vec![false; chaves.len()];
    let mut eventos = vec![acorda];
    if !mudou.is_invalid() {
        eventos.push(mudou);
    }
    while LIGADAS.load(Ordering::Acquire) {
        // Primeiro o Windows passa a avisar, depois se lê: nada cai no meio.
        for (k, a) in chaves.iter().zip(&mut armadas) {
            if !*a && !mudou.is_invalid() {
                *a = RegNotifyChangeKeyValue(*k, true, REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME, mudou, true).is_ok();
            }
        }
        let e = match perguntar(&mut canos) {
            Some((e, v)) => {
                quedas = 0;
                *tranca(&LIDAS) = Some(v);
                e
            }
            None => {
                quedas += 1;
                Estado::NaoDeu
            }
        };
        if e != Estado::Ligadas {
            canos = None;
            fechar_leitor();
        }
        ESTADO.store(e as u8, Ordering::Release);
        crate::wake::notify();
        if quedas == QUEDAS {
            break;
        }
        let r = WaitForMultipleObjects(&eventos, false, if e == Estado::Ligadas { CONFERIR_MS } else { INFINITE });
        if r.0 == WAIT_OBJECT_0.0 + 1 {
            // Os dois pedidos dividem o evento, e um pedido vale por uma mudança: fazer de novo o que
            // ainda valia só dá um aviso a mais.
            armadas.fill(false);
            // Um programa que avisa em rajada é lido uma vez só.
            Sleep(120);
        } else if r == WAIT_FAILED {
            break;
        }
    }
    for k in chaves {
        let _ = RegCloseKey(k);
    }
    if !mudou.is_invalid() {
        let _ = CloseHandle(mudou);
    }
    fechar_leitor();
}

fn ligar(quer: bool) {
    if LIGADAS.swap(quer, Ordering::AcqRel) == quer {
        return;
    }
    acordar();
    if !quer {
        // A thread pode estar esperando uma resposta: sem quem lê, ela segue.
        fechar_leitor();
    }
    if let Some(t) = tranca(&THREAD).take() {
        let _ = t.join();
    }
    if quer {
        ESTADO.store(0, Ordering::Release);
        let Ok(e) = (unsafe { CreateEventW(None, false, false, None) }) else { return };
        let v = e.0 as usize;
        ACORDA.store(v, Ordering::Release);
        *tranca(&THREAD) = std::thread::Builder::new().name("matrix-avisos".into()).spawn(move || unsafe { vigiar(HANDLE(v as *mut _)) }).ok();
    } else {
        let e = ACORDA.swap(0, Ordering::AcqRel);
        if e != 0 {
            unsafe {
                let _ = CloseHandle(HANDLE(e as *mut _));
            }
        }
        *tranca(&LIDAS) = None;
        tranca(&TIRAR).clear();
        CAIXA.with(|c| *c.borrow_mut() = Caixa::default());
        crate::central_avisos::fechar();
        crate::avisos_vidro::largar_cartoes();
        crate::barra_console::repintar_todas();
    }
}

/* ---------------- na thread da janela ---------------- */

thread_local! {
    static CAIXA: RefCell<Caixa> = RefCell::default();
    static QUIETO: Cell<bool> = const { Cell::new(false) };
}

pub fn ligadas() -> bool {
    LIGADAS.load(Ordering::Acquire)
}

/// Quantos chegaram desde que a lista foi aberta.
pub fn novas() -> usize {
    CAIXA.with(|c| c.try_borrow().map_or(0, |c| c.novas))
}

pub fn todos() -> Vec<DeFora> {
    CAIXA.with(|c| c.borrow().avisos.clone())
}

/// A lista está aberta: nada mais é novo.
pub fn vistos() {
    let havia = CAIXA.with(|c| std::mem::take(&mut c.borrow_mut().novas)) > 0;
    if havia {
        crate::barra_console::repintar_todas();
    }
}

/// Alguém está num jogo, numa apresentação ou num vídeo em tela cheia?
fn tela_cheia() -> bool {
    use windows::Win32::UI::Shell::*;
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| matches!(s, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE | QUNS_QUIET_TIME))
}

/// A cada volta do laço. Devolve os que aparecem no cartão da própria interface do Matrix, por ela estar
/// na frente. Parada, é a leitura de duas trancas e mais nada.
pub fn volta(quer: bool, jogo: bool, na_frente: bool) -> Vec<(String, String)> {
    ligar(quer);
    if !quer {
        return Vec::new();
    }
    if QUIETO.replace(jogo) != jogo && jogo {
        crate::avisos_vidro::largar_cartoes();
    }
    let (baloes, lidas) = (bandeja::avisos(), tranca(&LIDAS).take());
    if baloes.is_empty() && lidas.is_none() {
        return Vec::new();
    }
    let (antes, era) = CAIXA.with(|c| { let c = c.borrow(); (c.novas, c.avisos.len()) });
    let quieto = jogo || tela_cheia();
    let mut mostrar = Vec::new();
    for b in baloes {
        match b {
            Aviso::Chegou { balao, imagem, de } => {
                let (titulo, texto) = (aparar(&balao.titulo, 120), aparar(&balao.texto, 400));
                let de = aparar(de.lines().next().unwrap_or_default(), 60);
                let a = CAIXA.with(|c| c.borrow_mut().por(DeFora { id: 0, origem: Origem::Balao(balao.icone), de, titulo, texto, minuto: agora(), imagem }));
                if quieto {
                    acabou(&a);
                } else {
                    mostrar.push(a);
                }
            }
            Aviso::Calou(icone) => crate::avisos_vidro::calar(icone),
        }
    }
    if let Some(v) = lidas {
        let chegaram = CAIXA.with(|c| c.borrow_mut().lidas(v));
        // Com o Explorer de pé, o cartão delas é o dele.
        if !quieto && unsafe { windows::Win32::UI::WindowsAndMessaging::GetShellWindow() }.0.is_null() {
            mostrar.extend(chegaram);
        }
    }
    if crate::central_avisos::aberta() {
        crate::central_avisos::acertar();
    }
    if CAIXA.with(|c| { let c = c.borrow(); (c.novas, c.avisos.len()) }) != (antes, era) {
        crate::barra_console::repintar_todas();
    }
    if na_frente {
        return mostrar.into_iter().map(|a| { acabou(&a); (if a.titulo.is_empty() { a.de } else { a.titulo }, a.texto) }).collect();
    }
    mostrar.into_iter().for_each(crate::avisos_vidro::cartao);
    Vec::new()
}

/// O cartão saiu da tela sem a pessoa clicar: o dono do ícone espera por isso.
pub fn acabou(a: &DeFora) {
    if let Origem::Balao(i) = a.origem {
        bandeja::gesto(i, Gesto::BalaoAcabou, (0, 0));
    }
}

pub fn apareceu(a: &DeFora) {
    if let Origem::Balao(i) = a.origem {
        bandeja::gesto(i, Gesto::BalaoAbriu, (0, 0));
    }
}

/// Tira da lista, e da central do Windows.
pub fn dispensar(id: u64) {
    let Some(a) = CAIXA.with(|c| c.borrow_mut().tirar(id)) else { return };
    tirar_do_windows([a]);
    crate::barra_console::repintar_todas();
}

pub fn dispensar_todos() {
    let v = CAIXA.with(|c| {
        let mut c = c.borrow_mut();
        let ids: Vec<u64> = c.avisos.iter().map(|a| a.id).collect();
        ids.into_iter().filter_map(|i| c.tirar(i)).collect::<Vec<_>>()
    });
    tirar_do_windows(v);
    crate::barra_console::repintar_todas();
}

fn tirar_do_windows(v: impl IntoIterator<Item = DeFora>) {
    let ids: Vec<u32> = v.into_iter().filter_map(|a| if let Origem::Windows { id, .. } = a.origem { Some(id) } else { None }).collect();
    if !ids.is_empty() {
        tranca(&TIRAR).extend(ids);
        acordar();
    }
}

/// O clique no aviso. O balão volta ao dono, que sabe o que abrir; do Windows só se abre o app: ele não
/// deixa ninguém clicar numa notificação no lugar da pessoa.
pub fn abrir(id: u64, tela: isize) -> Option<Acao> {
    let a = CAIXA.with(|c| c.borrow().avisos.iter().find(|a| a.id == id).cloned())?;
    let acao = match &a.origem {
        Origem::Balao(i) => {
            bandeja::gesto(*i, Gesto::BalaoClicado, (0, 0));
            None
        }
        Origem::Windows { app, .. } if app == crate::notificacoes::AUMID => Some(Acao::Painel),
        Origem::Windows { app, .. } if app.is_empty() => None,
        Origem::Windows { app, .. } => Some(Acao::AbrirApp { id: app.clone(), nome: a.de.clone(), exe: String::new(), tela }),
    };
    dispensar(id);
    acao
}

/// A lista vai abrir: o que está na central do Windows é lido de novo.
pub fn reler() {
    acordar();
}

pub fn destruir() {
    ligar(false);
}

#[cfg(test)]
pub fn por_de_teste(origem: Origem, de: &str, titulo: &str, texto: &str, minuto: u16, imagem: Option<Arc<Imagem>>) -> DeFora {
    CAIXA.with(|c| c.borrow_mut().por(DeFora { id: 0, origem, de: de.into(), titulo: titulo.into(), texto: texto.into(), minuto, imagem }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lida(id: u32) -> Lida {
        Lida { id, titulo: format!("t{id}"), ..Default::default() }
    }
    fn titulos(c: &Caixa) -> Vec<&str> {
        c.avisos.iter().map(|a| a.titulo.as_str()).collect()
    }

    #[test]
    fn as_que_ja_estavam_la_nao_sao_novidade() {
        let mut c = Caixa::default();
        assert!(c.lidas(vec![lida(2), lida(1)]).is_empty());
        assert_eq!((c.novas, titulos(&c)), (0, vec!["t2", "t1"]));
        let v = c.lidas(vec![lida(4), lida(3), lida(2), lida(1)]);
        assert_eq!(v.iter().map(|a| a.titulo.as_str()).collect::<Vec<_>>(), ["t3", "t4"], "na ordem em que chegaram");
        assert_eq!((c.novas, titulos(&c)), (2, vec!["t4", "t3", "t2", "t1"]));
        assert!(c.lidas(vec![lida(4), lida(3), lida(2), lida(1)]).is_empty(), "ler de novo não repete");
    }

    #[test]
    fn a_dispensada_nao_volta_enquanto_o_windows_a_tira() {
        let mut c = Caixa::default();
        c.lidas(vec![lida(2), lida(1)]);
        let id = c.avisos[0].id;
        assert_eq!(c.tirar(id).unwrap().titulo, "t2");
        assert!(c.tirar(id).is_none());
        assert!(c.lidas(vec![lida(2), lida(1)]).is_empty() && titulos(&c) == ["t1"], "ainda lá, e não volta");
        c.lidas(vec![lida(1)]);
        assert!(c.tirando.is_empty());
        // Dispensada pela central do Windows: some daqui também, e o balão fica.
        c.por(DeFora { id: 0, origem: Origem::Balao(7), de: String::new(), titulo: "b".into(), texto: String::new(), minuto: 0, imagem: None });
        c.lidas(vec![]);
        assert_eq!((titulos(&c), c.novas), (vec!["b"], 1));
    }

    #[test]
    fn a_resposta_de_quem_le_vai_e_volta() {
        let v = vec![Lida { id: 7, app: "A!B".into(), de: "é".into(), titulo: "t".into(), texto: String::new(), minuto: 9 }, lida(8)];
        let (e, r) = entender(&format!("lixo antes{}", responder(Estado::Ligadas, &v))).unwrap();
        assert_eq!((e, r.len(), r[0].id, r[0].app.as_str(), r[0].de.as_str(), r[0].minuto, r[1].titulo.as_str()), (Estado::Ligadas, 2, 7, "A!B", "é", 9, "t8"));
        assert!(entender("sem marca\n").is_none() && entender("\u{2}x\n").is_none());
        assert_eq!(entender("\u{2}1\u{1e}torta\u{1f}x\n").unwrap().1.len(), 0);
        assert_eq!(entender("\u{2}2\n").unwrap().0, Estado::Desligadas);
    }

    const DE_MENTIRA: &str = "MATRIX_AVISOS_DE_MENTIRA";

    /// Quem lê, num processo à parte. Com `DE_MENTIRA`, uma central inventada; na quinta pergunta ele morre
    /// e, com "sempre", em todas.
    #[test]
    #[ignore = "é aberto por quem lê os avisos"]
    fn papel_de_quem_le() {
        let Ok(como) = std::env::var(DE_MENTIRA) else { return processo() };
        let (ha, n) = (RefCell::new(vec![3, 2, 1]), Cell::new(0));
        servir(|tirar| {
            n.set(n.get() + 1);
            if como == "sempre" || n.get() == 5 {
                std::process::abort();
            }
            ha.borrow_mut().retain(|i| !tirar.contains(i));
            if n.get() == 2 {
                ha.borrow_mut().insert(0, 4);
            }
            (Estado::Ligadas, ha.borrow().iter().map(|i| lida(*i)).collect())
        });
        std::process::exit(0);
    }

    #[test]
    #[ignore = "abre processos: roda sozinho, na área separada"]
    fn quem_le_cai_e_o_matrix_segue() {
        crate::arquivos::testes::separada();
        std::env::set_var(DE_MENTIRA, "uma vez");
        let espera = |o_que: &str, f: &dyn Fn() -> bool| {
            let ate = std::time::Instant::now() + std::time::Duration::from_secs(8);
            while !f() {
                volta(true, true, false);
                assert!(std::time::Instant::now() < ate, "{o_que}: {:?}, {} avisos", estado(), todos().len());
                std::thread::sleep(std::time::Duration::from_millis(3));
            }
        };
        let quem = || tranca(&LEITOR).as_ref().map(Child::id);
        espera("a primeira leitura", &|| todos().len() == 3);
        assert_eq!((novas(), estado()), (0, Estado::Ligadas));
        let primeiro = quem().unwrap();
        reler();
        espera("a nova", &|| todos().len() == 4);
        assert_eq!((novas(), todos()[0].titulo.as_str()), (1, "t4"));
        dispensar(todos()[1].id);
        espera("a dispensada sair do Windows", &|| CAIXA.with(|c| c.borrow().tirando.is_empty()) && todos().len() == 3);
        reler();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(quem(), Some(primeiro), "o mesmo processo atende todas");
        // A quinta o derruba: a lista fica como estava, e a próxima pergunta abre outro.
        reler();
        espera("a queda", &|| estado() == Estado::NaoDeu);
        assert!(todos().len() == 3 && quem().is_none());
        reler();
        espera("outro no lugar", &|| estado() == Estado::Ligadas && quem().is_some_and(|q| q != primeiro));
        volta(false, false, false);
        assert!(quem().is_none() && todos().is_empty(), "desligado, não sobra processo");
        // Cai sempre: na terceira, desiste.
        std::env::set_var(DE_MENTIRA, "sempre");
        volta(true, true, false);
        for _ in 0..30 {
            reler();
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(tranca(&THREAD).as_ref().unwrap().is_finished() && estado() == Estado::NaoDeu && quem().is_none());
        volta(false, false, false);
        // Religada, ela tenta de novo.
        std::env::set_var(DE_MENTIRA, "uma vez");
        espera("de novo", &|| todos().len() == 3);
        volta(false, false, false);
    }

    #[test]
    fn a_lista_nao_cresce_para_sempre() {
        let mut c = Caixa::default();
        c.lidas(vec![]);
        for i in 0..GUARDA as u32 + 30 {
            c.por(DeFora { id: 0, origem: Origem::Balao(i), de: String::new(), titulo: i.to_string(), texto: String::new(), minuto: 0, imagem: None });
        }
        assert_eq!((c.avisos.len(), c.novas, c.avisos[0].titulo.as_str()), (GUARDA, GUARDA, "129"));
    }

    #[test]
    fn o_texto_de_fora_cabe_numa_linha() {
        assert_eq!(aparar("  a\r\n b\t\u{7}c  ", 99), "a b c");
        assert_eq!(aparar(&"é".repeat(999), 40).chars().count(), 40);
        assert_eq!(aparar("\n \0", 9), "");
        assert_eq!(minuto_de(i64::MIN), None);
    }
}

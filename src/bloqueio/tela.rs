//! A TELA DE BLOQUEIO RODANDO: as janelas (uma por monitor), o teclado, o mouse e o controle, a senha
//! conferida fora daqui e o relógio. Só termina com `ENTROU` por um caminho de `maquina`.
use super::ajustes::{Ajustes, Entrada};
use super::cofre;
use super::entrada;
use super::dados::{self, Dados};
use super::energia::{self, Acao};
use super::imagem::{self, Papel};
use super::maquina::{passo, Estado, Fato, Ordem};
use super::rosto::{numero, vizinho, Cena, Folha, Medidas, Modo, Onde, Rosto, APAGAR, PRONTO};
use super::senha::{self, DoWindows, Resposta};
use crate::input::{self, Direction, Kind};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId, GetCurrentThreadId, SetEvent, WaitForSingleObject};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use zeroize::Zeroizing;

/// O código de saída de quem entrou. Qualquer outro tranca pelo Windows (ver `area`).
pub const ENTROU: i32 = 0x4d58;
/// Criar o PIN: desistiu.
pub const DESISTIU: i32 = 0x4d59;

/// O painel da senha se recolhe sozinho depois disto.
const PARADO: Duration = Duration::from_secs(25);
/// Quanto o segundo aperto de desligar ou reiniciar tem para chegar.
const CONFIRMA: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tarefa {
    #[default]
    Trancar,
    /// Criar ou trocar o PIN: a mesma tela, por cima da área de trabalho.
    CriarPin,
    /// Pôr o Matrix no login do Windows: a senha dele, uma vez, e o PIN se ainda não há.
    Entrada,
}

#[derive(Default)]
pub struct Pedido {
    pub tarefa: Tarefa,
    /// Avisa que a tela está pronta, e espera a hora de aparecer.
    pub pronto: Option<HANDLE>,
    pub vai: Option<HANDLE>,
    /// Abre sozinha depois disto: o teste ao vivo.
    pub teste: Option<Duration>,
    /// Não suspende nem desliga nada.
    pub ensaio: bool,
    /// Na entrada do Windows, chamada por `native/entrada`: quem confere é ela, pela entrada e pela
    /// saída deste programa.
    pub login: bool,
}

/// Os ajustes copiados para a entrada, sem o que não existe antes de alguém entrar.
pub fn ajustes_do_login() -> Ajustes {
    Ajustes { musica: false, rede: false, abrir_matrix: false, ..Ajustes::ler_de(&cofre::arquivo_dos_ajustes()) }
}

fn dizer(s: &str) {
    use std::io::Write;
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{s}").and_then(|()| o.flush());
}

enum Evento {
    Letra(char),
    Tecla(u16),
    Mouse(HWND, f32, f32),
    Saiu(HWND),
    Clique(HWND, f32, f32),
    Telas,
    /// O Windows, trancado por cima, foi aberto.
    WindowsAbriu,
}

enum Noticia {
    Dados(Dados),
    Conferida(Conferida),
    /// A conta do Windows tem mesmo uma senha, e ela foi usada.
    WindowsVale,
    /// Pediria a senha do Windows, mas a conta não tem uma: não há o que pedir.
    SemSenha,
    /// Da entrada do Windows: o Windows aceitou, ou dispensou a tela.
    Aceita,
    Dispensada,
}

enum Conferida {
    Pin(Resposta),
    Windows(DoWindows),
}

/// Leva uma notícia de outra thread e acorda a tela.
#[derive(Clone)]
struct Carteiro {
    caixa: Sender<Noticia>,
    tela: u32,
}

impl Carteiro {
    fn levar(&self, n: Noticia) -> bool {
        self.caixa.send(n).is_ok() && unsafe { PostThreadMessageW(self.tela, WM_NULL, WPARAM(0), LPARAM(0)) }.is_ok()
    }
}

thread_local! {
    static FILA: RefCell<VecDeque<Evento>> = const { RefCell::new(VecDeque::new()) };
}

fn chegou(e: Evento) {
    FILA.with(|f| f.borrow_mut().push_back(e));
}

const WTS_ABRIU: usize = 8;
const WM_MOUSELEAVE: u32 = 0x02A3;

unsafe extern "system" fn janela(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let ponto = || ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32);
    match m {
        WM_CHAR => char::from_u32(w.0 as u32).map(Evento::Letra).map_or((), chegou),
        WM_KEYDOWN => chegou(Evento::Tecla(w.0 as u16)),
        WM_MOUSEMOVE => {
            let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 });
            chegou(Evento::Mouse(h, ponto().0, ponto().1))
        }
        WM_MOUSELEAVE => chegou(Evento::Saiu(h)),
        WM_LBUTTONDOWN => chegou(Evento::Clique(h, ponto().0, ponto().1)),
        WM_DISPLAYCHANGE => chegou(Evento::Telas),
        WM_WTSSESSION_CHANGE if w.0 == WTS_ABRIU => chegou(Evento::WindowsAbriu),
        // Alt+F4, Alt+Espaço e o protetor de tela não têm o que fazer aqui.
        WM_CLOSE | WM_SYSCOMMAND => {}
        WM_ERASEBKGND => return LRESULT(1),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

/// Uma janela que não é nossa apareceu nesta área: o aviso das teclas de aderência, por exemplo, que
/// tem um caminho até as Configurações. Some na hora.
unsafe extern "system" fn intrusa(_: HWINEVENTHOOK, _: u32, h: HWND, objeto: i32, _: i32, _: u32, _: u32) {
    let mut pid = 0;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if objeto == 0 && pid != 0 && pid != GetCurrentProcessId() && GetAncestor(h, GA_ROOT) == h && IsWindowVisible(h).as_bool() {
        let _ = ShowWindow(h, SW_HIDE);
        let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// As teclas que levariam para fora: a do Windows, Alt+Tab, Ctrl+Esc.
unsafe extern "system" fn teclado(n: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if n >= 0 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let (vk, alt) = (VIRTUAL_KEY(k.vkCode as u16), k.flags.0 & LLKHF_ALTDOWN.0 != 0);
        let ctrl = GetAsyncKeyState(VK_CONTROL.0 as i32) < 0;
        if matches!(vk, VK_LWIN | VK_RWIN | VK_APPS) || (alt && matches!(vk, VK_TAB | VK_ESCAPE | VK_F4 | VK_SPACE)) || (ctrl && vk == VK_ESCAPE) {
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, n, w, l)
}

/// Os monitores, e qual é o principal.
fn telas() -> Vec<(RECT, bool)> {
    unsafe extern "system" fn uma(m: HMONITOR, _: HDC, _: *mut RECT, v: LPARAM) -> BOOL {
        let mut i = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(m, &mut i).as_bool() {
            (*(v.0 as *mut Vec<(RECT, bool)>)).push((i.rcMonitor, i.dwFlags & 1 != 0));
        }
        true.into()
    }
    let mut v: Vec<(RECT, bool)> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(uma), LPARAM(&mut v as *mut _ as isize)) };
    if !v.iter().any(|t| t.1) {
        v.iter_mut().take(1).for_each(|t| t.1 = true);
    }
    v
}

const DIAS: [&str; 7] = ["Domingo", "Segunda-feira", "Terça-feira", "Quarta-feira", "Quinta-feira", "Sexta-feira", "Sábado"];
const MESES: [&str; 12] = ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];

/// A hora, a data e quanto falta para o minuto virar.
fn agora() -> (String, String, Duration) {
    let t = unsafe { GetLocalTime() };
    let data = format!("{}, {} de {}", DIAS[t.wDayOfWeek as usize % 7], t.wDay, MESES[(t.wMonth as usize + 11) % 12]);
    let passou = t.wSecond as u64 * 1000 + t.wMilliseconds as u64;
    (format!("{:02}:{:02}", t.wHour, t.wMinute), data, Duration::from_millis(60_000u64.saturating_sub(passou) + 5))
}

/// Os botões de energia deste PC, com o sinal de cada um.
fn botoes(a: &Ajustes) -> Vec<(Acao, &'static str)> {
    if !a.botoes {
        return Vec::new();
    }
    let s = energia::sabe();
    [(s.suspende(), Acao::Suspender, "\u{E708}"), (s.hibernacao_ligada, Acao::Hibernar, "\u{E9CA}"), (true, Acao::Reiniciar, "\u{E777}"), (true, Acao::Desligar, "\u{E7E8}")]
        .into_iter()
        .filter(|b| b.0)
        .map(|b| (b.1, b.2))
        .collect()
}

/// "30 segundos", "2 minutos".
fn quanto(s: u64) -> String {
    match s {
        0..=1 => "1 segundo".into(),
        2..=59 => format!("{s} segundos"),
        60..=119 => "1 minuto".into(),
        _ => format!("{} minutos", s.div_ceil(60)),
    }
}

/// Os passos de criar um PIN.
enum Criar {
    /// Antes, provar quem é com o que já existe.
    Atual,
    Novo,
    Repetir(Zeroizing<String>),
}

const COM_SENHA: &str = "Usar a senha do Windows";
const COM_PIN: &str = "Usar o PIN";
const DO_WINDOWS: &str = "Abrir o login do Windows";

/// O recado da entrada do Windows (ver `native/entrada/src/fio.rs`).
fn recado(l: &str) -> Option<Noticia> {
    let (o, n) = l.split_once(' ').unwrap_or((l, ""));
    let n: u64 = n.parse().unwrap_or(0);
    // STATUS_WRONG_PASSWORD e STATUS_LOGON_FAILURE.
    let errada = [0xC000_006A, 0xC000_006D].contains(&n);
    Some(match o {
        "abriu" => Noticia::Aceita,
        "errada" => Noticia::Conferida(Conferida::Pin(Resposta::Errada(n as u32))),
        "espere" => Noticia::Conferida(Conferida::Pin(Resposta::Espere(n))),
        "sempin" => Noticia::Conferida(Conferida::Pin(Resposta::SemPin)),
        "recusou" => Noticia::Conferida(Conferida::Windows(if errada { DoWindows::Errada } else { DoWindows::Recusou(n as u32) })),
        _ => return None,
    })
}

struct Janela {
    h: HWND,
    rosto: Rosto,
    principal: bool,
}

struct Tela {
    janelas: Vec<Janela>,
    a: Ajustes,
    p: Pedido,
    estado: Estado,
    entrada: Entrada,
    digitado: Zeroizing<String>,
    cena: Cena,
    botoes: Vec<(Acao, &'static str)>,
    confirma: Option<(Acao, Instant)>,
    criar: Option<Criar>,
    /// A senha se escreve no teclado da tela: a pessoa veio pelo controle, ou tocou no campo.
    com_teclas: bool,
    /// O último toque, para recolher o painel.
    toque: Instant,
    fim: Option<(Instant, i32)>,
    carteiro: Carteiro,
    musica: Sender<usize>,
    /// Instalando a entrada: a senha do Windows que acabou de ser conferida.
    provada: Zeroizing<String>,
}

impl Tela {
    fn dica(&self) -> String {
        match self.confirma {
            Some((Acao::Reiniciar, _)) => "Aperte de novo para reiniciar",
            Some((Acao::Desligar, _)) => "Aperte de novo para desligar",
            _ => "Clique ou aperte qualquer botão para entrar",
        }
        .into()
    }

    fn avisar(&mut self, s: impl Into<String>, erro: bool) {
        (self.cena.aviso, self.cena.erro) = (s.into(), erro);
    }

    fn balancar(&self) -> Result<()> {
        self.janelas.iter().filter(|j| j.principal).try_for_each(|j| j.rosto.recusar())
    }

    fn fato(&mut self, f: Fato) -> Result<()> {
        let livre = self.entrada == Entrada::Livre && self.criar.is_none();
        let (e, o) = passo(self.estado, f, livre);
        self.estado = e;
        match o {
            Some(Ordem::Pedir) => {
                self.cena.pedindo = true;
                self.avisar("", false);
            }
            Some(Ordem::Recolher) => {
                (self.cena.pedindo, self.cena.foco) = (false, None);
                self.limpar();
                self.voltar_ao_pin();
            }
            Some(Ordem::Conferir) if self.p.login => {
                self.cena.conferindo = true;
                let s = std::mem::take(&mut self.digitado);
                dizer(&Zeroizing::new(format!("{} {}", if self.cena.modo == Modo::Pin { "pin" } else { "senha" }, *s)));
            }
            Some(Ordem::Conferir) => {
                self.cena.conferindo = true;
                if self.p.tarefa == Tarefa::Entrada {
                    self.provada = self.digitado.clone();
                }
                let (s, carteiro, modo) = (std::mem::take(&mut self.digitado), self.carteiro.clone(), self.cena.modo);
                std::thread::spawn(move || {
                    carteiro.levar(Noticia::Conferida(match modo {
                        Modo::Pin => Conferida::Pin(senha::conferir(&s)),
                        _ => Conferida::Windows(senha::conferir_no_windows(&s)),
                    }))
                });
            }
            Some(Ordem::Recusar) => {
                self.cena.conferindo = false;
                self.limpar();
                self.balancar()?;
            }
            // Na entrada, "qualquer tecla abre" ainda precisa do sim do Windows.
            Some(Ordem::Abrir) if self.p.login && livre && f == Fato::Chamou => {
                (self.estado, self.cena.conferindo) = (Estado::Conferindo, true);
                dizer("livre");
            }
            Some(Ordem::Abrir) => self.terminar(ENTROU),
            None => {}
        }
        Ok(())
    }

    /// A animação de saída, e no fim dela o código.
    fn terminar(&mut self, codigo: i32) {
        if self.fim.is_none() {
            self.estado = Estado::Abrindo;
            self.limpar();
            let t = self.janelas.iter().filter_map(|j| j.rosto.sair().ok()).max().unwrap_or_default();
            self.fim = Some((Instant::now() + t, codigo));
        }
    }

    /// Na entrada, da senha não se volta ao PIN por um botão (ele leva à do Windows): é pelo relógio.
    fn voltar_ao_pin(&mut self) {
        if self.p.login && self.entrada == Entrada::Pin {
            (self.cena.modo, self.cena.trocar) = (Modo::Pin, COM_SENHA);
        }
    }

    /// O teclado da tela aparece para quem o está usando, e só com a senha.
    fn ajeitar_teclas(&mut self) {
        let quer = match self.cena.modo {
            Modo::Senha if self.com_teclas => Modo::Teclas(Folha::default()),
            Modo::Teclas(_) if !self.com_teclas => Modo::Senha,
            _ => return,
        };
        self.cena.modo = quer;
        // O botão de entrar existe nos dois; o resto das teclas não.
        if self.cena.foco.is_some_and(|f| !matches!(f, Onde::Entrar | Onde::Trocar | Onde::Musica(_) | Onde::Energia(_))) {
            self.cena.foco = Some(if self.com_teclas { Onde::Letra(24) } else { Onde::Entrar });
        }
    }

    fn folha(&mut self, f: impl FnOnce(&mut Folha)) {
        if let Modo::Teclas(x) = &mut self.cena.modo {
            f(x);
        }
    }

    fn limpar(&mut self) {
        self.digitado = Default::default();
        self.cena.digitados = 0;
    }

    fn escrever(&mut self, c: char) {
        let (cabe, serve) = match self.cena.modo {
            Modo::Pin => (senha::MAXIMO, c.is_ascii_digit()),
            _ => (127, !c.is_control()),
        };
        if self.estado == Estado::Pedindo && serve && self.cena.digitados < cabe {
            self.digitado.push(c);
            self.cena.digitados += 1;
            if self.cena.erro {
                self.avisar("", false);
            }
        }
    }

    fn apagar(&mut self) {
        self.toque = Instant::now();
        if self.estado == Estado::Pedindo && self.digitado.pop().is_some() {
            self.cena.digitados -= 1;
        }
    }

    fn enviar(&mut self) -> Result<()> {
        // A senha vazia vai: só assim se descobre uma conta sem senha.
        if self.estado != Estado::Pedindo || (self.cena.modo == Modo::Pin && self.digitado.is_empty()) {
            return Ok(());
        }
        if matches!(self.criar, Some(Criar::Novo | Criar::Repetir(_))) {
            return self.criando();
        }
        self.fato(Fato::Enviou)
    }

    /// Um PIN novo: escolhido, repetido e só então gravado.
    fn criando(&mut self) -> Result<()> {
        let s = std::mem::take(&mut self.digitado);
        self.cena.digitados = 0;
        let defeito = match self.criar.take() {
            Some(Criar::Repetir(p)) if *p != *s => "Não bateu. Escolha o PIN de novo".into(),
            Some(Criar::Repetir(_)) => match senha::definir(&s) {
                Ok(()) => return self.pronto(),
                Err(e) => format!("Não deu para guardar o PIN: {e}"),
            },
            _ => match senha::defeito(&s) {
                Some(d) => d.into(),
                None => {
                    self.criar = Some(Criar::Repetir(s));
                    self.avisar("Digite de novo para confirmar", false);
                    return Ok(());
                }
            },
        };
        self.criar = Some(Criar::Novo);
        self.avisar(defeito, true);
        self.balancar()
    }

    /// O PIN está gravado, ou já estava: falta a entrada do Windows, se foi isso que pediram.
    fn pronto(&mut self) -> Result<()> {
        let feito = match self.p.tarefa {
            Tarefa::Entrada => entrada::instalar(&std::mem::take(&mut self.provada), &self.a),
            // Quem já tem a entrada do Windows leva o PIN novo para lá em seguida, pelo Matrix: esta tela não é administradora, e
            // tentar daqui dava erro com o PIN já trocado.
            _ => Ok(()),
        };
        if let Err(e) = feito {
            self.criar = Some(if self.p.tarefa == Tarefa::Entrada { Criar::Atual } else { Criar::Novo });
            self.cena.modo = if self.p.tarefa == Tarefa::Entrada { Modo::Senha } else { Modo::Pin };
            self.avisar(e, true);
            return self.balancar();
        }
        self.terminar(ENTROU);
        Ok(())
    }

    fn conferida(&mut self, r: Conferida) -> Result<()> {
        // Numa conta sem senha, deixar vazio não pode passar por cima do PIN que a pessoa escolheu.
        let pulou = matches!(r, Conferida::Windows(DoWindows::Vazia)) && self.criar.is_none() && !self.p.login && self.a.entrada == Entrada::Pin && senha::tem_pin();
        let certa = !pulou && matches!(r, Conferida::Pin(Resposta::Certa) | Conferida::Windows(DoWindows::Certa | DoWindows::Vazia));
        if certa && self.criar.is_some() {
            // Provou quem é: agora pode escolher o novo.
            (self.estado, self.criar, self.cena.conferindo) = (Estado::Pedindo, Some(Criar::Novo), false);
            (self.cena.modo, self.cena.trocar) = (Modo::Pin, "");
            self.limpar();
            if self.p.tarefa == Tarefa::Entrada && (self.a.entrada == Entrada::Livre || senha::tem_pin()) {
                return self.pronto();
            }
            self.avisar("Agora escolha um PIN de 4 a 12 números", false);
            return Ok(());
        }
        if certa {
            return self.fato(Fato::Certa);
        }
        self.fato(Fato::Errada)?;
        let aviso = match r {
            Conferida::Pin(Resposta::Errada(1)) => "PIN errado. No próximo erro, será preciso esperar".into(),
            Conferida::Pin(Resposta::Espere(s)) => format!("Muitos erros. Espere {}", quanto(s)),
            Conferida::Pin(Resposta::SemPin) => {
                self.entrada = Entrada::Windows;
                (self.cena.modo, self.cena.trocar) = (Modo::Senha, if self.p.login { DO_WINDOWS } else { "" });
                "O PIN não pôde ser lido. Use a senha do Windows".into()
            }
            Conferida::Pin(_) => "PIN errado".into(),
            Conferida::Windows(DoWindows::Errada) if self.p.login && self.cena.modo == Modo::Pin => {
                (self.cena.modo, self.cena.trocar) = (Modo::Senha, DO_WINDOWS);
                // No "qualquer botão" não há painel aberto, e o toque seguinte mandaria a mesma senha velha até o Windows
                // bloquear a conta: daqui em diante é a senha escrita.
                if self.entrada == Entrada::Livre { (self.entrada, self.estado, self.cena.pedindo) = (Entrada::Windows, Estado::Pedindo, true); }
                "A senha do Windows mudou. Escreva a nova uma vez".into()
            }
            Conferida::Windows(_) if pulou => {
                (self.entrada, self.cena.modo, self.cena.trocar) = (Entrada::Pin, Modo::Pin, "");
                "Sua conta do Windows não tem senha. Use o PIN".into()
            }
            Conferida::Windows(DoWindows::Recusou(n)) => format!("O Windows recusou a entrada ({n})"),
            Conferida::Windows(_) => "Senha errada".into(),
        };
        self.avisar(aviso, true);
        Ok(())
    }

    /// Um toque em qualquer lugar. `true` se era só para acordar a tela.
    fn tocou(&mut self) -> Result<bool> {
        self.toque = Instant::now();
        let dormia = self.estado == Estado::Trancada;
        if dormia {
            self.fato(Fato::Chamou)?;
        }
        Ok(dormia)
    }

    fn voltar(&mut self) -> Result<()> {
        if self.confirma.take().is_some() {
            return Ok(());
        }
        if self.estado == Estado::Pedindo && !self.digitado.is_empty() {
            self.limpar();
        } else if self.estado == Estado::Pedindo && self.criar.is_some() {
            self.terminar(DESISTIU);
        } else {
            self.fato(Fato::Desistiu)?;
        }
        Ok(())
    }

    fn acionar(&mut self, o: Onde, em: Option<(f32, f32)>) -> Result<()> {
        self.toque = Instant::now();
        for j in self.janelas.iter_mut().filter(|j| j.principal) {
            j.rosto.apertar(o, em)?;
        }
        match o {
            Onde::Tecla(APAGAR) => self.apagar(),
            Onde::Tecla(PRONTO) | Onde::Entrar => self.enviar()?,
            Onde::Tecla(t) => numero(t).map_or((), |n| self.escrever(n)),
            Onde::Letra(i) => {
                if let Modo::Teclas(f) = self.cena.modo {
                    if let Some(c) = f.letra(i) {
                        self.escrever(c);
                    }
                    // A maiúscula vale para uma letra só, como no celular.
                    self.folha(|f| f.maiuscula = false);
                }
            }
            Onde::Espaco => self.escrever(' '),
            Onde::Apagar => self.apagar(),
            Onde::Maiuscula => self.folha(|f| f.maiuscula = !f.maiuscula),
            Onde::Sinais => self.folha(|f| f.sinais = !f.sinais),
            Onde::Campo => self.com_teclas = true,
            Onde::Trocar if self.estado == Estado::Pedindo && self.cena.trocar == DO_WINDOWS => {
                dizer("windows");
                self.terminar(DESISTIU);
            }
            Onde::Trocar if self.estado == Estado::Pedindo && !self.cena.trocar.is_empty() => {
                self.limpar();
                self.avisar("", false);
                (self.cena.modo, self.cena.trocar) = if self.cena.modo == Modo::Pin { (Modo::Senha, if self.p.login { DO_WINDOWS } else { COM_PIN }) } else { (Modo::Pin, COM_SENHA) };
                // O botão agora diz outra coisa: um segundo A no mesmo lugar abria o login do Windows sem querer.
                if self.cena.foco.is_some() { self.cena.foco = Some(if self.cena.modo == Modo::Pin { Onde::Tecla(4) } else { Onde::Letra(24) }); }
            }
            Onde::Trocar => {}
            Onde::Musica(i) => drop(self.musica.send(i)),
            Onde::Energia(i) => self.energia(i),
        }
        Ok(())
    }

    /// Suspender é na hora; o que fecha tudo pede um segundo aperto.
    fn energia(&mut self, i: usize) {
        let Some(&(a, _)) = self.botoes.get(i) else { return };
        if matches!(a, Acao::Reiniciar | Acao::Desligar) && self.confirma.is_none_or(|c| c.0 != a) {
            self.confirma = Some((a, Instant::now() + CONFIRMA));
            return;
        }
        self.confirma = None;
        if !self.p.ensaio {
            // Suspender só volta quando o PC acorda.
            std::thread::spawn(move || energia::fazer(a, false));
        }
    }

    fn mover(&mut self, d: (i32, i32)) -> Result<()> {
        self.toque = Instant::now();
        if let Some(j) = self.janelas.iter().find(|j| j.principal) {
            self.cena.foco = vizinho(&j.rosto.m.alvos(&self.cena), self.cena.foco, d);
        }
        Ok(())
    }

    fn controle(&mut self, k: Kind) -> Result<()> {
        // Um analógico tremendo não é uma mão.
        if !matches!(k, Kind::Axis { .. } | Kind::ControllerChanged(_)) {
            self.com_teclas = true;
            self.ajeitar_teclas();
        }
        match k {
            Kind::Move(Direction::Up) => self.mover((0, -1)),
            Kind::Move(Direction::Down) => self.mover((0, 1)),
            Kind::Move(Direction::Left) => self.mover((-1, 0)),
            Kind::Move(Direction::Right) => self.mover((1, 0)),
            // Um botão da música ou da energia já em foco vale mesmo com o painel fechado.
            Kind::Accept if self.cena.foco.is_some() => self.acionar(self.cena.foco.unwrap(), None),
            Kind::Accept | Kind::Menu | Kind::Guide => {
                if self.tocou()? {
                    self.cena.foco = self.cena.pedindo.then_some(if self.cena.modo == Modo::Pin { Onde::Tecla(4) } else { Onde::Letra(24) });
                } else if k == Kind::Menu {
                    self.enviar()?;
                }
                Ok(())
            }
            // O B apaga o último número; sem nenhum, volta para o relógio.
            Kind::Back if self.cena.digitados > 0 => {
                self.apagar();
                Ok(())
            }
            Kind::Back => self.voltar(),
            Kind::Alternate => {
                self.apagar();
                Ok(())
            }
            Kind::Search | Kind::Analogico | Kind::TabPrev | Kind::TabNext if self.cena.pedindo && self.cena.modo != Modo::Pin => {
                self.acionar(match k { Kind::Search => Onde::Espaco, Kind::Analogico => Onde::Maiuscula, _ => Onde::Sinais }, None)
            }
            _ => Ok(()),
        }
    }

    fn evento(&mut self, e: Evento) -> Result<()> {
        match e {
            Evento::Letra('\r') => {
                if let Some(f) = self.cena.foco {
                    self.acionar(f, None)?;
                } else if !self.tocou()? {
                    self.enviar()?;
                }
            }
            Evento::Letra('\u{8}') => self.apagar(),
            Evento::Letra('\u{1b}') => self.voltar()?,
            Evento::Letra(c) => {
                // O número que acordou a tela já conta; o espaço só acorda.
                let acordou = self.tocou()?;
                self.cena.foco = None;
                // Há um teclado de verdade: o da tela sai da frente.
                self.com_teclas = false;
                if !(acordou && c == ' ') {
                    self.escrever(c);
                }
            }
            Evento::Tecla(k) => match VIRTUAL_KEY(k) {
                VK_LEFT => self.mover((-1, 0))?,
                VK_RIGHT => self.mover((1, 0))?,
                VK_UP => self.mover((0, -1))?,
                VK_DOWN => self.mover((0, 1))?,
                _ => {}
            },
            Evento::Mouse(h, x, y) => {
                if self.estado == Estado::Pedindo {
                    self.toque = Instant::now();
                }
                if let Some(j) = self.janelas.iter().find(|j| j.h == h) {
                    j.rosto.cursor(Some((x, y)))?;
                }
            }
            Evento::Saiu(h) => {
                if let Some(j) = self.janelas.iter().find(|j| j.h == h) {
                    j.rosto.cursor(None)?;
                }
            }
            Evento::Clique(h, x, y) => {
                self.cena.foco = None;
                match self.janelas.iter().find(|j| j.h == h && j.principal).and_then(|j| j.rosto.em(x, y)) {
                    Some(o) => self.acionar(o, Some((x, y)))?,
                    None => drop(self.tocou()?),
                }
            }
            Evento::Telas => self.montar(true)?,
            Evento::WindowsAbriu => {
                // Numa conta sem senha, abrir o Windows não prova nada.
                let carteiro = self.carteiro.clone();
                std::thread::spawn(move || senha::conferir_no_windows("") != DoWindows::Vazia && carteiro.levar(Noticia::WindowsVale));
            }
        }
        Ok(())
    }

    /// As janelas, uma por monitor. De novo quando os monitores mudam.
    fn montar(&mut self, ja: bool) -> Result<()> {
        let gfx = crate::barra_vidro::compositor().ok_or_else(|| Error::from(E_FAIL))?;
        let velhas = std::mem::take(&mut self.janelas);
        let mut mov = crate::barra_vidro::movimento();
        mov.reduced |= !self.a.animar;
        for (r, principal) in telas() {
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let papel = self.a.papel.clone().filter(|p| p.is_file()).map_or_else(|| imagem::atual(r.left + w / 2, r.top + h / 2), Papel::Arquivo);
            let px = imagem::pontos(&papel, w as u32, h as u32);
            unsafe {
                let estilo = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
                let j = CreateWindowExW(estilo, CLASSE, w!("Bloqueio do Matrix"), WS_POPUP, r.left, r.top, w, h, None, None, GetModuleHandleW(None)?, None)?;
                let mut rosto = Rosto::novo(gfx.clone(), j, Medidas::nova(w, h), &px, self.a.tema, self.a.desfoque, principal, mov)?;
                rosto.mostrar(self.cena.clone())?;
                if principal {
                    let _ = WTSRegisterSessionNotification(j, NOTIFY_FOR_THIS_SESSION);
                }
                self.janelas.push(Janela { h: j, rosto, principal });
            }
        }
        if !self.janelas.iter().any(|j| j.principal) {
            // Um instante sem monitor nenhum: fica com as de antes, e a próxima mudança chama de novo.
            self.janelas = velhas;
            return if ja { Ok(()) } else { Err(E_FAIL.into()) };
        }
        if ja {
            self.aparecer(false);
        }
        for v in velhas {
            drop(v.rosto);
            let _ = unsafe { DestroyWindow(v.h) };
        }
        Ok(())
    }

    fn aparecer(&self, animar: bool) {
        for j in &self.janelas {
            if animar {
                let _ = j.rosto.chegar();
            }
            unsafe {
                let _ = ShowWindow(j.h, if j.principal { SW_SHOW } else { SW_SHOWNA });
                if j.principal {
                    let _ = SetForegroundWindow(j.h);
                    let _ = SetFocus(j.h);
                }
            }
        }
    }
}

const CLASSE: PCWSTR = w!("Matrix.Bloqueio");

/// A tela, do começo ao fim. Devolve o código com que o programa deve sair.
pub fn rodar(a: Ajustes, p: Pedido) -> i32 {
    unsafe { laco(a, p) }.unwrap_or_else(|e| {
        eprintln!("bloqueio: {e}");
        1
    })
}

/// Lê o PC a cada dois segundos e cuida dos botões da música, fora da tela.
fn vigiar(a: Ajustes, carteiro: Carteiro, musica: std::sync::mpsc::Receiver<usize>) {
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
    let mut antes = Dados::default();
    loop {
        let novo = Dados::ler(&a, &antes);
        if novo != antes {
            antes = novo.clone();
            if !carteiro.levar(Noticia::Dados(novo)) {
                return;
            }
        }
        match musica.recv_timeout(Duration::from_secs(2)) {
            Ok(b) => {
                dados::mandar(b);
                // O tocador leva um instante para dizer que mudou.
                std::thread::sleep(Duration::from_millis(150));
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

unsafe fn laco(a: Ajustes, p: Pedido) -> Result<i32> {
    let inst = GetModuleHandleW(None)?;
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(janela), hInstance: inst.into(), hCursor: LoadCursorW(None, IDC_ARROW)?, lpszClassName: CLASSE, ..Default::default() });
    let (caixa, recebe) = channel();
    let carteiro = Carteiro { caixa, tela: GetCurrentThreadId() };
    let (musica, botoes_da_musica) = channel();
    let login = p.login;
    let dono = if login { cofre::dono().unwrap_or_default() } else { Default::default() };
    let tem_pin = if login { cofre::arquivo_do_pin().is_file() } else { senha::tem_pin() };
    let na_entrada = p.tarefa == Tarefa::Entrada;
    let criar = (p.tarefa != Tarefa::Trancar).then_some(if tem_pin || na_entrada { Criar::Atual } else { Criar::Novo });
    let entrada = if na_entrada { Entrada::Windows } else if criar.is_some() { Entrada::Pin } else { a.entrada_de_verdade(tem_pin) };
    let modo = if entrada == Entrada::Windows { Modo::Senha } else { Modo::Pin };
    let entrada = if login && dono.livre { Entrada::Livre } else { entrada };
    let trocar = match modo {
        Modo::Senha if login => DO_WINDOWS,
        _ if !tem_pin || na_entrada => "",
        Modo::Pin => COM_SENHA,
        _ => COM_PIN,
    };
    let (hora, data, vira) = agora();
    let botoes = if criar.is_some() { Vec::new() } else { botoes(&a) };
    let mut t = Tela {
        cena: Cena { hora, data, quem: if login { dono.usuario } else { senha::usuario() }, modo, trocar, energia: botoes.iter().map(|b| b.1).collect(), ..Default::default() },
        janelas: Vec::new(),
        estado: Estado::Trancada,
        digitado: Default::default(),
        confirma: None,
        toque: Instant::now(),
        fim: None,
        carteiro: carteiro.clone(),
        entrada,
        criar,
        com_teclas: false,
        botoes,
        musica,
        provada: Default::default(),
        a,
        p,
    };
    t.cena.dica = t.dica();
    t.montar(false)?;
    if t.criar.is_none() {
        let a = t.a.clone();
        if a.rede || a.bateria || a.musica {
            std::thread::spawn(move || vigiar(a, carteiro, botoes_da_musica));
        }
        // Na entrada, a área é do Windows, e as teclas também.
        if !login {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(teclado), inst, 0)?;
        }
    }
    if !login && t.criar.is_none() && t.entrada == Entrada::Windows {
        let carteiro = t.carteiro.clone();
        std::thread::spawn(move || senha::conta_sem_senha() && carteiro.levar(Noticia::SemSenha));
    }
    if login {
        let carteiro = t.carteiro.clone();
        std::thread::spawn(move || {
            for l in std::io::stdin().lines().map_while(std::result::Result::ok) {
                if let Some(n) = recado(&l) {
                    carteiro.levar(n);
                }
            }
            carteiro.levar(Noticia::Dispensada);
        });
    }
    // Por cima da área de trabalho ou do login, diz ao Matrix que o controle agora é daqui.
    let _cobrindo = (login || t.criar.is_some()).then(|| CreateMutexW(None, false, super::chamar::TELA));
    let fila = input::EventQueue::new();
    let _controle = input::spawn(fila.clone(), input::Stats::new());
    if let Some(h) = t.p.pronto {
        // Só na área que é nossa: na de trabalho isto fecharia os programas da pessoa.
        for e in [EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND] {
            SetWinEventHook(e, e, None, Some(intrusa), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }
        SetEvent(h)?;
    }
    // Sem a ordem do guarda não há por que existir.
    if t.p.vai.is_some_and(|h| WaitForSingleObject(h, 10_000) != WAIT_OBJECT_0) {
        return Ok(1);
    }
    if t.p.vai.is_some() {
        let teste = t.p.teste.is_some();
        std::thread::spawn(move || super::area::sem_guarda(teste));
    }
    t.aparecer(true);
    if t.criar.is_some() {
        t.fato(Fato::Chamou)?;
        t.avisar(if na_entrada { "Escreva a senha do Windows, uma vez só. Sem senha, deixe vazio" } else if tem_pin { "Primeiro, o PIN de agora" } else { "Escolha um PIN de 4 a 12 números" }, false);
    }
    let nasceu = Instant::now();
    let mut minuto = nasceu + vira;
    let mut confirmava = false;
    let mut sinal = nasceu;
    loop {
        // ---- o que chegou ------------------------------------------------------------------------
        let mut m = MSG::default();
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        while let Some(e) = FILA.with(|f| f.borrow_mut().pop_front()) {
            t.evento(e)?;
        }
        while let Some(e) = fila.pop() {
            t.controle(e.kind)?;
        }
        while let Ok(n) = recebe.try_recv() {
            match n {
                Noticia::Dados(d) => (t.cena.rede, t.cena.bateria, t.cena.musica) = (d.rede, d.bateria, d.musica),
                Noticia::Conferida(r) => t.conferida(r)?,
                Noticia::WindowsVale | Noticia::Aceita => t.fato(Fato::WindowsAbriu)?,
                Noticia::SemSenha => {
                    t.entrada = Entrada::Livre;
                    if t.estado == Estado::Pedindo {
                        t.fato(Fato::WindowsAbriu)?;
                    }
                }
                Noticia::Dispensada => t.terminar(DESISTIU),
            }
        }
        // ---- o tempo -----------------------------------------------------------------------------
        let ja = Instant::now();
        if let Some((_, codigo)) = t.fim.filter(|f| ja >= f.0) {
            return Ok(codigo);
        }
        if login && ja >= sinal {
            // O sinal de vida: calada, `native/entrada` fecha a tela. E a do Windows, que vai se
            // arrumando atrás, não pode passar para a frente.
            dizer("vivo");
            sinal = ja + Duration::from_millis(250);
            if let Some(j) = t.janelas.iter().find(|j| j.principal && t.fim.is_none() && GetForegroundWindow() != j.h) {
                let _ = SetWindowPos(j.h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
                let _ = SetForegroundWindow(j.h);
            }
        }
        // Quem volta de outra área (o Ctrl+Alt+Del cancelado) volta sem o teclado: até tê-lo, insiste.
        let mut sem_teclado = false;
        if t.p.vai.is_some() && t.fim.is_none() && !t.janelas.iter().any(|j| GetForegroundWindow() == j.h) {
            if let Some(j) = t.janelas.iter().find(|j| j.principal) {
                sem_teclado = !SetForegroundWindow(j.h).as_bool() || GetForegroundWindow() != j.h;
            }
        }
        if t.p.teste.is_some_and(|d| ja - nasceu >= d) {
            t.terminar(ENTROU);
        }
        if ja >= minuto {
            let (hora, data, vira) = agora();
            (t.cena.hora, t.cena.data, minuto) = (hora, data, ja + vira);
        }
        t.confirma = t.confirma.filter(|c| ja < c.1);
        if t.estado == Estado::Pedindo && t.criar.is_none() && ja - t.toque >= PARADO {
            t.fato(Fato::Desistiu)?;
        }
        // O Windows não respondeu: devolve a tela à pessoa, que ainda tem a entrada dele.
        if login && t.estado == Estado::Conferindo && ja - t.toque >= PARADO {
            t.toque = ja;
            t.conferida(Conferida::Windows(DoWindows::Recusou(0)))?;
        }
        t.ajeitar_teclas();
        t.cena.dica = t.dica();
        // Com o painel aberto a dica não se vê: a confirmação vai no aviso dele.
        if confirmava != t.confirma.is_some() || t.confirma.is_some_and(|_| t.cena.aviso != t.cena.dica) {
            confirmava = t.confirma.is_some();
            t.avisar(if confirmava { t.cena.dica.clone() } else { String::new() }, false);
        }
        // ---- a tela ------------------------------------------------------------------------------
        if t.fim.is_none() {
            let c = &t.cena;
            t.janelas.iter_mut().try_for_each(|j| j.rosto.mostrar(c.clone()))?;
        }
        let faxina = t.janelas.iter_mut().filter_map(|j| j.rosto.faxina(ja)).min();
        // Dorme até a próxima coisa marcada: parada, a tela só acorda na virada do minuto.
        let recolhe = (matches!(t.estado, Estado::Pedindo | Estado::Conferindo) && t.criar.is_none()).then_some(t.toque + PARADO).filter(|r| *r > ja);
        let teste = t.p.teste.map(|d| nasceu + d).filter(|_| t.fim.is_none());
        let prazo = [t.fim.map(|f| f.0), faxina, t.confirma.map(|c| c.1), recolhe, teste, login.then_some(sinal), sem_teclado.then(|| ja + Duration::from_millis(100))].into_iter().flatten().fold(minuto, Instant::min);
        let ms = prazo.saturating_duration_since(ja).as_millis() as u32 + 1;
        MsgWaitForMultipleObjectsEx(Some(&[fila.wake_handle()]), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_recados_da_entrada_do_windows() {
        let e = |l| recado(l).map(|n| match n {
            Noticia::Conferida(Conferida::Pin(r)) => format!("{r:?}"),
            Noticia::Conferida(Conferida::Windows(r)) => format!("{r:?}"),
            Noticia::Aceita => "aceita".into(),
            _ => "?".into(),
        });
        for (l, quer) in [("abriu", "aceita"), ("errada 3", "Errada(3)"), ("espere 30", "Espere(30)"), ("sempin", "SemPin"), ("recusou 3221225578", "Errada"), ("recusou 3221226036", "Recusou(3221226036)")] {
            assert_eq!(e(l).as_deref(), Some(quer), "{l}");
        }
        assert!(recado("abriu a porta").is_some() && recado("abre").is_none() && recado("").is_none());
    }

    #[test]
    fn a_espera_se_le_facil() {
        assert_eq!([1, 30, 60, 61, 120, 121, 900].map(quanto), ["1 segundo", "30 segundos", "1 minuto", "1 minuto", "2 minutos", "3 minutos", "15 minutos"].map(String::from));
    }

    #[test]
    fn a_hora_vira_no_minuto() {
        let (hora, data, falta) = agora();
        assert_eq!(hora.len(), 5);
        assert!(data.contains(" de ") && falta <= Duration::from_millis(60_005) && falta > Duration::ZERO);
    }
}

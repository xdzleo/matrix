//! O PAINEL RÁPIDO, que abre no ícone de ajustes da barra (ou com Win+A, se a pessoa quiser): o volume, a saída e o
//! som de cada programa, o brilho das telas, o Wi-Fi, o Bluetooth, a bateria e a energia.
//!
//! NADA É LIDO COM ELE FECHADO. Quem lê e quem mexe são threads que nascem e acabam com ele (`rapido_pc` e
//! `system_audio`): um monitor que não responde ou um fone que demora não param a tela.
//!
//! O QUE SE VÊ É UMA LISTA DE PEÇAS (`Estado::pecas`), feita do que as threads contaram. O desenho, o clique e o
//! controle usam a mesma lista, e o painel só se pinta de novo quando ela muda.
//!
//! O QUE NÃO TEM VOLTA FÁCIL PEDE DOIS APERTOS: reiniciar, desligar, sair da rede em uso e desligar o Bluetooth
//! com algo ligado por ele (pode ser o próprio controle).
use crate::audio_outputs::Output;
use crate::barra_console::{Acao, Ancora};
use crate::barra_vidro::escrever_assim;
use crate::bloqueio::energia::Bateria;
use crate::bluetooth::{self, Aparelho, Pode, Tipo};
use crate::brilho::Tela;
use crate::console_model::PowerAction;
use crate::painel_vidro::{avisar_ao_sair, dentro, desfazer, devolver, ponto, tomar, Casca, Planta};
use crate::rapido_pc::{DaRede, DoBluetooth, DoBrilho, DoSom, Pc, Programa, Rede, Threads, Volta};
use crate::smooth::cores::{rgb, Color};
use crate::smooth::{rect, Rect};
use crate::system_audio::{self, Service, Snapshot};
use crate::system_network::Network;
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use zeroize::{Zeroize, Zeroizing};

const SAIU: u32 = 0x02A3;
/// Das threads: há algo novo em `CHEGARAM`.
const CHEGOU: u32 = WM_APP + 0x54;
const RELOGIO_DO_FIM: usize = 0x5675;
/// O que se mexeu já assentou: vale de novo o que o PC diz.
const RELOGIO_ASSENTOU: usize = 0x5676;
const FOLGA_DA_FRENTE: Duration = Duration::from_millis(900);
/// Enquanto a pessoa mexe numa barra, e um pouco depois, o que chega do PC ainda é o valor de antes.
const ASSENTA: Duration = Duration::from_millis(700);
/// O segundo aperto: nem o mesmo dedo batendo duas vezes, nem um de muito depois.
const SEM_QUERER: Duration = Duration::from_millis(500);
const ESQUECE: Duration = Duration::from_secs(10);

/// As medidas, nas unidades da barra.
const LARGURA: f32 = 408.;
const BEIRA: f32 = 10.;
const TOPO: f32 = 46.;
const RODAPE: f32 = 36.;
const ALTO_MAIOR: f32 = 640.;
const LINHA: f32 = 48.;
const BARRA: f32 = 54.;

/// O maior número de letras de uma senha de Wi-Fi.
const SENHA_MAIOR: usize = 64;
const PASSO_DO_SOM: i32 = 2;
const PASSO_DO_BRILHO: i32 = 5;

static ABERTO: AtomicUsize = AtomicUsize::new(0);
/// Qual abertura é esta: o recado atrasado de uma thread da anterior não entra nela.
static VEZ: AtomicU64 = AtomicU64::new(0);
static CHEGARAM: Mutex<Vec<Volta>> = Mutex::new(Vec::new());
/// O teclado da área de trabalho, para a senha com o controle: 0 fechado, 1 pedido, 2 aberto.
static TECLADO: AtomicU8 = AtomicU8::new(0);
static TECLADO_FECHOU: AtomicU64 = AtomicU64::new(0);

/* ---------------- o que há para mostrar ---------------- */

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Pagina {
    #[default]
    Inicio,
    Som,
    Rede,
    Senha,
    Bluetooth,
}

/// Em que se mexe. O foco é dela, e não do lugar: as listas andam.
#[derive(Clone, Debug, PartialEq)]
enum Que {
    Voltar,
    Volume,
    Brilho(String),
    Abrir(Pagina),
    Wifi,
    Bluetooth,
    Saida(String),
    Programa(String),
    Rede(Vec<u8>),
    Aparelho(String),
    Senha,
    Conectar,
    Energia(usize),
}

/// A parte da peça em que se aperta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Parte {
    Tudo,
    Trilho,
    Mudo,
    Chave,
}

#[derive(Clone, Debug, PartialEq)]
enum Cara {
    Titulo(String),
    /// Um texto de até duas linhas.
    Aviso(String),
    Barra { sinal: &'static str, nome: String, valor: u8, mudo: bool },
    Linha { sinal: &'static str, nome: String, detalhe: String, chave: Option<bool>, fim: &'static str, armada: bool },
    Botao { sinal: &'static str, nome: String, armado: bool },
    Senha { letras: usize },
}

#[derive(Clone, Debug, PartialEq)]
struct Peca {
    /// O lugar, na folha e nas unidades da barra.
    r: Rect,
    que: Option<Que>,
    cara: Cara,
}

impl Peca {
    fn trilho(&self) -> Rect {
        rect(self.r.x + 46., self.r.y + 25., self.r.w - 46. - 60., 24.)
    }
    fn mudo(&self) -> Rect {
        rect(self.r.x + 5., self.r.y + 22., 32., 28.)
    }
    fn chave(&self) -> Option<Rect> {
        let Cara::Linha { chave: Some(_), fim, .. } = &self.cara else { return None };
        Some(rect(self.r.right() - 52. - if fim.is_empty() { 0. } else { 26. }, self.r.cy() - 11., 40., 22.))
    }
    fn parte(&self, p: (f32, f32)) -> Parte {
        match self.cara {
            Cara::Barra { .. } if dentro(&self.trilho().inset(-6., -2.), p) => Parte::Trilho,
            Cara::Barra { .. } if dentro(&self.mudo(), p) => Parte::Mudo,
            _ if self.chave().is_some_and(|c| dentro(&c.inset(-6., -10.), p)) => Parte::Chave,
            _ => Parte::Tudo,
        }
    }
    /// O valor de quem aperta em `x`.
    fn valor_em(&self, x: f32) -> u8 {
        let t = self.trilho();
        ((x - t.x) / t.w * 100.).round().clamp(0., 100.) as u8
    }
}

/// O que se sabe do PC e onde a pessoa está.
#[derive(Default)]
struct Estado {
    pagina: Pagina,
    volume: Option<Snapshot>,
    saidas: Vec<Output>,
    programas: Option<Vec<Programa>>,
    rede: Option<Rede>,
    bluetooth: Option<bluetooth::Estado>,
    telas: Option<Vec<Tela>>,
    bateria: Option<Bateria>,
    /// A rede que espera a senha.
    entrando: Option<Network>,
    senha: Zeroizing<String>,
    armado: Option<(Que, Instant)>,
}

/// O que se mede do sinal, no desenho do Windows.
fn sinal_da_rede(forca: u32) -> &'static str {
    ["\u{E872}", "\u{E873}", "\u{E874}", "\u{E701}"][(forca.min(99) / 25) as usize]
}

fn sinal_do_aparelho(t: Tipo) -> &'static str {
    match t {
        Tipo::Som => "\u{E7F6}",
        Tipo::Teclado => "\u{E765}",
        Tipo::Mouse => "\u{E962}",
        Tipo::Controle => "\u{E7FC}",
        Tipo::Telefone => "\u{E8EA}",
        Tipo::Computador => "\u{E977}",
        Tipo::Outro => "\u{E702}",
    }
}

const SEGUE: &str = "\u{E76C}";
const CERTO: &str = "\u{E73E}";
const SOM: &str = "\u{E995}";
const ENERGIA: [(&str, &str); 4] = [("\u{E72E}", "Bloquear"), ("\u{E708}", "Suspender"), ("\u{E777}", "Reiniciar"), ("\u{E7E8}", "Desligar")];

/// Põe uma peça embaixo da outra.
struct Pilha {
    y: f32,
    v: Vec<Peca>,
}

impl Pilha {
    fn por(&mut self, h: f32, que: Option<Que>, cara: Cara) {
        self.v.push(Peca { r: rect(BEIRA, self.y, LARGURA - 2. * BEIRA, h), que, cara });
        self.y += h;
    }
    fn titulo(&mut self, s: &str) {
        self.por(28., None, Cara::Titulo(s.into()));
    }
    fn aviso(&mut self, s: impl Into<String>) {
        self.por(44., None, Cara::Aviso(s.into()));
    }
}

impl Estado {
    fn armada(&self, q: &Que) -> bool {
        self.armado.as_ref().is_some_and(|a| a.0 == *q)
    }

    fn titulo(&self) -> &'static str {
        match self.pagina {
            Pagina::Inicio => "Painel rápido",
            Pagina::Som => "Som",
            Pagina::Rede => "Wi-Fi",
            Pagina::Senha => "Senha da rede",
            Pagina::Bluetooth => "Bluetooth",
        }
    }

    /// A chave do Wi-Fi e o que dizer dele numa linha.
    fn do_wifi(&self) -> (Option<bool>, String) {
        let Some(r) = &self.rede else { return (None, "Lendo…".into()) };
        let conectada = r.redes.iter().find(|n| n.connected);
        match (r.radio.tem, r.radio.ligado) {
            (false, _) if !r.erro.is_empty() => (None, r.erro.clone()),
            (false, _) => (None, "Este PC não tem Wi-Fi".into()),
            _ if r.radio.travado => (None, "Desligado por uma chave do próprio PC".into()),
            (_, false) => (Some(false), "Desligado".into()),
            _ if !r.erro.is_empty() => (Some(true), r.erro.clone()),
            _ => (Some(true), conectada.map_or("Fora de qualquer rede".into(), |n| n.name.clone())),
        }
    }

    fn do_bluetooth(&self) -> (Option<bool>, String) {
        let Some(b) = &self.bluetooth else { return (None, "Lendo…".into()) };
        let nomes: Vec<&str> = b.aparelhos.iter().filter(|a| a.conectado).map(|a| a.nome.as_str()).collect();
        match b.ligado {
            None => (None, "O Windows não achou um Bluetooth que funcione".into()),
            Some(false) => (Some(false), "Desligado".into()),
            Some(true) if nomes.is_empty() => (Some(true), "Nenhum aparelho conectado".into()),
            Some(true) => (Some(true), nomes.join(", ")),
        }
    }

    fn da_saida(&self) -> String {
        let padrao = self.saidas.iter().find(|s| s.console).map(|s| s.name.clone());
        padrao.or_else(|| self.volume.as_ref().map(|v| if v.available { v.device.clone() } else { v.message.clone() })).unwrap_or_default()
    }

    /// A página inteira, de cima a baixo.
    fn pecas(&self) -> Vec<Peca> {
        let mut p = Pilha { y: TOPO, v: Vec::new() };
        match self.pagina {
            Pagina::Inicio => self.inicio(&mut p),
            Pagina::Som => self.som(&mut p),
            Pagina::Rede => self.redes(&mut p),
            Pagina::Senha => {
                if let Some(n) = &self.entrando {
                    p.por(LINHA, None, Cara::Linha { sinal: sinal_da_rede(n.signal), nome: n.name.clone(), detalhe: "Digite a senha desta rede".into(), chave: None, fim: "", armada: false });
                }
                p.por(50., Some(Que::Senha), Cara::Senha { letras: self.senha.chars().count() });
                p.y += 6.;
                p.por(44., Some(Que::Conectar), Cara::Botao { sinal: SEGUE, nome: "Conectar".into(), armado: false });
            }
            Pagina::Bluetooth => self.aparelhos(&mut p),
        }
        p.v
    }

    fn volume(&self, p: &mut Pilha) {
        match &self.volume {
            Some(v) if v.available => p.por(BARRA, Some(Que::Volume), Cara::Barra { sinal: SOM, nome: "Volume".into(), valor: v.percent, mudo: v.muted }),
            Some(v) => p.aviso(v.message.clone()),
            None => p.aviso("Lendo o som…"),
        }
    }

    fn inicio(&self, p: &mut Pilha) {
        self.volume(p);
        p.por(LINHA, Some(Que::Abrir(Pagina::Som)), Cara::Linha { sinal: "\u{E7F5}", nome: "Saída e programas".into(), detalhe: self.da_saida(), chave: None, fim: SEGUE, armada: false });
        match &self.telas {
            None => p.aviso("Perguntando o brilho às telas…"),
            Some(v) if v.is_empty() => p.aviso("Nenhuma tela deixa mudar o brilho por aqui"),
            Some(v) => v.iter().for_each(|t| p.por(BARRA, Some(Que::Brilho(t.id.clone())), Cara::Barra { sinal: "\u{E706}", nome: t.nome.clone(), valor: t.brilho, mudo: false })),
        }
        let (chave, detalhe) = self.do_wifi();
        p.por(LINHA, Some(Que::Abrir(Pagina::Rede)), Cara::Linha { sinal: "\u{E701}", nome: "Wi-Fi".into(), detalhe, chave, fim: SEGUE, armada: self.armada(&Que::Wifi) });
        let (chave, detalhe) = self.do_bluetooth();
        p.por(LINHA, Some(Que::Abrir(Pagina::Bluetooth)), Cara::Linha { sinal: "\u{E702}", nome: "Bluetooth".into(), detalhe, chave, fim: SEGUE, armada: self.armada(&Que::Bluetooth) });
        p.y += 6.;
        let w = (LARGURA - 2. * BEIRA) / 4.;
        for (i, (sinal, nome)) in ENERGIA.into_iter().enumerate() {
            let que = Que::Energia(i);
            let armado = self.armada(&que);
            p.v.push(Peca { r: rect(BEIRA + w * i as f32, p.y, w, 54.), que: Some(que), cara: Cara::Botao { sinal, nome: if armado { "De novo".into() } else { nome.into() }, armado } });
        }
    }

    fn som(&self, p: &mut Pilha) {
        self.volume(p);
        p.titulo("Saída");
        for s in &self.saidas {
            p.por(40., Some(Que::Saida(s.id.clone())), Cara::Linha { sinal: "\u{E7F5}", nome: s.name.clone(), detalhe: String::new(), chave: None, fim: if s.console { CERTO } else { "" }, armada: false });
        }
        p.titulo("Programas");
        match &self.programas {
            None => p.aviso("Lendo os programas com som…"),
            Some(v) if v.is_empty() => p.aviso("Nenhum programa com o som aberto"),
            Some(v) => v.iter().for_each(|a| p.por(BARRA, Some(Que::Programa(a.exe.clone())), Cara::Barra { sinal: SOM, nome: if a.tocando { format!("{}  ·  tocando", a.nome) } else { a.nome.clone() }, valor: a.volume, mudo: a.mudo })),
        }
    }

    fn redes(&self, p: &mut Pilha) {
        let (chave, detalhe) = self.do_wifi();
        p.por(LINHA, Some(Que::Wifi), Cara::Linha { sinal: "\u{E701}", nome: "Wi-Fi".into(), detalhe, chave, fim: "", armada: self.armada(&Que::Wifi) });
        let Some(r) = self.rede.as_ref().filter(|r| r.radio.ligado) else { return };
        p.titulo("Redes por perto");
        if r.redes.is_empty() {
            p.aviso("Procurando…");
        }
        for n in &r.redes {
            let que = Que::Rede(n.ssid.clone());
            let armada = self.armada(&que);
            let detalhe = match () {
                _ if armada => "De novo para sair desta rede",
                _ if n.connected => "Conectada",
                _ if !n.supported() => "Entre por ela uma vez nas Configurações do Windows",
                _ if n.needs_password() => "Pede senha",
                _ if n.profile.is_empty() => "Aberta, sem senha",
                _ => "Conhecida",
            };
            p.por(LINHA, Some(que), Cara::Linha { sinal: sinal_da_rede(n.signal), nome: n.name.clone(), detalhe: detalhe.into(), chave: None, fim: if n.connected { CERTO } else { "" }, armada });
        }
    }

    fn aparelhos(&self, p: &mut Pilha) {
        let (chave, detalhe) = self.do_bluetooth();
        let armada = self.armada(&Que::Bluetooth);
        p.por(LINHA, Some(Que::Bluetooth), Cara::Linha { sinal: "\u{E702}", nome: "Bluetooth".into(), detalhe: if armada { "De novo: o que está conectado por ele cai".into() } else { detalhe }, chave, fim: "", armada });
        let Some(b) = self.bluetooth.as_ref().filter(|b| b.ligado == Some(true)) else { return };
        p.titulo("Aparelhos pareados");
        if b.aparelhos.is_empty() {
            p.aviso("Nenhum. Para parear um novo, use as Configurações do Windows");
        }
        for a in &b.aparelhos {
            let detalhe = match (a.conectado, a.pode()) {
                (true, Pode::Desconectar) => "Conectado  ·  A desconecta",
                (true, _) => "Conectado  ·  só ele mesmo se desliga",
                (false, Pode::Conectar) => "Pareado  ·  A conecta",
                (false, _) => "Pareado  ·  ligue-o, e ele se conecta sozinho",
            };
            p.por(LINHA, Some(Que::Aparelho(a.id.clone())), Cara::Linha { sinal: sinal_do_aparelho(a.tipo), nome: a.nome.clone(), detalhe: detalhe.into(), chave: None, fim: if a.conectado { CERTO } else { "" }, armada: false });
        }
    }

    /// O valor de uma barra, para mexer nele.
    fn valor(&mut self, q: &Que) -> Option<&mut u8> {
        match q {
            Que::Volume => self.volume.as_mut().filter(|v| v.available).map(|v| &mut v.percent),
            Que::Brilho(id) => self.telas.as_mut()?.iter_mut().find(|t| t.id == *id).map(|t| &mut t.brilho),
            Que::Programa(e) => self.programas.as_mut()?.iter_mut().find(|p| p.exe == *e).map(|p| &mut p.volume),
            _ => None,
        }
    }
    fn mudo(&mut self, q: &Que) -> Option<&mut bool> {
        match q {
            Que::Volume => self.volume.as_mut().filter(|v| v.available).map(|v| &mut v.muted),
            Que::Programa(e) => self.programas.as_mut()?.iter_mut().find(|p| p.exe == *e).map(|p| &mut p.mudo),
            _ => None,
        }
    }
}

/// As peças à vista a partir da `topo`, já no lugar, e se há mais depois delas. `cabe`: até onde vai a lista.
fn a_vista(v: &[Peca], topo: usize, cabe: f32) -> (Vec<Peca>, bool) {
    let Some(sobe) = v.get(topo).map(|p| p.r.y - TOPO) else { return (Vec::new(), false) };
    let fora = v[topo..].iter().position(|p| p.r.bottom() - sobe > cabe).map_or(v.len(), |n| n + topo);
    (v[topo..fora].iter().map(|p| Peca { r: p.r.offset(0., -sobe), ..p.clone() }).collect(), fora < v.len())
}

/// O vizinho de quem está em foco, para um lado: o da linha de baixo mais perto, ou o do lado na mesma linha.
fn vizinho(v: &[Peca], de: usize, dx: i32, dy: i32) -> usize {
    let a = v[de].r;
    let alvos = v.iter().enumerate().filter(|(_, p)| p.que.is_some());
    let longe = |p: &Peca| ((p.r.y - a.y).abs() * 1000. + (p.r.cx() - a.cx()).abs()) as i32;
    alvos
        .filter(|(_, p)| if dy != 0 { (p.r.y - a.y) * dy as f32 > 1. } else { p.r.y == a.y && (p.r.x - a.x) * dx as f32 > 1. })
        .min_by_key(|(_, p)| longe(p))
        .map_or(de, |(i, _)| i)
}

/* ---------------- o painel ---------------- */

/// Tudo o que se vê.
#[derive(Clone, Debug, PartialEq)]
struct Cena {
    titulo: &'static str,
    volta: bool,
    bateria: Option<Bateria>,
    pecas: Vec<Peca>,
    mais: bool,
    pe: String,
    altura: f32,
}

struct Painel {
    c: Casca,
    e: Estado,
    pc: Option<Threads>,
    som: Option<Service>,
    /// A maior altura que cabe nesta tela.
    maior: f32,
    foco: Option<Que>,
    topo: usize,
    sobre: Option<(Que, Parte)>,
    apertou: Option<(Que, Parte)>,
    /// A barra que se mexeu por último, e quando.
    mexida: Option<(Que, Instant)>,
    /// O som que o PC contou enquanto se mexia nele.
    depois: Option<Snapshot>,
    /// O volume que não coube na fila de `system_audio`.
    falta: Option<u8>,
    controle: bool,
    recado: String,
    pintada: Option<Cena>,
    pinturas: usize,
    volta: usize,
    aberto_em: Instant,
}

thread_local! {
    static PAINEL: RefCell<Option<Painel>> = const { RefCell::new(None) };
}

fn com<T>(f: impl FnOnce(&mut Painel) -> T) -> Option<T> {
    PAINEL.with(|p| p.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn aberto() -> bool {
    ABERTO.load(Ordering::Acquire) != 0
}

/// Esta janela é a do painel aberto? De qualquer thread.
pub fn e_ele(h: usize) -> bool {
    h != 0 && ABERTO.load(Ordering::Acquire) == h
}

/// Aberto pela barra desta tela?
pub fn na_tela(tela: isize) -> bool {
    aberto() && PAINEL.with(|p| p.try_borrow().is_ok_and(|p| p.as_ref().is_some_and(|p| p.c.ancora.tela == tela)))
}

/// O controle está digitando a senha (ou vai já)?
pub fn digitando() -> bool {
    TECLADO.load(Ordering::Acquire) != 0
}

/// A senha pediu o teclado da área de trabalho? Uma vez por pedido, com o lugar do campo: o teclado não o cobre.
pub fn teclado_pedido() -> Option<RECT> {
    TECLADO.compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire).ok()?;
    let mut r = RECT::default();
    unsafe { GetWindowRect(HWND(ABERTO.load(Ordering::Acquire) as *mut _), &mut r) }.ok()?;
    Some(r)
}

pub fn teclado_esta(aberto: bool) {
    if !aberto && TECLADO.compare_exchange(2, 0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
        TECLADO_FECHOU.store(relogio(), Ordering::Release);
    }
}

fn relogio() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// Abre acima da barra; se estava aberto, fecha. `ensaio`: lê o PC de verdade e não muda nada nele. `false`: sem o
/// compositor não há painel.
pub fn abrir(ancora: Ancora, ensaio: bool) -> bool {
    abrir_com(ancora, || Pc::este(ensaio))
}

fn abrir_com(ancora: Ancora, pc: impl FnOnce() -> Pc) -> bool {
    if aberto() {
        fechar();
        return true;
    }
    encerrar();
    let vez = VEZ.fetch_add(1, Ordering::AcqRel) + 1;
    CHEGARAM.lock().unwrap_or_else(|e| e.into_inner()).clear();
    TECLADO.store(0, Ordering::Release);
    let p = match unsafe { Painel::novo(ancora) } {
        Ok(p) => p,
        Err(e) => {
            eprintln!("painel rápido: não montou ({e})");
            return false;
        }
    };
    let h = p.c.hwnd;
    PAINEL.with(|c| *c.borrow_mut() = Some(p));
    ABERTO.store(h.0 as usize, Ordering::Release);
    // Fora do empréstimo: o Windows responde a estes chamando a janela.
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        com(|p| p.c.entrar());
        tomar(h);
    }
    // Só agora: a janela já está a caminho da tela, e quem lê conta a ela.
    let pc = pc();
    let som = Service::start(h, pc.ensaio).inspect_err(|e| eprintln!("painel rápido: sem o som ({e})")).ok();
    let threads = Threads::ligar(pc, move |v| entregar(vez, v));
    com(|p| (p.som, p.pc) = (som, Some(threads)));
    crate::barra_console::repintar_todas();
    true
}

fn entregar(vez: u64, v: Volta) {
    let mut c = CHEGARAM.lock().unwrap_or_else(|e| e.into_inner());
    if VEZ.load(Ordering::Acquire) != vez {
        return;
    }
    // Duas leituras da mesma coisa à espera: só a nova interessa.
    if !matches!(v, Volta::Recado(_)) {
        c.retain(|a| std::mem::discriminant(a) != std::mem::discriminant(&v));
    }
    c.push(v);
    drop(c);
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), CHEGOU, WPARAM(0), LPARAM(0));
        }
    }
}

/// Fecha e devolve a frente a quem estava com ela.
pub fn fechar() {
    if let Some((h, volta)) = sumir() {
        unsafe { devolver(h, volta) };
    }
}

fn sumir() -> Option<(HWND, usize)> {
    let era = ABERTO.swap(0, Ordering::AcqRel);
    if era == 0 {
        return None;
    }
    let r = com(|p| {
        // Sem as pontas, as threads acabam. A senha não espera a janela sair.
        (p.pc, p.som) = (None, None);
        p.e.senha.zeroize();
        p.c.sair(RELOGIO_DO_FIM);
        (p.c.hwnd, p.volta)
    });
    if r.is_none() {
        // No meio de outra coisa: `vigiar` fecha na próxima volta.
        ABERTO.store(era, Ordering::Release);
    } else {
        TECLADO.store(0, Ordering::Release);
    }
    crate::barra_console::repintar_todas();
    r
}

/// Solta tudo. A janela sai fora do empréstimo: o Windows a chama ao destruí-la.
fn encerrar() {
    if let Some(p) = PAINEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take())) {
        let h = p.c.hwnd;
        drop(p);
        unsafe { desfazer(h) };
    }
}

/// Algumas vezes por segundo: a frente foi para outro lugar sem a janela ser avisada?
pub fn vigiar() {
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 && unsafe { GetForegroundWindow() }.0 as usize != h && com(|p| p.aberto_em.elapsed() > FOLGA_DA_FRENTE).unwrap_or(false) {
        fechar();
    }
}

pub fn destruir() {
    ABERTO.store(0, Ordering::Release);
    encerrar();
}

/// O que os botões do controle fazem em quem está em foco.
fn dica(pagina: Pagina, foco: Option<&Que>) -> &'static str {
    match (pagina, foco) {
        (_, Some(Que::Volume | Que::Programa(_))) => "Lados: volume   A: mudo   B: voltar",
        (_, Some(Que::Brilho(_))) => "Lados: brilho   B: voltar",
        (_, Some(Que::Abrir(Pagina::Rede | Pagina::Bluetooth))) => "A: abrir   X: ligar ou desligar   B: voltar",
        (Pagina::Senha, _) => "A: escrever ou conectar   B: voltar",
        _ => "A: escolher   B: voltar",
    }
}

impl Painel {
    unsafe fn novo(ancora: Ancora) -> Result<Painel> {
        let volta = ancora.volta;
        let k = (ancora.faixa.bottom - ancora.faixa.top) as f32 / crate::barra_vidro::ALTURA;
        let maior = ((ancora.faixa.top - ancora.tudo.top) as f32 / k - 20.).clamp(TOPO + BARRA + RODAPE, ALTO_MAIOR);
        let planta = Planta { largura: LARGURA, altura: maior, classe: w!("matrix-rapido"), titulo: w!("Painel rápido do Matrix"), ouvir: Some(procedimento) };
        let mut p = Painel {
            c: Casca::nova(ancora, &planta)?,
            e: Estado { bateria: crate::bloqueio::energia::bateria(), senha: Zeroizing::new(String::with_capacity(SENHA_MAIOR * 4)), ..Default::default() },
            pc: None,
            som: None,
            maior,
            foco: None,
            topo: 0,
            sobre: None,
            apertou: None,
            mexida: None,
            depois: None,
            falta: None,
            controle: crate::mouse_controle::controle_em_uso(),
            recado: String::new(),
            pintada: None,
            pinturas: 0,
            volta,
            aberto_em: Instant::now(),
        };
        p.repintar();
        Ok(p)
    }

    /// Até onde vai a lista, na folha.
    fn cabe(&self) -> f32 {
        self.maior - RODAPE
    }

    fn em_foco(&self, v: &[Peca]) -> Option<usize> {
        let dele = self.foco.as_ref().and_then(|f| v.iter().position(|p| p.que.as_ref() == Some(f)));
        dele.or_else(|| v.iter().position(|p| p.que.is_some()))
    }

    fn cena(&mut self) -> Cena {
        let v = self.e.pecas();
        // A rolagem não passa do fim, e com o controle não perde o foco de vista.
        let ultimo = v.last().map_or(0., |p| p.r.bottom());
        let fim = v.iter().position(|p| ultimo - (p.r.y - TOPO) <= self.cabe()).unwrap_or(0);
        self.topo = self.topo.min(fim);
        if let Some(f) = self.em_foco(&v).filter(|_| self.controle) {
            // Subindo até o primeiro em que se mexe, o título de cima vem junto.
            let primeiro = v[..f].iter().all(|p| p.que.is_none());
            self.topo = self.topo.min(if primeiro { 0 } else { f });
            while v[f].r.bottom() - (v[self.topo].r.y - TOPO) > self.cabe() && self.topo < f {
                self.topo += 1;
            }
        }
        let (pecas, mais) = a_vista(&v, self.topo, self.cabe());
        Cena {
            titulo: self.e.titulo(),
            volta: self.e.pagina != Pagina::Inicio,
            bateria: self.e.bateria,
            altura: pecas.last().map_or(TOPO, |p| p.r.bottom()) + RODAPE,
            pe: match self.recado.as_str() {
                "" if self.controle => dica(self.e.pagina, self.em_foco(&v).and_then(|i| v[i].que.as_ref())).into(),
                r => r.into(),
            },
            mais: mais || self.topo > 0,
            pecas,
        }
    }

    fn repintar(&mut self) {
        let c = self.cena();
        if self.pintada.as_ref() != Some(&c) || self.c.folha.stale() {
            match self.pintar(&c) {
                Ok(()) => {
                    self.pintada = Some(c);
                    self.pinturas += 1;
                }
                Err(e) => eprintln!("painel rápido: não pintou ({e})"),
            }
        }
        self.acender();
    }

    fn em_pontos(&self, r: Rect) -> Rect {
        let k = self.c.k;
        rect(r.x * k, r.y * k, r.w * k, r.h * k)
    }

    const VOLTAR: Rect = rect(10., 8., 30., 30.);

    fn pintar(&self, cena: &Cena) -> Result<()> {
        let (c, k) = (&self.c, self.c.k);
        let (cores, f) = (c.ancora.cores, &c.fontes);
        let l = c.lugar(cena.altura);
        let q = |r: Rect| self.em_pontos(r);
        let acento = cores.acento;
        let perigo = rgb(0xff4d45);
        c.pintar(l, |p| {
            let letra = |f: HFONT, s: &str, r: Rect, cor: Color, meio: bool| c.letra(p, f, s, q(r), cor, meio);
            let direita = |f: HFONT, s: &str, r: Rect, cor: Color| {
                let r = q(r);
                if let Some(b) = escrever_assim(f, s, r.w as i32, r.h as i32, cor, DT_VCENTER | DT_SINGLELINE | DT_RIGHT) {
                    p.image_at(&b, r.x.round(), r.y.round());
                }
            };
            if cena.volta {
                letra(f.sinal_maior, "\u{E72B}", Self::VOLTAR, cores.texto, true);
            }
            letra(f.normal, cena.titulo, rect(if cena.volta { 46. } else { 18. }, 8., 220., 30.), cores.texto, false);
            if let Some(b) = cena.bateria {
                direita(f.pequena, &format!("{}%{}", b.cento, if b.na_tomada { "  ·  na tomada" } else { "" }), rect(180., 8., LARGURA - 180. - 46., 30.), cores.texto);
                // Dez desenhos, do vazio ao cheio.
                let n = b.cento as u32 / 10;
                let s = char::from_u32(if n >= 10 { if b.na_tomada { 0xE83E } else { 0xE83F } } else { (if b.na_tomada { 0xE85A } else { 0xE850 }) + n }).unwrap_or(' ');
                letra(f.sinal_maior, &s.to_string(), rect(LARGURA - 42., 8., 26., 30.), if b.cento <= 15 && !b.na_tomada { perigo } else { cores.texto }, true);
            }
            for x in &cena.pecas {
                let r = x.r;
                match &x.cara {
                    Cara::Titulo(s) => letra(f.pequena, s, rect(r.x + 10., r.y + 6., r.w - 20., r.h - 6.), cores.fraco, false),
                    Cara::Aviso(s) => {
                        let a = q(rect(r.x + 10., r.y + 5., r.w - 20., r.h - 6.));
                        if let Some(b) = escrever_assim(f.pequena, s, a.w as i32, a.h as i32, cores.fraco, DT_WORDBREAK | DT_LEFT) {
                            p.image_at(&b, a.x.round(), a.y.round());
                        }
                    }
                    Cara::Barra { sinal, nome, valor, mudo } => {
                        letra(f.pequena, nome, rect(r.x + 10., r.y + 4., r.w - 20., 18.), cores.fraco, false);
                        letra(f.sinal_maior, if *mudo { "\u{E74F}" } else { sinal }, x.mudo(), if *mudo { perigo } else { cores.texto }, true);
                        let t = x.trilho();
                        let forca = if *mudo { 0.4 } else { 1. };
                        let fio = rect(t.x, t.cy() - 2.5, t.w, 5.);
                        p.fill(q(fio), 2.5 * k, Color::WHITE.alpha(0.18));
                        let ate = t.w * *valor as f32 / 100.;
                        p.fill(q(rect(t.x, fio.y, ate.max(5.), 5.)), 2.5 * k, acento.alpha(forca));
                        p.fill(q(rect(t.x + (ate - 8.).clamp(0., t.w - 16.), t.cy() - 8., 16., 16.)), 8. * k, Color::WHITE.alpha(0.55 + 0.45 * forca));
                        direita(f.normal, &format!("{valor}%"), rect(r.right() - 58., t.y, 48., t.h), cores.texto);
                    }
                    Cara::Linha { sinal, nome, detalhe, fim, chave, armada } => {
                        if *armada {
                            p.fill(q(r.inset(0., 2.)), 12. * k, perigo.alpha(0.24));
                        }
                        letra(f.sinal_maior, sinal, rect(r.x + 5., r.y, 32., r.h), cores.texto, true);
                        let mut fundo = r.right() - 10.;
                        if !fim.is_empty() {
                            letra(f.sinal, fim, rect(r.right() - 32., r.y, 24., r.h), if *fim == CERTO { acento } else { cores.fraco }, true);
                            fundo -= 26.;
                        }
                        if let (Some(ligada), Some(c)) = (chave, x.chave()) {
                            if *ligada {
                                p.fill(q(c), 11. * k, acento);
                            } else {
                                p.stroke(q(c), 11. * k, 1.5 * k, cores.fraco);
                            }
                            let bola = rect(if *ligada { c.right() - 18. } else { c.x + 4. }, c.y + 4., 14., 14.);
                            p.fill(q(bola), 7. * k, if *ligada { Color::BLACK.alpha(0.85) } else { cores.texto });
                            fundo = c.x - 8.;
                        }
                        let (x0, w) = (r.x + 44., fundo - r.x - 44.);
                        if detalhe.is_empty() {
                            letra(f.normal, nome, rect(x0, r.y, w, r.h), cores.texto, false);
                        } else {
                            letra(f.normal, nome, rect(x0, r.y + 4., w, 21.), cores.texto, false);
                            letra(f.pequena, detalhe, rect(x0, r.y + 24., w, 18.), cores.fraco, false);
                        }
                    }
                    Cara::Botao { sinal, nome, armado } => {
                        let a = r.inset(3., 3.);
                        p.fill(q(a), 12. * k, if *armado { perigo.alpha(0.5) } else { Color::WHITE.alpha(0.08) });
                        if r.w > 200. {
                            letra(f.normal, nome, a, cores.texto, true);
                        } else {
                            letra(f.sinal_maior, sinal, rect(a.x, a.y + 5., a.w, 22.), cores.texto, true);
                            letra(f.pequena, nome, rect(a.x, a.y + 27., a.w, 18.), cores.texto, true);
                        }
                    }
                    Cara::Senha { letras } => {
                        let a = r.inset(3., 3.);
                        p.fill(q(a), 12. * k, Color::BLACK.alpha(0.3));
                        p.stroke(q(a), 12. * k, 1. * k, Color::WHITE.alpha(0.24));
                        let dentro = rect(a.x + 14., a.y, a.w - 28., a.h);
                        if *letras == 0 {
                            letra(f.normal, "Senha", dentro, cores.fraco, false);
                        } else {
                            // As últimas, quando não cabem todas: é onde se está digitando.
                            letra(f.normal, &"●".repeat((*letras).min(24)), dentro, cores.texto, false);
                        }
                    }
                }
            }
            if cena.mais {
                letra(f.sinal, "\u{E70D}", rect(LARGURA - 40., cena.altura - RODAPE, 24., RODAPE - 8.), cores.fraco, true);
            }
            letra(f.pequena, &cena.pe, rect(18., cena.altura - RODAPE + 2., LARGURA - 60., RODAPE - 10.), cores.texto.alpha(0.78), false);
        })
    }

    /// O painel na janela, do último desenho.
    fn lugar(&self) -> Rect {
        self.c.lugar(self.pintada.as_ref().map_or(self.maior, |c| c.altura))
    }

    /// Este ponto da janela, na folha e nas unidades da barra.
    fn na_folha(&self, p: (f32, f32)) -> (f32, f32) {
        let l = self.lugar();
        ((p.0 - l.x) / self.c.k, (p.1 - l.y) / self.c.k)
    }

    fn em(&self, p: (f32, f32)) -> Option<(Que, Parte)> {
        let (p, c) = (self.na_folha(p), self.pintada.as_ref()?);
        if c.volta && dentro(&Self::VOLTAR, p) {
            return Some((Que::Voltar, Parte::Tudo));
        }
        let x = c.pecas.iter().find(|x| x.que.is_some() && dentro(&x.r, p))?;
        Some((x.que.clone()?, x.parte(p)))
    }

    fn quadro(&self, q: &Que) -> Option<Rect> {
        let c = self.pintada.as_ref()?;
        let r = if *q == Que::Voltar { Self::VOLTAR } else { c.pecas.iter().find(|x| x.que.as_ref() == Some(q))?.r.inset(0., 2.) };
        let (l, r) = (self.lugar(), self.em_pontos(r));
        Some(rect(r.x + l.x, r.y + l.y, r.w, r.h))
    }

    fn acender(&mut self) {
        let sobre = self.sobre.as_ref().filter(|_| !self.controle).and_then(|o| self.quadro(&o.0));
        let foco = self.controle.then(|| {
            let v = &self.pintada.as_ref()?.pecas;
            let q = v[self.em_foco(v)?].que.clone()?;
            self.quadro(&q)
        });
        self.c.acender(sobre, foco.flatten());
    }

    /* ---- mexer ---- */

    fn pedir<T>(&mut self, qual: impl Fn(&Threads) -> &Option<Sender<T>>, o_que: T) {
        if self.pc.as_ref().and_then(|t| qual(t).as_ref()).is_none_or(|t| t.send(o_que).is_err()) {
            self.recado = "Não deu para pedir agora".into();
        }
    }

    fn ir(&mut self, p: Pagina) {
        let era = std::mem::replace(&mut self.e.pagina, p);
        // Só a página à vista é relida de tempos em tempos.
        for (pagina, olhar) in [(era, false), (p, true)] {
            match pagina {
                Pagina::Som => self.pedir(|t| &t.som, DoSom::Olhar(olhar)),
                Pagina::Rede => self.pedir(|t| &t.rede, DaRede::Olhar(olhar)),
                Pagina::Bluetooth => self.pedir(|t| &t.bluetooth, DoBluetooth::Olhar(olhar)),
                Pagina::Inicio | Pagina::Senha => {}
            }
        }
        if era == Pagina::Senha {
            self.e.senha.zeroize();
            self.e.entrando = None;
            TECLADO.store(0, Ordering::Release);
        }
        // Voltando, o foco fica em quem abriu a página.
        self.foco = match (era, p) {
            (_, Pagina::Inicio) => Some(Que::Abrir(era)),
            _ => None,
        };
        (self.topo, self.sobre, self.e.armado) = (0, None, None);
        self.recado.clear();
    }

    /// O B e o Esc. `true`: fechar o painel.
    fn voltar(&mut self) -> bool {
        if self.e.armado.take().is_some() {
            self.recado.clear();
        } else {
            match self.e.pagina {
                Pagina::Inicio => return true,
                Pagina::Senha => self.ir(Pagina::Rede),
                _ => self.ir(Pagina::Inicio),
            }
        }
        self.repintar();
        false
    }

    /// O segundo aperto no mesmo lugar? O primeiro só arma, e diz o porquê.
    fn confirma(&mut self, q: &Que, por_que: &str) -> bool {
        match self.e.armado.take().filter(|a| a.0 == *q && a.1.elapsed() < ESQUECE) {
            Some(a) if a.1.elapsed() < SEM_QUERER => self.e.armado = Some(a),
            Some(_) => {
                self.recado.clear();
                return true;
            }
            None => {
                self.e.armado = Some((q.clone(), Instant::now()));
                self.recado = por_que.into();
            }
        }
        false
    }

    /// Uma barra vai para `v`.
    fn levar(&mut self, q: &Que, v: u8) {
        let Some(agora) = self.e.valor(q) else { return };
        let igual = *agora == v;
        *agora = v;
        self.mexida = Some((q.clone(), Instant::now()));
        unsafe { SetTimer(self.c.hwnd, RELOGIO_ASSENTOU, ASSENTA.as_millis() as u32 + 30, None) };
        if igual {
            return;
        }
        self.recado.clear();
        match q {
            Que::Volume => self.mandar_volume(v),
            Que::Programa(e) => self.pedir(|t| &t.som, DoSom::Volume(e.clone(), v)),
            Que::Brilho(id) => self.pedir(|t| &t.brilho, DoBrilho(id.clone(), v)),
            _ => {}
        }
        // Quem mexe no volume quer ouvir.
        if self.e.mudo(q).is_some_and(|m| *m) {
            self.calar(q);
        }
    }

    fn mandar_volume(&mut self, v: u8) {
        let foi = self.som.as_ref().is_some_and(|s| s.send(system_audio::Command::Set(v)));
        // A fila cheia se esvazia num instante, e o último valor é o que importa.
        self.falta = (!foi).then_some(v);
    }

    fn calar(&mut self, q: &Que) {
        let Some(m) = self.e.mudo(q) else { return };
        *m = !*m;
        let m = *m;
        match q {
            Que::Volume => {
                if !self.som.as_ref().is_some_and(|s| s.send(system_audio::Command::Mute)) {
                    self.recado = "Não deu para pedir agora".into();
                }
            }
            Que::Programa(e) => self.pedir(|t| &t.som, DoSom::Mudo(e.clone(), m)),
            _ => {}
        }
        self.mexida = Some((q.clone(), Instant::now()));
        unsafe { SetTimer(self.c.hwnd, RELOGIO_ASSENTOU, ASSENTA.as_millis() as u32 + 30, None) };
    }

    fn mexendo(&self, q: &Que) -> bool {
        self.mexida.as_ref().is_some_and(|m| m.0 == *q && m.1.elapsed() < ASSENTA)
    }

    /// O direcional e as setas.
    fn andar(&mut self, dx: i32, dy: i32) {
        let vinha = std::mem::replace(&mut self.controle, true);
        let v = self.e.pecas();
        let Some(de) = self.em_foco(&v) else { return };
        if vinha || self.foco.is_some() {
            let q = v[de].que.clone();
            match (&v[de].cara, q) {
                (Cara::Barra { valor, .. }, Some(q)) if dx != 0 => {
                    let passo = if matches!(q, Que::Brilho(_)) { PASSO_DO_BRILHO } else { PASSO_DO_SOM };
                    self.levar(&q, (*valor as i32 + dx * passo).clamp(0, 100) as u8);
                    self.foco = Some(q);
                }
                _ => {
                    self.foco = v[vizinho(&v, de, dx, dy)].que.clone();
                    self.desarmar();
                }
            }
        } else {
            self.foco = v[de].que.clone();
        }
        self.repintar();
    }

    fn desarmar(&mut self) {
        self.e.armado = None;
        self.recado.clear();
    }

    fn ligar_wifi(&mut self) {
        let Some(r) = self.e.rede.as_ref().map(|r| r.radio).filter(|r| r.tem && !r.travado) else { return };
        let em_uso = r.ligado && self.e.rede.as_ref().is_some_and(|r| r.redes.iter().any(|n| n.connected));
        if !em_uso || self.confirma(&Que::Wifi, "De novo para desligar: a rede em uso cai") {
            self.recado = if r.ligado { "Desligando o Wi-Fi…" } else { "Ligando o Wi-Fi…" }.into();
            self.pedir(|t| &t.rede, DaRede::Ligar(!r.ligado));
        }
    }

    fn ligar_bluetooth(&mut self) {
        let Some(b) = &self.e.bluetooth else { return };
        let Some(ligado) = b.ligado else { return };
        let em_uso = ligado && b.aparelhos.iter().any(|a| a.conectado);
        if !em_uso || self.confirma(&Que::Bluetooth, "De novo para desligar: o que está conectado cai") {
            self.recado = if ligado { "Desligando o Bluetooth…" } else { "Ligando o Bluetooth…" }.into();
            self.pedir(|t| &t.bluetooth, DoBluetooth::Ligar(!ligado));
        }
    }

    /// O A, o Enter ou o clique. O que o laço deve fazer, se algo: aí o painel fecha.
    fn usar(&mut self, q: Que, parte: Parte) -> Option<Acao> {
        self.foco = Some(q.clone());
        if self.e.armado.as_ref().is_some_and(|a| a.0 != q && !matches!((&a.0, &q), (Que::Wifi, Que::Abrir(Pagina::Rede)) | (Que::Bluetooth, Que::Abrir(Pagina::Bluetooth)))) {
            self.desarmar();
        }
        match q {
            Que::Voltar => drop(self.voltar()),
            Que::Volume | Que::Programa(_) if self.controle || parte == Parte::Mudo => self.calar(&q),
            Que::Volume | Que::Programa(_) | Que::Brilho(_) => {}
            Que::Abrir(Pagina::Rede) if parte == Parte::Chave => self.ligar_wifi(),
            Que::Abrir(Pagina::Bluetooth) if parte == Parte::Chave => self.ligar_bluetooth(),
            Que::Abrir(p) => self.ir(p),
            Que::Wifi => self.ligar_wifi(),
            Que::Bluetooth => self.ligar_bluetooth(),
            Que::Saida(id) => {
                if !self.e.saidas.iter().any(|s| s.id == id && s.console && s.media) {
                    self.recado = "Trocando a saída…".into();
                    self.pedir(|t| &t.som, DoSom::Saida(id));
                }
            }
            Que::Rede(ssid) => self.usar_rede(ssid),
            Que::Aparelho(id) => {
                let a = self.e.bluetooth.as_ref().and_then(|b| b.aparelhos.iter().find(|a| a.id == id)).cloned();
                if let Some(a) = a {
                    self.usar_aparelho(a);
                }
            }
            Que::Senha => {
                if self.controle {
                    let _ = TECLADO.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
                }
            }
            Que::Conectar => self.entrar_na_rede(),
            Que::Energia(i) => {
                let pode = i < 2 || self.confirma(&Que::Energia(i), if i == 2 { "De novo para reiniciar. Salve o que estiver aberto" } else { "De novo para desligar. Salve o que estiver aberto" });
                if pode {
                    return Some([Acao::Bloquear, Acao::Energia(PowerAction::Repouso), Acao::Energia(PowerAction::Restart), Acao::Energia(PowerAction::Shutdown)][i.min(3)].clone());
                }
            }
        }
        self.repintar();
        None
    }

    fn usar_rede(&mut self, ssid: Vec<u8>) {
        let Some(n) = self.e.rede.as_ref().and_then(|r| r.redes.iter().find(|n| n.ssid == ssid)).cloned() else { return };
        if n.connected {
            if self.confirma(&Que::Rede(ssid), "De novo para sair desta rede") {
                self.recado = format!("Saindo de {}…", n.name);
                self.pedir(|t| &t.rede, DaRede::Desconectar(n));
            }
        } else if !n.supported() {
            self.recado = "O Matrix não sabe entrar neste tipo de rede. Use o Windows uma vez".into();
        } else if n.needs_password() {
            self.ir(Pagina::Senha);
            self.e.entrando = Some(n);
            if self.controle {
                let _ = TECLADO.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
            }
        } else {
            self.recado = format!("Conectando a {}…", n.name);
            self.pedir(|t| &t.rede, DaRede::Conectar(n, Zeroizing::new(String::new())));
        }
    }

    fn entrar_na_rede(&mut self) {
        if !(8..=SENHA_MAIOR).contains(&self.e.senha.len()) {
            self.recado = "A senha do Wi-Fi tem de 8 a 63 letras".into();
            return;
        }
        let Some(n) = self.e.entrando.clone() else { return };
        let senha = self.e.senha.clone();
        self.ir(Pagina::Rede);
        self.recado = format!("Conectando a {}…", n.name);
        self.pedir(|t| &t.rede, DaRede::Conectar(n, senha));
    }

    fn usar_aparelho(&mut self, a: Aparelho) {
        match a.pode() {
            Pode::Nada(por_que) => self.recado = por_que.into(),
            pode => {
                let quer = pode == Pode::Conectar;
                self.recado = if quer { format!("Chamando {}…", a.nome) } else { format!("Desconectando {}…", a.nome) };
                self.pedir(|t| &t.bluetooth, DoBluetooth::Conectar(a, quer));
            }
        }
    }

    fn digitar(&mut self, c: char) {
        if self.e.pagina != Pagina::Senha {
            return;
        }
        match c {
            '\u{8}' => drop(self.e.senha.pop()),
            '\u{7f}' => self.e.senha.zeroize(),
            c if !c.is_control() && self.e.senha.len() + c.len_utf8() <= SENHA_MAIOR => self.e.senha.push(c),
            _ => return,
        }
        self.recado.clear();
        self.repintar();
    }

    /* ---- o que chega ---- */

    fn chegou(&mut self) {
        let novas = std::mem::take(&mut *CHEGARAM.lock().unwrap_or_else(|e| e.into_inner()));
        for v in novas {
            match v {
                Volta::Saidas(v) => self.e.saidas = v,
                Volta::Programas(mut v) => {
                    // Quem está sendo mexido fica como a pessoa pôs.
                    for a in &mut v {
                        let q = Que::Programa(a.exe.clone());
                        if self.mexendo(&q) {
                            a.volume = self.e.valor(&q).map_or(a.volume, |x| *x);
                            a.mudo = self.e.mudo(&q).map_or(a.mudo, |x| *x);
                        }
                    }
                    self.e.programas = Some(v);
                }
                Volta::Rede(r) => self.e.rede = Some(r),
                Volta::Bluetooth(b) => self.e.bluetooth = Some(b),
                Volta::Brilho(v) => self.e.telas = Some(v),
                Volta::Recado(Ok(s)) if s.is_empty() => self.recado.clear(),
                Volta::Recado(Ok(s) | Err(s)) => self.recado = s,
            }
        }
        self.repintar();
    }

    fn chegou_o_som(&mut self) {
        let Some(s) = self.som.as_ref().and_then(Service::take) else { return };
        if self.mexendo(&Que::Volume) {
            self.depois = Some(s);
        } else {
            self.ouvir(s);
        }
        self.repintar();
    }

    fn ouvir(&mut self, s: Snapshot) {
        if s.available && !s.message.is_empty() {
            self.recado = s.message.clone();
        }
        self.e.volume = Some(s);
    }

    fn assentou(&mut self) {
        unsafe {
            let _ = KillTimer(self.c.hwnd, RELOGIO_ASSENTOU);
        }
        if let Some(v) = self.falta.take() {
            self.mandar_volume(v);
        }
        if let Some(s) = self.depois.take() {
            self.ouvir(s);
        }
        self.repintar();
    }

    fn rolar(&mut self, passo: i32) {
        self.controle = false;
        self.topo = (self.topo as i32 + passo).max(0) as usize;
        self.repintar();
    }
}

/* ---------------- o controle ---------------- */

/// O que se fez vira fechar o painel e um pedido ao laço.
fn acabar(fecha: bool, a: Option<Acao>) -> Option<Acao> {
    if fecha || a.is_some() {
        fechar();
    }
    a
}

/// Um botão do controle com o painel aberto. Devolve o que o laço deve fazer.
pub fn entrada(kind: crate::input::Kind) -> Option<Acao> {
    use crate::input::{Direction, Kind};
    crate::mouse_controle::anotar_uso();
    // O teclado está com os botões, ou acabou de fechar com este mesmo aperto.
    if digitando() || relogio().saturating_sub(TECLADO_FECHOU.load(Ordering::Acquire)) < 200 {
        return None;
    }
    crate::barra_console::marcar_controle();
    let (fecha, acao) = com(|p| {
        let foco = |p: &Painel| {
            let v = p.e.pecas();
            p.em_foco(&v).and_then(|i| v[i].que.clone())
        };
        match kind {
            Kind::Move(Direction::Up) => p.andar(0, -1),
            Kind::Move(Direction::Down) => p.andar(0, 1),
            Kind::Move(Direction::Left) => p.andar(-1, 0),
            Kind::Move(Direction::Right) => p.andar(1, 0),
            Kind::Pagina(baixo) => (0..6).for_each(|_| p.andar(0, if baixo { 1 } else { -1 })),
            Kind::Accept => {
                p.controle = true;
                return (false, foco(p).and_then(|q| p.usar(q, Parte::Tudo)));
            }
            Kind::Alternate => {
                p.controle = true;
                if let Some(q) = foco(p).filter(|q| matches!(q, Que::Abrir(Pagina::Rede | Pagina::Bluetooth))) {
                    return (false, p.usar(q, Parte::Chave));
                }
            }
            Kind::Back => {
                p.controle = true;
                return (p.voltar(), None);
            }
            _ => {}
        }
        (false, None)
    })?;
    acabar(fecha, acao)
}

/* ---------------- o mouse e o teclado ---------------- */

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_HOTKEY => crate::barra_console::atalho_da_frente(h, wp.0),
        // Um clique fora, um Alt+Tab, a tecla Windows: a frente já é de outro.
        WM_ACTIVATE => {
            if wp.0 & 0xffff == WA_INACTIVE as usize {
                sumir();
            }
            return DefWindowProcW(h, m, wp, lp);
        }
        WM_CLOSE => fechar(),
        WM_KEYDOWN => {
            let repetida = lp.0 >> 30 & 1 == 1;
            let r = com(|p| {
                let na_senha = p.e.pagina == Pagina::Senha;
                match VIRTUAL_KEY(wp.0 as u16) {
                    VK_UP => p.andar(0, -1),
                    VK_DOWN => p.andar(0, 1),
                    VK_LEFT if !na_senha => p.andar(-1, 0),
                    VK_RIGHT if !na_senha => p.andar(1, 0),
                    VK_ESCAPE => return (p.voltar(), None),
                    VK_RETURN if na_senha && !repetida => {
                        p.entrar_na_rede();
                        p.repintar();
                    }
                    k @ (VK_RETURN | VK_SPACE) if !repetida && !(na_senha && k == VK_SPACE) => {
                        p.controle = true;
                        let v = p.e.pecas();
                        if let Some(q) = p.em_foco(&v).and_then(|i| v[i].que.clone()) {
                            return (false, p.usar(q, Parte::Tudo));
                        }
                    }
                    _ => {}
                }
                (false, None)
            });
            pedir(r);
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(wp.0 as u32) {
                com(|p| p.digitar(c));
            }
        }
        WM_MOUSEMOVE => {
            com(|p| {
                let onde = ponto(lp);
                // Arrastando uma barra, ela segue o cursor mesmo fora dela.
                if let Some((q, Parte::Trilho)) = p.apertou.clone() {
                    if wp.0 & 1 != 0 {
                        let x = p.na_folha(onde).0;
                        let v = p.pintada.as_ref().and_then(|c| c.pecas.iter().find(|x| x.que.as_ref() == Some(&q))).map(|peca| peca.valor_em(x));
                        if let Some(v) = v {
                            p.levar(&q, v);
                            p.repintar();
                        }
                        return;
                    }
                    p.apertou = None;
                }
                let sobre = p.em(onde);
                if sobre != p.sobre {
                    p.sobre = sobre;
                    p.controle = false;
                    p.repintar();
                    avisar_ao_sair(h);
                }
            });
        }
        SAIU => {
            com(|p| {
                p.sobre = None;
                p.acender();
            });
        }
        WM_LBUTTONDOWN => {
            let arrasta = com(|p| {
                let onde = ponto(lp);
                p.apertou = p.em(onde);
                p.controle = false;
                let Some((q, Parte::Trilho)) = p.apertou.clone() else { return false };
                let x = p.na_folha(onde).0;
                if let Some(v) = p.pintada.as_ref().and_then(|c| c.pecas.iter().find(|x| x.que.as_ref() == Some(&q))).map(|peca| peca.valor_em(x)) {
                    p.foco = Some(q.clone());
                    p.levar(&q, v);
                    p.repintar();
                }
                true
            });
            if arrasta == Some(true) {
                SetCapture(h);
            }
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let r = com(|p| {
                let (onde, apertou) = (ponto(lp), p.apertou.take());
                p.controle = false;
                if matches!(apertou, Some((_, Parte::Trilho))) {
                    return (false, None);
                }
                // Só vale o que desceu e subiu no mesmo lugar. A sombra também é da janela, e conta como fora.
                match p.em(onde).filter(|o| Some(o) == apertou.as_ref()) {
                    Some((q, parte)) => (false, p.usar(q, parte)),
                    None => (apertou.is_none() && !dentro(&p.lugar(), onde), None),
                }
            });
            pedir(r);
        }
        WM_MOUSEWHEEL => {
            let passo = ((wp.0 >> 16) as u16 as i16 as i32).signum();
            // O lugar vem na tela, e não na janela.
            let mut onde = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: (lp.0 >> 16 & 0xffff) as i16 as i32 };
            let _ = ScreenToClient(h, &mut onde);
            com(|p| match p.em((onde.x as f32, onde.y as f32)) {
                // Em cima da barra, a roda é dela; fora, a lista anda.
                Some((q, Parte::Trilho | Parte::Mudo)) => {
                    let Some(v) = p.e.valor(&q).map(|v| *v as i32) else { return };
                    p.controle = false;
                    p.levar(&q, (v + passo * if matches!(q, Que::Brilho(_)) { PASSO_DO_BRILHO } else { PASSO_DO_SOM }).clamp(0, 100) as u8);
                    p.repintar();
                }
                _ => p.rolar(-passo),
            });
        }
        // A tomada entrou ou saiu, ou a carga mudou.
        WM_POWERBROADCAST => {
            com(|p| {
                p.e.bateria = crate::bloqueio::energia::bateria();
                p.repintar();
            });
            return LRESULT(1);
        }
        CHEGOU => {
            com(Painel::chegou);
        }
        system_audio::WM_AUDIO => {
            com(Painel::chegou_o_som);
        }
        WM_TIMER if wp.0 == RELOGIO_ASSENTOU => {
            com(Painel::assentou);
        }
        WM_TIMER if wp.0 == RELOGIO_DO_FIM => {
            let _ = KillTimer(h, RELOGIO_DO_FIM);
            if !aberto() {
                encerrar();
            }
        }
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

fn pedir(r: Option<(bool, Option<Acao>)>) {
    let Some((fecha, acao)) = r else { return };
    if let Some(a) = acabar(fecha, acao) {
        crate::barra_console::pedir_acao(a);
    }
}

#[cfg(test)]
#[path = "rapido_testes.rs"]
mod tests;

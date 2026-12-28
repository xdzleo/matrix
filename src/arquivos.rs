//! OS ARQUIVOS DO PC NUMA JANELA DO MATRIX: ver, buscar na pasta, abrir, copiar, mover, mudar o nome, criar
//! pasta e mandar para a Lixeira. Quem mexe neles é `arquivos_acoes`, sem administrador; quem fala com os
//! outros programas é o ajudante de `arquivos_arrasto` (arrastar e soltar) e o de `arquivos_menu` (as opções
//! deles).
//!
//! QUEM FAZ O QUÊ: `arquivos_motor` lê a pasta e a põe em ordem, `arquivos_icones` lê os ícones e as
//! miniaturas, `arquivos_lugares` diz os lugares e os discos, `arquivos_vidro` desenha. Este sabe onde se
//! está e o que cada botão, tecla e clique faz. Tudo o que pode esperar por um disco vai numa thread, e a
//! resposta volta por mensagem com o número do pedido: a de uma pasta que já se deixou é jogada fora.
//!
//! ABERTA, ela tem a frente do Windows; perdeu a frente, fecha, como o menu Iniciar. Só fica se quem a levou foi
//! um ajudante daqui (uma pergunta do Windows sobre a cópia) ou enquanto o botão do mouse está apertado: pode
//! ser um arrasto para cá. Fechada, só os caminhos ficam: abrir de novo volta às mesmas abas, no mesmo lugar.
use crate::arquivos_acoes::{self as acoes, Andamento, Fazer, Fim, Nota, Obra};
use crate::arquivos_ajudante::{self as ajudante, Distante, Recado};
use crate::arquivos_arrasto as arrasto;
use crate::arquivos_menu as programas;
use crate::arquivos_icones::{self as icones, Icones};
use crate::arquivos_lugares::{Grupo, Lugar};
use crate::arquivos_motor::{self as motor, Aviso, Chegou, Dados, Erro, Leitura, Ordem, Vigia};
use crate::arquivos_vidro::{BOTOES_A_VISTA, Cena, Imagem, Lateral, Linha, Medidas, Onde, Painel, Pergunta};
use crate::barra_console::{Acao, Ancora};
use crate::controller_glyphs::{Button, Family};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SAIU: u32 = 0x02A3;
/// De outra thread: há resposta em `CHEGARAM`.
const CHEGOU: u32 = WM_APP + 0x61;
/// Um ícone ficou pronto.
const CHEGOU_ICONE: u32 = WM_APP + 0x62;
/// O compositor mostrou uma pintura; `wp` diz qual.
const MOSTRADA: u32 = WM_APP + 0x63;
/// A frente foi embora: ver para quem, já fora da mensagem que contou.
const CONFERIR: u32 = WM_APP + 0x64;
const RELOGIO_DO_FIM: usize = 0x5681;
/// A pasta mudou: hora de ler de novo.
const RELOGIO_DE_RELER: usize = 0x5682;
/// A pasta pedida demora: a anterior sai da tela.
const RELOGIO_DA_ESPERA: usize = 0x5683;
/// Vários ícones chegam juntos: um desenho para todos.
const RELOGIO_DOS_ICONES: usize = 0x5684;
/// Parada por este tempo, a janela devolve o que o pincel guardou.
const RELOGIO_DO_DESCANSO: usize = 0x5685;
const DESCANSO_MS: u32 = 250;
/// Há uma pintura devida, e o aviso da anterior ainda não veio.
const RELOGIO_DA_PINTURA: usize = 0x5686;
/// O botão do mouse está apertado fora daqui: olhar de novo se a janela fica.
const RELOGIO_DA_FRENTE: usize = 0x5687;
/// Durante um arrasto: parado numa pasta ele a abre, e na beirada da lista ela rola.
const RELOGIO_DO_ARRASTO: usize = 0x5688;
const PARADO_ABRE: Duration = Duration::from_millis(900);
/// As opções dos outros programas demoram: alguma extensão travou.
const RELOGIO_DOS_PROGRAMAS: usize = 0x5689;
const ESPERA_DOS_PROGRAMAS_MS: u32 = 8000;
/// Uma pergunta do Windows fechou: por este tempo a frente ainda está a caminho daqui.
const VOLTA_DA_FRENTE: Duration = Duration::from_millis(600);
/// Sem o aviso do compositor por este tempo (a tela apagada não avisa), pinta-se assim mesmo.
const ESPERA_DA_PINTURA: Duration = Duration::from_millis(50);
/// E com o processador tomado por um jogo, a lista não fica parada mais do que isto.
const PACIENCIA: Duration = Duration::from_millis(150);
const FOLGA_DA_FRENTE: Duration = Duration::from_millis(900);
const ESPERA_MS: u32 = 180;
const DUPLO: Duration = Duration::from_millis(500);
/// Mais abas do que isto não cabem com o nome legível.
const ABAS_MAX: usize = 8;

static ABERTO: AtomicUsize = AtomicUsize::new(0);
static TECLADO: AtomicU8 = AtomicU8::new(0);
static TECLADO_FECHOU: AtomicU64 = AtomicU64::new(0);
static CHEGARAM: Mutex<Vec<(u64, Volta)>> = Mutex::new(Vec::new());
static ICONE_A_CAMINHO: AtomicBool = AtomicBool::new(false);
/// O último controle em uso é um PlayStation?
static PLAYSTATION: AtomicBool = AtomicBool::new(false);

enum Volta {
    Pasta(Chegou),
    Ordenada(Vec<u32>),
    Lugares(Vec<Lugar>),
    Ouvindo(usize, u64),
    Aviso(Aviso),
    Decidido(Decisao),
    /// O que foi pedido, em quantos, e o número da área de transferência quando veio de lá.
    Fez(Fazer, usize, Option<u32>, Fim),
    /// O andamento de uma obra mudou: ele está em `OBRAS`.
    Andou,
    /// A pergunta do Windows fechou.
    Respondida,
    /// O ajudante do arrasto, ou o das opções dos programas, disse isto. `None`: ele saiu.
    Arrasto(u64, Option<Recado>),
    Programas(Option<Recado>),
}

/// Quem está levando o que se arrasta.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Leva {
    /// A nossa janela, dentro dela.
    Nos,
    /// O cursor saiu dela: o ajudante está pondo o puxador debaixo dele, e tenta tantas vezes.
    Passando(u32),
    /// O Windows, pelo ajudante.
    Windows,
}

/// Um arrasto em cima da janela, daqui ou de outro programa.
struct Arrasto {
    itens: Vec<PathBuf>,
    /// O que quem arrasta permite: copiar, mover.
    deixa: u32,
    daqui: bool,
    leva: Leva,
    ponto: Option<(f32, f32)>,
    teclas: (bool, bool),
    /// Em cima de quê, em que pasta cairia e o que faria.
    sobre: Option<Onde>,
    para: Option<(PathBuf, u32)>,
    /// A última conta feita: com cem mil arquivos ela não cabe em cada passo do cursor.
    conta: Option<(PathBuf, (bool, bool), u32)>,
    /// A última pergunta do ajudante, quando é o Windows que leva.
    vez: i32,
    /// Desde quando em cima da mesma coisa.
    parado: Instant,
}

/// O que está sendo feito agora, com a janela aberta ou não.
static OBRAS: Mutex<Vec<(u64, Fazer, Andamento, Arc<Obra>)>> = Mutex::new(Vec::new());
fn obras() -> std::sync::MutexGuard<'static, Vec<(u64, Fazer, Andamento, Arc<Obra>)>> {
    OBRAS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A frente saiu daqui: para onde?
#[derive(Clone, Copy, PartialEq)]
enum Frente {
    Nossa,
    /// Para um ajudante daqui, ou ainda não se sabe.
    Fica,
    Foi,
}

/// O que fazer com um arquivo que só se conhece olhando dentro dele.
#[derive(Clone, Debug, PartialEq)]
enum Decisao {
    /// O atalho de uma pasta: ela abre aqui mesmo.
    Entrar(PathBuf),
    Abrir(PathBuf),
    /// O Matrix sabe instalar este.
    Oferecer(PathBuf),
}

/* ---------------- o que fica entre uma abertura e outra ---------------- */

/// Um lugar em que se esteve, e como ele estava.
#[derive(Clone, Debug, Default, PartialEq)]
struct Parada {
    caminho: PathBuf,
    foco: Option<OsString>,
    rolagem: usize,
}

#[derive(Clone, Debug, Default)]
struct Aba {
    aqui: Parada,
    atras: Vec<Parada>,
    frente: Vec<Parada>,
}

#[derive(Clone, Debug, Default)]
struct Memoria {
    abas: Vec<Aba>,
    aba: usize,
    ordem: Ordem,
    inverso: bool,
    ocultos: bool,
    grade: bool,
}

/* ---------------- escolher um arquivo para o Matrix ---------------- */

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tipo {
    Um,
    Varios,
    Pasta,
    /// Onde guardar, e com que nome.
    Salvar,
}
/// O que se pede a quem escolhe.
#[derive(Clone, Debug)]
pub struct Escolha {
    pub titulo: &'static str,
    pub tipo: Tipo,
    /// Só estas extensões, sem o ponto. Vazio: qualquer uma.
    pub tipos: &'static [&'static str],
    /// O nome proposto, ao salvar.
    pub nome: String,
}
impl Escolha {
    fn serve(&self, ext: &str) -> bool {
        self.tipo != Tipo::Pasta && (self.tipos.is_empty() || self.tipos.contains(&ext))
    }
}
type Resposta = std::sync::mpsc::Sender<Option<Vec<PathBuf>>>;
/// A escolha pedida por outra thread, à espera de o laço abrir a janela. E a dona: quem recebe a frente de volta.
static PEDIDA: Mutex<Option<(Escolha, usize, Resposta)>> = Mutex::new(None);
static HA_PEDIDA: AtomicBool = AtomicBool::new(false);

/// Abre a nossa janela para a pessoa escolher, e espera. `None`: ela desistiu. Nunca na thread do laço, que é
/// quem mostra a janela.
pub fn escolher(e: Escolha, dona: isize) -> Option<Vec<PathBuf>> {
    let (diz, soube) = std::sync::mpsc::channel();
    *PEDIDA.lock().unwrap_or_else(|e| e.into_inner()) = Some((e, dona as usize, diz));
    HA_PEDIDA.store(true, Ordering::Release);
    crate::wake::notify();
    // A janela fechada sem escolha larga a outra ponta, e a espera acaba.
    soube.recv().ok().flatten()
}

/// No laço: há uma escolha pedida? Então a janela abre.
pub fn atender_escolha() {
    if !HA_PEDIDA.swap(false, Ordering::AcqRel) {
        return;
    }
    let Some((e, dona, resposta)) = PEDIDA.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    ABERTO.store(0, Ordering::Release);
    encerrar();
    let tela = unsafe { crate::monitors::of_window(HWND(dona as *mut _)) }.0 as isize;
    let abriu = crate::monitors::rect_of_id(tela).is_some_and(|t| {
        // A barra pode nem estar na tela: o lugar é o mesmo que ela daria.
        let alto = ((t.bottom - t.top) as f32 / 18.).round() as i32;
        let faixa = RECT { top: t.bottom - alto, ..t };
        let a = Ancora { barra: 0, tela, tudo: t, faixa, botao: (t.left + t.right) / 2, cores: crate::barra_console::cores_do_vidro(crate::temas::no_xbox()), fechado: false, volta: dona };
        abrir_com(a, Some((e.clone(), resposta.clone())))
    });
    if !abriu {
        // Sem o compositor, a janela do Windows, no processo comum.
        let _ = std::thread::Builder::new().name("matrix-escolher".into()).spawn(move || drop(resposta.send(escolher_no_windows(&e))));
    }
}

fn escolher_no_windows(e: &Escolha) -> Option<Vec<PathBuf>> {
    let (diz, soube) = std::sync::mpsc::channel();
    let d = Distante::novo("menu", move |r| drop(diz.send(r)));
    let tipo = match e.tipo { Tipo::Um => "um", Tipo::Varios => "varios", Tipo::Pasta => "pasta", Tipo::Salvar => "salvar" };
    let filtro = e.tipos.iter().map(|t| format!("*.{t}")).collect::<Vec<_>>().join(";");
    d.dizer(crate::recado!["escolher", e.titulo, tipo, e.nome.clone(), filtro]);
    while let Ok(Some(r)) = soube.recv() {
        if r[0] == "escolhidos" {
            return Some(ajudante::caminhos(&r, 1)).filter(|v| !v.is_empty());
        }
    }
    None
}

/* ---------------- a janela ---------------- */

/// A pasta que está na tela.
#[derive(Default)]
struct Aberta {
    /// Muda a cada pasta: as respostas de outra não valem.
    vez: u64,
    /// De onde são os `dados`: enquanto a pasta nova não chega, ainda são os da anterior.
    dos_dados: PathBuf,
    real: String,
    dados: Arc<Dados>,
    /// Tudo o que se mostra sem busca, em ordem, e o que a busca deixou.
    ordem: Vec<u32>,
    vistos: Vec<u32>,
    erro: Option<Erro>,
    lendo: bool,
    /// Já se mostra algo dela.
    chegou: bool,
    leitura: Option<Leitura>,
    relendo: bool,
    mudou_no_meio: bool,
    /// A releitura já tem hora: outro aviso não a empurra para depois.
    marcada: bool,
    /// A hora da pasta na leitura e quando o aviso passou a valer.
    lida_as: Option<u64>,
    ouvida_as: Option<u64>,
    levou: Duration,
    vigia: Option<Vigia>,
    aviso_do_disco: isize,
}

struct Janela {
    hwnd: HWND,
    painel: Painel,
    ancora: Ancora,
    medidas: Medidas,
    lugar: RECT,
    m: Memoria,
    a: Aberta,
    busca: String,
    lugares: Vec<Lugar>,
    lateral_subiu: f32,
    icones: Icones,
    foco: Option<Onde>,
    sobre: Option<Onde>,
    apertou: Option<Onde>,
    clicou_em: Option<(usize, Instant)>,
    ponto: Option<(f32, f32)>,
    controle: bool,
    recado: String,
    pergunta: Option<Questao>,
    /// Quais dos lidos estão escolhidos. Nenhum: vale o que está em foco.
    escolhidos: BTreeSet<u32>,
    /// De onde o Shift estica a escolha.
    desde: Option<usize>,
    edita: Option<Edita>,
    /// Este nome vai aparecer na lista, e é ele que se quer em foco.
    esperado: Option<OsString>,
    /// Quando um ajudante foi visto com a frente.
    com_ele: Option<Instant>,
    /// Onde o botão do mouse desceu num item: andando daí, é um arrasto.
    desceu: Option<(f32, f32)>,
    arrasto: Option<Arrasto>,
    levador: Option<(u64, Distante)>,
    /// Onde o cursor estava quando a frente foi embora.
    saiu_em: Option<POINT>,
    programas: Option<(u64, Distante)>,
    /// Aberta para escolher algo para o Matrix, e a quem responder.
    escolha: Option<(Escolha, Resposta)>,
    /// O primeiro botão à vista de um menu comprido.
    pergunta_de: usize,
    volta: usize,
    aberto_em: Instant,
    pintou_em: Instant,
    /// Quantas vezes se pintou, e até qual delas o compositor já mostrou.
    pinturas: u32,
    mostradas: u32,
    falta_pintar: bool,
}

/// O que está no meio da janela, esperando uma escolha.
#[derive(Clone, Debug, PartialEq)]
enum Questao {
    Instalar(PathBuf),
    Menu(Vec<Opcao>),
    Lixeira(Vec<PathBuf>),
    /// O que os outros programas oferecem: o título, e cada menu aberto por dentro do outro. Nenhum: ainda se
    /// espera por eles.
    Programas(String, Vec<Vec<programas::Item>>),
    /// Salvar por cima deste, que já existe.
    Trocar(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Opcao {
    Abrir,
    Escolher,
    Copiar,
    Recortar,
    Colar,
    Nome,
    Lixeira,
    NovaPasta,
    NovaAba,
    /// Entregar ao Matrix o que ele pediu.
    Entregar,
    AbrirCom,
    Mais,
    Propriedades,
    Parar,
}
impl Opcao {
    fn nome(self) -> &'static str {
        match self {
            Opcao::Abrir => "Abrir",
            Opcao::Escolher => "Escolher vários",
            Opcao::Copiar => "Copiar",
            Opcao::Recortar => "Recortar",
            Opcao::Colar => "Colar aqui",
            Opcao::Nome => "Mudar o nome",
            Opcao::Lixeira => "Mandar para a Lixeira",
            Opcao::NovaPasta => "Nova pasta",
            Opcao::NovaAba => "Nova aba",
            Opcao::Entregar => "Usar o escolhido",
            Opcao::AbrirCom => "Abrir com…",
            Opcao::Mais => "Mais opções…",
            Opcao::Propriedades => "Propriedades",
            Opcao::Parar => "Parar o que está sendo feito",
        }
    }
}

/// Um nome sendo escrito, no campo da busca.
#[derive(Clone, Debug, PartialEq)]
struct Edita {
    /// De quem; `None`: de uma pasta nova.
    de: Option<PathBuf>,
    texto: String,
    /// A extensão não se mexe: sem ela o arquivo não abriria mais.
    fim: String,
    /// É o nome com que o Matrix vai salvar, e não o de algo daqui.
    salvar: bool,
}

thread_local! {
    static JANELA: RefCell<Option<Janela>> = const { RefCell::new(None) };
    static MEMORIA: RefCell<Memoria> = RefCell::default();
    /// A pasta da última escolha: a próxima começa nela.
    static ESCOLHEU_EM: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static CLASSE: Cell<bool> = const { Cell::new(false) };
}
static VEZ: AtomicU64 = AtomicU64::new(1);

fn com<T>(f: impl FnOnce(&mut Janela) -> T) -> Option<T> {
    JANELA.with(|p| p.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn aberto() -> bool {
    ABERTO.load(Ordering::Acquire) != 0
}

/// Esta janela é a dos arquivos? De qualquer thread.
pub fn e_ele(h: usize) -> bool {
    h != 0 && ABERTO.load(Ordering::Acquire) == h
}

pub fn na_tela(tela: isize) -> bool {
    aberto() && JANELA.with(|p| p.try_borrow().is_ok_and(|p| p.as_ref().is_some_and(|p| p.ancora.tela == tela)))
}

/// O controle está digitando na busca (ou vai já)?
pub fn digitando() -> bool {
    TECLADO.load(Ordering::Acquire) != 0
}

/// A busca pediu o teclado da área de trabalho? Uma vez por pedido.
pub fn teclado_pedido() -> bool {
    TECLADO.compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire).is_ok()
}

pub fn teclado_esta(aberto: bool) {
    if !aberto && TECLADO.compare_exchange(2, 0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
        TECLADO_FECHOU.store(relogio(), Ordering::Release);
    }
}

fn relogio() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}

/// O controle de agora, para as legendas terem os botões dele.
pub fn controle_e(f: Family) {
    PLAYSTATION.store(f == Family::PlayStation, Ordering::Relaxed);
}

fn avisar(o_que: u32) {
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), o_que, WPARAM(0), LPARAM(0));
        }
    }
}

fn responder(vez: u64, v: Volta) {
    CHEGARAM.lock().unwrap_or_else(|e| e.into_inner()).push((vez, v));
    avisar(CHEGOU);
}

/* ---------------- abrir e fechar ---------------- */

/// Abre acima da barra; se estava aberta, fecha. `false`: sem o compositor não há janela, e quem chamou abre
/// o Explorer.
pub fn abrir(ancora: Ancora) -> bool {
    if aberto() {
        fechar();
        return true;
    }
    abrir_com(ancora, None)
}

fn abrir_com(ancora: Ancora, escolha: Option<(Escolha, Resposta)>) -> bool {
    encerrar();
    CHEGARAM.lock().unwrap_or_else(|e| e.into_inner()).clear();
    ICONE_A_CAMINHO.store(false, Ordering::Release);
    let mut m = MEMORIA.with(|m| m.borrow().clone());
    if escolha.is_some() {
        // Uma aba só, onde se escolheu da outra vez. As da pessoa ficam como estavam.
        m.abas.clear();
        m.abas.extend(ESCOLHEU_EM.with(|e| e.borrow().clone()).map(|caminho| Aba { aqui: Parada { caminho, ..Default::default() }, ..Default::default() }));
        m.aba = 0;
    }
    if m.abas.is_empty() {
        let onde = crate::arquivos_lugares::downloads().unwrap_or_else(|| r"C:\".into());
        m.abas.push(Aba { aqui: Parada { caminho: onde, ..Default::default() }, ..Default::default() });
        m.aba = 0;
    }
    let j = match unsafe { Janela::nova(ancora, m, None) } {
        Ok(mut j) => {
            j.escolha = escolha;
            j
        }
        Err(e) => {
            eprintln!("arquivos: a janela não montou ({e})");
            return false;
        }
    };
    let h = j.hwnd;
    JANELA.with(|c| *c.borrow_mut() = Some(j));
    ABERTO.store(h.0 as usize, Ordering::Release);
    TECLADO.store(0, Ordering::Release);
    // Fora do empréstimo: o Windows responde a estes chamando a janela.
    unsafe {
        com(|j| {
            j.ler_pasta(None);
            if j.escolha.as_ref().is_some_and(|e| e.0.tipo == Tipo::Salvar) {
                j.nome_para_salvar();
            }
            j.repintar();
        });
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        com(|j| j.painel.entrar(((j.ancora.botao - j.lugar.left) as f32, (j.ancora.faixa.top - j.lugar.top) as f32)));
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            crate::barra_console::tomar_frente(h);
        }
    }
    reler_lugares();
    crate::barra_console::repintar_todas();
    true
}

/// Abre já nesta pasta, na aba de agora. Já aberta, só vai até ela.
pub fn abrir_em(ancora: Ancora, pasta: &Path) -> bool {
    if aberto() {
        com(|j| j.ir(pasta.to_path_buf(), false));
        return true;
    }
    encerrar();
    MEMORIA.with(|m| {
        let mut m = m.borrow_mut();
        let i = m.aba;
        let nova = Parada { caminho: pasta.to_path_buf(), ..Default::default() };
        match m.abas.get_mut(i) {
            Some(a) if a.aqui.caminho == nova.caminho => {}
            Some(a) => {
                let de = std::mem::replace(&mut a.aqui, nova);
                a.atras.push(de);
                a.frente.clear();
            }
            None => {
                m.abas.push(Aba { aqui: nova, ..Default::default() });
                m.aba = m.abas.len() - 1;
            }
        }
    });
    abrir(ancora)
}

#[cfg(test)]
pub fn pasta_aberta() -> Option<PathBuf> {
    com(|j| j.aqui().to_path_buf())
}

fn reler_lugares() {
    // Um pedido por vez: um disco preso não pode juntar uma thread a cada pendrive.
    static LENDO: AtomicBool = AtomicBool::new(false);
    if LENDO.swap(true, Ordering::AcqRel) {
        return;
    }
    let h = ABERTO.load(Ordering::Acquire);
    let feito = std::thread::Builder::new().name("matrix-lugares".into()).spawn(move || {
        crate::arquivos_lugares::levantar(|v| {
            let ainda = ABERTO.load(Ordering::Acquire) == h;
            if ainda {
                responder(0, Volta::Lugares(v));
            }
            ainda
        });
        LENDO.store(false, Ordering::Release);
    });
    if feito.is_err() {
        LENDO.store(false, Ordering::Release);
    }
}

/// Fecha e devolve a frente a quem estava com ela.
pub fn fechar() {
    let Some((h, volta)) = sumir() else { return };
    unsafe {
        if GetForegroundWindow() == h {
            let v = HWND(volta as *mut _);
            let serve = volta != 0 && IsWindow(v).as_bool() && IsWindowVisible(v).as_bool() && !crate::monitors::encoberta(v) && !crate::barra_console::e_barra(volta);
            let _ = SetForegroundWindow(if serve { v } else { GetShellWindow() });
        }
    }
}

/// Fecha com um programa a caminho: a frente fica com a barra até ele chegar.
fn fechar_esperando() {
    let barra = com(|j| j.ancora.barra).unwrap_or(0);
    let Some((h, _)) = sumir() else { return };
    unsafe {
        if GetForegroundWindow() == h && barra != 0 {
            let _ = SetForegroundWindow(HWND(barra as *mut _));
        }
    }
}

fn sumir() -> Option<(HWND, usize)> {
    let era = ABERTO.swap(0, Ordering::AcqRel);
    if era == 0 {
        return None;
    }
    TECLADO.store(0, Ordering::Release);
    let r = com(|j| {
        j.guardar();
        // As leituras param já; o desenho fica até acabar de sumir.
        j.a.leitura = None;
        j.largar_a_pasta();
        (j.arrasto, j.levador, j.programas) = (None, None, None);
        let t = j.painel.sair();
        unsafe { SetTimer(j.hwnd, RELOGIO_DO_FIM, t.as_millis() as u32 + 20, None) };
        (j.hwnd, j.volta)
    });
    if r.is_none() {
        // No meio de outra coisa: `vigiar` fecha na próxima volta.
        ABERTO.store(era, Ordering::Release);
    }
    crate::barra_console::repintar_todas();
    r
}

/// Solta tudo. A janela sai fora do empréstimo: o Windows a chama ao destruí-la.
fn encerrar() {
    if let Some(mut j) = JANELA.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take())) {
        j.largar_a_pasta();
        let h = j.hwnd;
        drop(j);
        CHEGARAM.lock().unwrap_or_else(|e| e.into_inner()).clear();
        unsafe {
            let _ = DestroyWindow(h);
            // O compositor só solta as folhas daqui a um instante, e a memória delas só pode voltar depois.
            SetTimer(None, 0, crate::smooth::vidro::SEGUROU_MS + DESCANSO_MS, Some(devolver));
        }
    }
}

/// Fechada, a janela devolve ao Windows o que ele guardava por causa dela.
unsafe extern "system" fn devolver(_: HWND, _: u32, relogio: usize, _: u32) {
    let _ = KillTimer(None, relogio);
    if aberto() || JANELA.with(|j| j.try_borrow().map_or(true, |j| j.is_some())) {
        return;
    }
    if let Some(g) = crate::barra_vidro::compositor() {
        g.trim();
    }
    // As listas e os ícones já foram soltos, mas o Windows segura o espaço vazio para o próximo pedido.
    // Este é o pedido oficial para devolvê-lo: versão 1, sem opções, em todas as pilhas de memória.
    use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
    let info = [1u32, 0];
    let _ = HeapSetInformation(None, HeapOptimizeResources, Some(info.as_ptr().cast()), std::mem::size_of_val(&info));
}

/// Algumas vezes por segundo: a frente foi para outro lugar sem a janela ser avisada?
pub fn vigiar() {
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 && unsafe { GetForegroundWindow() }.0 as usize != h && com(|p| p.aberto_em.elapsed() > FOLGA_DA_FRENTE && p.frente() == Frente::Foi).unwrap_or(false) {
        fechar();
    }
}

/// A janela perdeu a frente: fecha, fica, ou olha de novo daqui a pouco.
fn conferir_a_frente() {
    let r = com(|j| {
        let f = j.frente();
        // Com uma pergunta do Windows aberta não há o que olhar: `vigiar` basta.
        if f == Frente::Fica && !ajudante::e_dele(unsafe { GetForegroundWindow() }) {
            unsafe { SetTimer(j.hwnd, RELOGIO_DA_FRENTE, 30, None) };
            j.pode_ser_um_arrasto();
        } else {
            j.saiu_em = None;
        }
        f
    });
    if r == Some(Frente::Foi) {
        sumir();
    }
}

/// A frente de volta para cá, depois de emprestada a um ajudante.
fn trazer() {
    let h = HWND(ABERTO.load(Ordering::Acquire) as *mut _);
    // Na área separada dos testes ninguém pode ter a frente.
    if cfg!(test) || h.0.is_null() {
        return;
    }
    unsafe {
        if GetForegroundWindow() != h && (!SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h) {
            crate::barra_console::tomar_frente(h);
        }
    }
}

/// O botão principal do mouse, de qualquer janela, está apertado?
fn botao_apertado() -> bool {
    unsafe {
        let trocado = GetSystemMetrics(SM_SWAPBUTTON) != 0;
        GetAsyncKeyState(if trocado { VK_RBUTTON } else { VK_LBUTTON }.0 as i32) < 0
    }
}

/// O Windows está perguntando se deixa mexer como administrador?
fn pedindo_permissao(frente: HWND) -> bool {
    if frente.0.is_null() {
        // Na tela escurecida dele, daqui não se vê janela nenhuma na frente.
        return true;
    }
    let mut b = [0u16; 64];
    let n = unsafe { GetClassNameW(frente, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n]).starts_with("Credential Dialog")
}

pub fn destruir() {
    ABERTO.store(0, Ordering::Release);
    encerrar();
}

unsafe fn criar(r: RECT) -> Result<HWND> {
    let instancia = GetModuleHandleW(None)?;
    let classe = w!("matrix-arquivos");
    if !CLASSE.replace(true) {
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: classe, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
    }
    let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    let j = CreateWindowExW(ex, classe, w!("Arquivos do Matrix"), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, instancia, None)?;
    crate::iniciar::enfeitar(j);
    Ok(j)
}

/* ---------------- os textos ---------------- */

fn quantos(n: usize) -> String {
    format!("{} {}", milhar(n), if n == 1 { "item" } else { "itens" })
}

fn milhar(n: usize) -> String {
    let s = n.to_string();
    let mut v = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            v.push('.');
        }
        v.push(c);
    }
    v
}

pub fn tamanho(b: u64) -> String {
    let (mut v, mut i) = (b as f64, 0);
    // 999,95 já se escreveria "1000,0".
    while i < 5 && v >= if i == 0 { 1024. } else { 999.95 } {
        v /= 1024.;
        i += 1;
    }
    let nome = ["bytes", "KB", "MB", "GB", "TB", "PB"][i];
    if i == 0 || v >= 99.95 { format!("{v:.0} {nome}") } else { format!("{v:.1} {nome}").replace('.', ",") }
}

fn data(t: i64) -> String {
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    if t <= 0 {
        return String::new();
    }
    let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if FileTimeToSystemTime(&f, &mut u).is_err() || SystemTimeToTzSpecificLocalTime(None, &u, &mut l).is_err() {
            return String::new();
        }
    }
    format!("{:02}/{:02}/{} {:02}:{:02}", l.wDay, l.wMonth, l.wYear, l.wHour, l.wMinute)
}

fn tipo(ext: &str, pasta: bool, ligacao: bool) -> String {
    if pasta {
        return if ligacao { "Pasta ligada" } else { "Pasta" }.into();
    }
    let familia = match ext {
        "" => return "Arquivo".into(),
        "lnk" | "url" => return "Atalho".into(),
        "exe" | "msi" => "Programa",
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "heic" | "avif" | "svg" | "tif" | "tiff" | "ico" | "dds" => "Imagem",
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "webm" | "m4v" | "mpg" | "m2ts" => "Vídeo",
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "opus" | "wma" | "aac" => "Áudio",
        "zip" | "rar" | "7z" | "gz" | "tar" | "xz" | "zst" => "Compactado",
        "iso" | "img" | "vhd" | "vhdx" => "Disco",
        "txt" | "log" | "md" | "ini" | "cfg" | "json" | "xml" | "csv" => "Texto",
        "pdf" | "doc" | "docx" | "odt" | "rtf" | "xls" | "xlsx" | "ppt" | "pptx" => "Documento",
        _ => "Arquivo",
    };
    let ext: String = ext.chars().take(8).collect();
    format!("{familia} {}", ext.to_uppercase())
}

fn extensao(d: &Dados, i: usize) -> String {
    String::from_utf16_lossy(motor::tipo(d, i)).to_lowercase()
}

/// As partes do caminho, da raiz até aqui, com o nome de cada uma.
fn partes(p: &Path) -> Vec<(String, PathBuf)> {
    let mut v: Vec<_> = p
        .ancestors()
        .filter(|a| !a.as_os_str().is_empty())
        .map(|a| (a.file_name().map_or_else(|| a.to_string_lossy().trim_end_matches('\\').to_string(), |n| n.to_string_lossy().into_owned()), a.to_path_buf()))
        .collect();
    v.reverse();
    v
}

fn nome_da(p: &Path) -> String {
    partes(p).pop().map_or_else(String::new, |p| p.0)
}

/// O que se digitou na busca é um caminho? Então Enter vai até ele.
fn caminho_digitado(s: &str) -> Option<PathBuf> {
    let s = s.trim().trim_matches('"');
    let b = s.as_bytes();
    let letra = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b.len() == 2 || matches!(b[2], b'\\' | b'/'));
    (letra || s.starts_with(r"\\") && s.len() > 2).then(|| PathBuf::from(if s.len() == 2 { format!(r"{s}\") } else { s.replace('/', r"\") }))
}

/// O endereço de um atalho, sem procurar o que sumiu nem perguntar nada.
unsafe fn alvo_do_atalho(p: &Path) -> Option<PathBuf> {
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
    l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(p.as_os_str()), STGM_READ).ok()?;
    let mut b = [0u16; 1024];
    l.GetPath(&mut b, std::ptr::null_mut(), 0).ok()?;
    let n = b.iter().position(|c| *c == 0)?;
    (n > 0).then(|| PathBuf::from(String::from_utf16_lossy(&b[..n])))
}

/// Olha o arquivo antes de abri-lo. Numa thread: um atalho pode apontar para a rede.
fn decidir(p: PathBuf, ext: &str) -> Decisao {
    use crate::instalador::{examinar, nome_de_instalador, Familia};
    if ext == "lnk" {
        crate::covers::init_com();
        return match unsafe { alvo_do_atalho(&p) }.filter(|a| std::fs::metadata(a).is_ok_and(|m| m.is_dir())) {
            Some(a) => Decisao::Entrar(a),
            None => Decisao::Abrir(p),
        };
    }
    let nome = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let serve = matches!(ext, "iso" | "msi") || nome_de_instalador(&nome) && examinar(&p).familia != Familia::Desconhecida;
    if serve { Decisao::Oferecer(p) } else { Decisao::Abrir(p) }
}

/// O nome do jogo que um instalador traz: o da pasta dele, porque o arquivo quase sempre se chama "setup".
fn titulo_do_instalador(p: &Path) -> String {
    let nome = p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let generico = crate::instalador::nome_de_instalador(&nome) && nome.chars().filter(|c| c.is_alphabetic()).count() < 12;
    p.parent().and_then(|p| p.file_name()).filter(|_| generico).map_or(nome, |n| n.to_string_lossy().into_owned())
}

const BOTOES: [&str; 3] = ["Abrir no Windows", "Instalar pelo Matrix", "Cancelar"];

/* ---------------- o que ela faz ---------------- */

#[derive(Default)]
struct Feito {
    acoes: Vec<Acao>,
    fecha: bool,
    /// Há um programa a caminho.
    espera: bool,
    /// A frente estava com um ajudante, e volta.
    traz: bool,
}

impl Janela {
    unsafe fn nova(ancora: Ancora, m: Memoria, fundo: Option<windows::UI::Composition::CompositionBrush>) -> Result<Janela> {
        let gfx = crate::barra_vidro::compositor().ok_or(Error::from(E_FAIL))?;
        let altura = ancora.faixa.bottom - ancora.faixa.top;
        let cabe = ((ancora.tudo.right - ancora.tudo.left) as f32, (ancora.faixa.top - ancora.tudo.top) as f32);
        let medidas = Medidas::novas(altura, cabe, m.grade);
        let folga = (10. * medidas.k).round();
        let x = ancora.tudo.left as f32 + ((cabe.0 - medidas.w) / 2.).round() - medidas.canto.0;
        let y = ancora.faixa.top as f32 - folga - medidas.h - medidas.canto.1;
        let lugar = RECT { left: x as i32, top: y as i32, right: (x + medidas.janela.0) as i32, bottom: (y + medidas.janela.1) as i32 };
        let hwnd = criar(lugar)?;
        let painel = Painel::novo(gfx, hwnd, &medidas, &ancora.cores, ancora.fechado, fundo).inspect_err(|_| {
            let _ = DestroyWindow(hwnd);
        })?;
        let controle = crate::mouse_controle::controle_em_uso();
        let icones = Icones::novo(|| {
            if !ICONE_A_CAMINHO.swap(true, Ordering::AcqRel) {
                avisar(CHEGOU_ICONE);
            }
        });
        Ok(Janela { hwnd, painel, medidas, lugar, m, a: Aberta::default(), busca: String::new(), lugares: Vec::new(), lateral_subiu: 0., icones, foco: None, sobre: None, apertou: None, clicou_em: None, ponto: None, controle, recado: String::new(), pergunta: None, escolhidos: BTreeSet::new(), desde: None, edita: None, esperado: None, com_ele: None, desceu: None, arrasto: None, levador: None, saiu_em: None, programas: None, escolha: None, pergunta_de: 0, volta: ancora.volta, ancora, aberto_em: Instant::now(), pintou_em: Instant::now(), pinturas: 0, mostradas: 0, falta_pintar: false })
    }

    fn aba(&mut self) -> &mut Aba {
        let i = self.m.aba;
        &mut self.m.abas[i]
    }
    fn aqui(&self) -> &Path {
        &self.m.abas[self.m.aba].aqui.caminho
    }
    fn total(&self) -> usize {
        self.a.vistos.len()
    }
    fn rolagem(&self) -> usize {
        self.m.abas[self.m.aba].aqui.rolagem
    }

    /// O nome do item em foco, que acha ele de novo depois de reler.
    fn nome_em_foco(&self) -> Option<OsString> {
        match self.foco {
            Some(Onde::Item(i)) => self.a.vistos.get(i).map(|i| self.a.dados.arquivo(*i as usize)),
            _ => None,
        }
    }

    /// Anota como a pasta de agora está, para a volta.
    fn anotar(&mut self) {
        if self.a.chegou && self.a.dos_dados == self.aqui() {
            let foco = self.nome_em_foco().or(self.m.abas[self.m.aba].aqui.foco.take());
            self.aba().aqui.foco = foco;
        }
    }
    fn guardar(&mut self) {
        self.anotar();
        if self.escolha.is_some() {
            ESCOLHEU_EM.with(|e| *e.borrow_mut() = Some(self.aqui().into()));
            // O jeito de ver é o mesmo nos dois.
            return MEMORIA.with(|m| {
                let mut m = m.borrow_mut();
                (m.ordem, m.inverso, m.ocultos, m.grade) = (self.m.ordem, self.m.inverso, self.m.ocultos, self.m.grade);
            });
        }
        MEMORIA.with(|m| *m.borrow_mut() = self.m.clone());
    }

    /// Deixa de ouvir a pasta.
    fn largar_a_pasta(&mut self) {
        self.a.vigia = None;
        let aviso = std::mem::take(&mut self.a.aviso_do_disco);
        if aviso != 0 {
            unsafe {
                let _ = UnregisterDeviceNotification(HDEVNOTIFY(aviso as *mut _));
            }
        }
    }

    /* ---- ir a uma pasta ---- */

    /// Vai para `caminho`; a de agora entra no caminho de volta.
    fn ir(&mut self, caminho: PathBuf, pela_ligacao: bool) {
        if caminho == self.aqui() && self.a.erro.is_none() {
            return;
        }
        self.anotar();
        let a = self.aba();
        let de = std::mem::replace(&mut a.aqui, Parada { caminho, ..Default::default() });
        a.atras.push(de);
        if a.atras.len() > 100 {
            a.atras.remove(0);
        }
        a.frente.clear();
        let de = (pela_ligacao && !self.a.real.is_empty()).then(|| self.a.real.clone());
        self.ler_pasta(de);
    }

    /// Um passo no caminho já feito. `false`: não há para onde.
    fn historico(&mut self, para_tras: bool) -> bool {
        self.anotar();
        let a = self.aba();
        let (de, para) = if para_tras { (&mut a.atras, &mut a.frente) } else { (&mut a.frente, &mut a.atras) };
        let Some(p) = de.pop() else { return false };
        para.push(std::mem::replace(&mut a.aqui, p));
        self.ler_pasta(None);
        true
    }

    fn subir(&mut self) {
        let Some(pai) = self.aqui().parent().map(Path::to_path_buf) else { return };
        let filho = self.aqui().file_name().map(|n| n.to_os_string());
        self.ir(pai, false);
        self.aba().aqui.foco = filho;
    }

    /// Com quem está a frente do Windows.
    fn frente(&mut self) -> Frente {
        let f = unsafe { GetForegroundWindow() };
        if f == self.hwnd {
            return Frente::Nossa;
        }
        if ajudante::e_dele(f) {
            self.com_ele = Some(Instant::now());
            return Frente::Fica;
        }
        let ha_pouco = self.com_ele.is_some_and(|t| t.elapsed() < VOLTA_DA_FRENTE);
        if ha_pouco || self.arrasto.is_some() || botao_apertado() || !obras().is_empty() && pedindo_permissao(f) { Frente::Fica } else { Frente::Foi }
    }

    /// Lê a pasta da aba. O que está na tela fica até ela chegar, por um instante.
    fn ler_pasta(&mut self, vindo_de: Option<String>) {
        self.largar_a_pasta();
        self.busca.clear();
        self.recado.clear();
        self.pergunta = None;
        self.escolhidos.clear();
        (self.desde, self.edita, self.esperado) = (None, None, None);
        if matches!(self.foco, Some(Onde::Item(_))) {
            self.foco = None;
        }
        let vez = VEZ.fetch_add(1, Ordering::AcqRel) + 1;
        let velha = std::mem::take(&mut self.a);
        self.a = Aberta { vez, dos_dados: velha.dos_dados, dados: velha.dados, ordem: velha.ordem, vistos: velha.vistos, lendo: true, ..Default::default() };
        self.pedir(vindo_de, false);
        let caminho = self.aqui().to_path_buf();
        self.a.vigia = Vigia::novo(caminho, move |a| responder(vez, Volta::Aviso(a)), move |h, hora| responder(vez, Volta::Ouvindo(h, hora)));
        unsafe { SetTimer(self.hwnd, RELOGIO_DA_ESPERA, ESPERA_MS, None) };
    }

    fn pedir(&mut self, vindo_de: Option<String>, calada: bool) {
        let vez = self.a.vez;
        let p = motor::Pedido { caminho: self.aqui().into(), vindo_de, ordem: self.m.ordem, inverso: self.m.inverso, ocultos: self.m.ocultos, calada };
        self.a.relendo = calada;
        self.a.leitura = Some(Leitura::nova(p, move |c| responder(vez, Volta::Pasta(c))));
    }

    /// Lê de novo a mesma pasta, sem tirar nada da tela.
    fn reler(&mut self) {
        if self.a.leitura.is_some() {
            // Uma por vez: a que está andando pode ter passado do que mudou.
            self.a.mudou_no_meio = true;
        } else if self.a.erro.is_some() {
            let foco = self.aba().aqui.foco.take();
            self.ler_pasta(None);
            self.aba().aqui.foco = foco;
        } else {
            self.pedir(None, true);
        }
    }

    /// Uma lista nova: o que estava em foco continua em foco, e no mesmo ponto da tela.
    fn receber(&mut self, dados: Arc<Dados>, mut ordem: Vec<u32>) {
        if let Some((e, _)) = self.escolha.as_ref().filter(|e| e.0.tipo == Tipo::Pasta || !e.0.tipos.is_empty()) {
            ordem.retain(|i| dados.itens[*i as usize].pasta() || e.serve(&extensao(&dados, *i as usize)));
        }
        let primeira = !self.a.chegou;
        let foco = if primeira { self.aba().aqui.foco.clone() } else { self.nome_em_foco() };
        let (era, n) = (match self.foco { Some(Onde::Item(i)) => Some(i), _ => None }, self.rolagem());
        // Os escolhidos são os mesmos nomes, em outros lugares.
        let escolhidos: std::collections::HashSet<OsString> = std::mem::take(&mut self.escolhidos).into_iter().filter(|_| !primeira).map(|i| self.a.dados.arquivo(i as usize)).collect();
        self.a.dados = dados;
        self.a.ordem = ordem;
        self.a.dos_dados = self.aqui().into();
        self.a.chegou = true;
        self.a.vistos = if self.busca.is_empty() { self.a.ordem.clone() } else { motor::filtrar(&self.a.dados, &self.a.ordem, &self.busca) };
        if !escolhidos.is_empty() {
            // Só os que se veem: o que sumiu da lista não pode ir junto numa ordem.
            self.escolhidos = self.a.vistos.iter().copied().filter(|i| escolhidos.contains(&self.a.dados.arquivo(*i as usize))).collect();
            self.desde = None;
        }
        let i = foco.as_ref().and_then(|f| self.achar(f));
        if let Some(i) = self.esperado.as_ref().and_then(|n| self.achar(n)) {
            self.esperado = None;
            self.foco = Some(Onde::Item(i));
            self.mostrar_o_foco();
        } else if let Some(i) = i.or(era.filter(|_| !primeira && self.total() > 0).map(|i| i.min(self.total().max(1) - 1))) {
            if !primeira && era.is_some() || primeira && matches!(self.foco, None | Some(Onde::Item(_))) {
                let na_vista = era.map(|e| (e / self.medidas.colunas) as i64 - n as i64);
                self.foco = Some(Onde::Item(i));
                // Entrou um arquivo acima: a lista desce junto, e o foco não anda na tela.
                if let Some(v) = na_vista.filter(|v| !primeira && *v >= 0 && (*v as usize) < self.medidas.inteiras()) {
                    self.aba().aqui.rolagem = ((i / self.medidas.colunas) as i64 - v).max(0) as usize;
                }
                self.mostrar_o_foco();
            }
        } else if primeira && self.controle && matches!(self.foco, None | Some(Onde::Item(_))) {
            self.foco = (self.total() > 0).then_some(Onde::Item(0));
        }
        self.limitar();
    }

    fn achar(&self, nome: &std::ffi::OsStr) -> Option<usize> {
        use std::os::windows::ffi::OsStrExt;
        let n: Vec<u16> = nome.encode_wide().collect();
        self.a.vistos.iter().position(|i| self.a.dados.letras(*i as usize) == n)
    }

    fn limitar(&mut self) {
        let fim = self.medidas.fim(self.total());
        let r = &mut self.aba().aqui.rolagem;
        *r = (*r).min(fim);
    }

    fn mostrar_o_foco(&mut self) {
        if let Some(Onde::Item(i)) = self.foco {
            let r = self.medidas.rolar_ate(self.total(), self.rolagem(), i);
            self.aba().aqui.rolagem = r;
        }
        if let (Some(Onde::Lugar(i)), Some(c)) = (self.foco, &self.painel.cena) {
            if let Some(r) = c.lugar_na_coluna(i) {
                let h = self.medidas.lateral.h;
                self.lateral_subiu = self.lateral_subiu.clamp((r.bottom() - h).max(0.), r.y.max((r.bottom() - h).max(0.)));
            }
        }
    }

    fn buscar(&mut self, nova: String) {
        self.recado.clear();
        // Uma letra a mais só tira gente da lista que já está ali.
        let menos = !self.busca.trim().is_empty() && nova.starts_with(&self.busca);
        let de = if menos { &self.a.vistos } else { &self.a.ordem };
        let vistos = if caminho_digitado(&nova).is_some() { self.a.ordem.clone() } else { motor::filtrar(&self.a.dados, de, &nova) };
        self.a.vistos = vistos;
        self.busca = nova;
        self.escolhidos.clear();
        self.desde = None;
        self.aba().aqui.rolagem = 0;
        if matches!(self.foco, Some(Onde::Item(_))) {
            self.foco = None;
        }
    }

    fn digitar(&mut self, c: char) {
        if self.pergunta.is_some() || self.a.lendo && !self.a.chegou {
            return;
        }
        let mut s = self.edita.as_ref().map_or(&self.busca, |e| &e.texto).clone();
        match c {
            '\u{8}' if s.is_empty() && self.edita.is_some() => return,
            '\u{8}' if s.is_empty() => {
                // Sem nada para apagar, volta uma pasta, como no Explorer.
                if !digitando() {
                    self.historico(true);
                }
                return self.repintar();
            }
            '\u{8}' => drop(s.pop()),
            // Ctrl+Backspace: a palavra toda.
            '\u{7f}' => s.truncate(s.trim_end().rfind(' ').map_or(0, |i| i + 1)),
            c if c.is_control() || s.chars().count() >= 200 || c == ' ' && s.is_empty() => return,
            c => s.push(c),
        }
        if let Some(e) = &mut self.edita {
            e.texto = s;
            self.recado.clear();
            return self.repintar();
        }
        if self.busca.is_empty() {
            self.anotar();
        }
        self.buscar(s);
        self.repintar();
    }

    /// A ordem mudou: a conta vai numa thread, porque cem mil nomes levam mais que um quadro.
    fn ordenar(&mut self, ordem: Ordem, inverso: bool) {
        (self.m.ordem, self.m.inverso) = (ordem, inverso);
        if self.a.leitura.is_some() {
            // A leitura chegaria na ordem de antes: ela recomeça.
            self.pedir(None, self.a.chegou);
            return;
        }
        let (d, vez, ocultos) = (self.a.dados.clone(), self.a.vez, self.m.ocultos);
        if d.itens.len() < 2000 {
            let o = motor::ordenar(&d, ordem, inverso, ocultos);
            self.receber(d, o);
        } else {
            let _ = std::thread::Builder::new().name("matrix-ordem".into()).spawn(move || responder(vez, Volta::Ordenada(motor::ordenar(&d, ordem, inverso, ocultos))));
        }
    }

    fn trocar_modo(&mut self) {
        self.m.grade = !self.m.grade;
        let primeiro = self.rolagem() * self.medidas.colunas;
        let cabe = ((self.ancora.tudo.right - self.ancora.tudo.left) as f32, (self.ancora.faixa.top - self.ancora.tudo.top) as f32);
        self.medidas = Medidas::novas(self.ancora.faixa.bottom - self.ancora.faixa.top, cabe, self.m.grade);
        self.aba().aqui.rolagem = primeiro / self.medidas.colunas;
        self.limitar();
        self.mostrar_o_foco();
    }

    /* ---- as abas ---- */

    fn trocar_aba(&mut self, i: usize) {
        if i < self.m.abas.len() && i != self.m.aba {
            self.anotar();
            self.m.aba = i;
            self.ler_pasta(None);
        }
    }
    fn nova_aba(&mut self, caminho: Option<PathBuf>) {
        if self.m.abas.len() >= ABAS_MAX {
            self.recado = format!("Já são {ABAS_MAX} abas: feche uma antes");
            return;
        }
        self.anotar();
        let caminho = caminho.unwrap_or_else(|| self.aqui().into());
        self.m.aba += 1;
        self.m.abas.insert(self.m.aba, Aba { aqui: Parada { caminho, ..Default::default() }, ..Default::default() });
        self.ler_pasta(None);
    }
    /// `true`: era a última, e a janela fecha.
    fn fechar_aba(&mut self, i: usize) -> bool {
        if self.m.abas.len() < 2 {
            return true;
        }
        let era = self.m.aba;
        if i == era {
            self.anotar();
        }
        self.m.abas.remove(i);
        if i <= era {
            self.m.aba = era.saturating_sub(1).min(self.m.abas.len() - 1);
        }
        if i == era {
            if i == 0 {
                self.m.aba = 0;
            }
            self.ler_pasta(None);
        }
        if matches!(self.foco, Some(Onde::Aba(_))) {
            self.foco = Some(Onde::Aba(self.m.aba));
        }
        false
    }

    /* ---- usar ---- */

    fn caminho_do(&self, i: usize) -> Option<PathBuf> {
        self.a.vistos.get(i).map(|i| self.a.dos_dados.join(self.a.dados.arquivo(*i as usize)))
    }

    fn abrir_item(&mut self, i: usize) -> Feito {
        // A lista na tela ainda é a da pasta anterior.
        if !self.a.chegou {
            return Feito::default();
        }
        let (Some(p), Some(&n)) = (self.caminho_do(i), self.a.vistos.get(i)) else { return Feito::default() };
        self.foco = Some(Onde::Item(i));
        self.recado.clear();
        let t = self.a.dados.itens[n as usize];
        if t.pasta() {
            self.ir(p, t.ligacao());
            return Feito::default();
        }
        // Escolhendo, abrir um arquivo é entregá-lo: ele nunca roda.
        if self.escolha.is_some() {
            self.largar_a_escolha();
            return self.entregar();
        }
        let ext = extensao(&self.a.dados, n as usize);
        if !matches!(ext.as_str(), "lnk" | "exe" | "msi" | "iso") {
            return self.abrir_arquivo(p);
        }
        let vez = self.a.vez;
        let feito = std::thread::Builder::new().name("matrix-olhar".into()).spawn({
            let p = p.clone();
            move || {
                motor::sem_perguntas();
                responder(vez, Volta::Decidido(decidir(p, &ext)));
            }
        });
        if feito.is_err() { self.abrir_arquivo(p) } else { Feito::default() }
    }

    fn abrir_arquivo(&mut self, p: PathBuf) -> Feito {
        let tela = self.ancora.tela;
        Feito { acoes: vec![Acao::AbrirArquivo { caminho: p, tela }], espera: true, ..Default::default() }
    }

    /* ---- escolher para o Matrix ---- */

    /// O que se entregaria agora: pelo botão de baixo, ou apontando (o menu do item).
    fn a_entregar(&self, botao: bool) -> Vec<PathBuf> {
        let Some((e, _)) = &self.escolha else { return Vec::new() };
        let pasta = |p: &PathBuf| self.a.vistos.iter().find(|i| p.file_name() == Some(self.a.dados.arquivo(**i as usize).as_os_str())).is_some_and(|i| self.a.dados.itens[*i as usize].pasta());
        // O controle sempre tem uma pasta em foco, e sai dela para chegar ao botão: ali ele é o da pasta aberta.
        let aberta = botao && self.controle && e.tipo == Tipo::Pasta;
        let mut v = if e.tipo == Tipo::Salvar || aberta { Vec::new() } else { self.alvos() };
        v.retain(|p| pasta(p) == (e.tipo == Tipo::Pasta));
        match e.tipo {
            // Sem nenhuma apontada, a aberta.
            Tipo::Pasta if v.is_empty() && self.pode_mexer() => vec![self.aqui().into()],
            Tipo::Um | Tipo::Pasta => v.into_iter().take(1).collect(),
            _ => v,
        }
    }
    fn confirmar(&self) -> Option<(String, bool)> {
        let (e, _) = self.escolha.as_ref()?;
        if e.tipo == Tipo::Salvar {
            return Some(("Salvar aqui".into(), self.pode_mexer()));
        }
        let v = self.a_entregar(true);
        let dito = match &v[..] {
            [p] if e.tipo == Tipo::Pasta => format!("Usar {}", nome_da(p)),
            [_, _, ..] => format!("Escolher {}", v.len()),
            _ => "Escolher".into(),
        };
        Some((dito, !v.is_empty()))
    }
    fn entregar(&mut self) -> Feito {
        match self.escolha.as_ref().map(|e| e.0.tipo) {
            None => return Feito::default(),
            Some(Tipo::Salvar) if self.edita.as_ref().is_some_and(|e| e.salvar) => {
                return self.confirmar_o_nome();
            }
            Some(Tipo::Salvar) => {
                // Um arquivo apontado empresta o nome.
                let nome = self.alvos().pop().filter(|p| !self.alvo_e_pasta() && p.file_name().is_some()).map(|p| p.file_name().unwrap().to_string_lossy().into_owned());
                if let (Some(n), Some((e, _))) = (nome, &mut self.escolha) {
                    e.nome = n;
                }
                self.nome_para_salvar();
                return Feito::default();
            }
            Some(_) => {}
        }
        let v = self.a_entregar(true);
        if v.is_empty() {
            return Feito::default();
        }
        self.responder_escolha(v)
    }
    fn responder_escolha(&mut self, v: Vec<PathBuf>) -> Feito {
        if let Some((_, r)) = &self.escolha {
            let _ = r.send(Some(v));
        }
        Feito { fecha: true, ..Default::default() }
    }
    fn nome_para_salvar(&mut self) {
        let texto = self.escolha.as_ref().map_or(String::new(), |e| e.0.nome.clone());
        self.editar(Edita { de: None, texto, fim: String::new(), salvar: true });
    }
    /// O caminho em que salvar, com a extensão que o Matrix espera.
    fn salvar_como(&mut self, nome: String) -> Feito {
        let Some((e, _)) = &mut self.escolha else { return Feito::default() };
        let tem = Path::new(&nome).extension().is_some_and(|x| e.tipos.contains(&x.to_string_lossy().to_lowercase().as_str()));
        let nome = match e.tipos.first().filter(|_| !tem) {
            Some(t) => format!("{nome}.{t}"),
            None => nome,
        };
        e.nome = nome.clone();
        let p = self.aqui().join(nome);
        if p.exists() {
            self.largar_o_nome();
            self.perguntar(Questao::Trocar(p), 1);
            return Feito::default();
        }
        self.responder_escolha(vec![p])
    }

    fn responder_pergunta(&mut self, botao: usize) -> Feito {
        if matches!(self.pergunta, Some(Questao::Programas(..))) && botao != usize::MAX {
            return self.usar_programa(botao);
        }
        self.programas = None;
        let Some(q) = self.pergunta.take() else { return Feito::default() };
        self.foco = self.m.abas[self.m.aba].aqui.foco.clone().and_then(|f| self.achar(&f)).map(Onde::Item);
        let p = match q {
            Questao::Instalar(p) => p,
            Questao::Programas(..) => return Feito::default(),
            Questao::Trocar(p) if botao == 0 => return self.responder_escolha(vec![p]),
            Questao::Trocar(_) => {
                self.nome_para_salvar();
                return Feito::default();
            }
            Questao::Menu(v) => return v.get(botao).map_or(Feito::default(), |o| self.opcao(*o)),
            Questao::Lixeira(v) => {
                if botao == 0 {
                    self.fazer(Fazer::Lixeira, v, String::new(), None);
                }
                return Feito::default();
            }
        };
        match botao {
            0 => self.abrir_arquivo(p),
            1 => {
                self.recado = "Instalando pelo Matrix: acompanhe em Downloads".into();
                Feito { acoes: vec![Acao::InstalarArquivo { titulo: titulo_do_instalador(&p), setup: p }], ..Default::default() }
            }
            _ => Feito::default(),
        }
    }

    fn botoes(&self) -> Vec<String> {
        let v = match &self.pergunta {
            Some(Questao::Instalar(_)) => BOTOES.to_vec(),
            Some(Questao::Menu(v)) => v.iter().map(|o| o.nome()).collect(),
            Some(Questao::Lixeira(_)) => vec!["Mandar para a Lixeira", "Cancelar"],
            Some(Questao::Trocar(_)) => vec!["Salvar por cima", "Escolher outro nome"],
            Some(Questao::Programas(_, v)) => {
                let Some(v2) = v.last() else { return vec!["Cancelar".into()] };
                let volta = (v.len() > 1).then(|| "‹ Voltar".to_string());
                return volta.into_iter().chain(v2.iter().map(|i| if i.abre { format!("{} ›", i.nome) } else { i.nome.clone() })).collect();
            }
            None => Vec::new(),
        };
        v.into_iter().map(String::from).collect()
    }
    /// Os botões à vista sempre têm o que está em foco.
    fn mostrar_o_botao(&mut self) {
        if let Some(Onde::Botao(i)) = self.foco {
            self.pergunta_de = self.pergunta_de.clamp((i + 1).saturating_sub(BOTOES_A_VISTA), i);
        }
    }
    fn perguntar(&mut self, q: Questao, foco: usize) {
        self.anotar();
        // Sem item em foco, cancelar não pode voltar para o de outra hora.
        if !matches!(self.foco, Some(Onde::Item(_))) {
            self.aba().aqui.foco = None;
        }
        self.pergunta = Some(q);
        self.pergunta_de = 0;
        self.foco = Some(Onde::Botao(foco));
    }

    /* ---- escolher e mexer ---- */

    /// A lista na tela é mesmo a desta pasta?
    fn pode_mexer(&self) -> bool {
        self.a.chegou && self.a.erro.is_none() && self.a.dos_dados == self.aqui()
    }
    /// Em quem a ordem vale: os escolhidos, ou o que está em foco.
    fn alvos(&self) -> Vec<PathBuf> {
        if !self.pode_mexer() {
            return Vec::new();
        }
        let em_foco = || match self.foco {
            Some(Onde::Item(i)) => self.a.vistos.get(i).copied().into_iter().collect(),
            _ => Vec::new(),
        };
        let v: Vec<u32> = if self.escolhidos.is_empty() { em_foco() } else { self.escolhidos.iter().copied().collect() };
        v.into_iter().map(|i| self.a.dos_dados.join(self.a.dados.arquivo(i as usize))).collect()
    }
    fn alternar_escolha(&mut self, i: usize) {
        if let Some(&n) = self.a.vistos.get(i).filter(|_| self.pode_mexer()) {
            if !self.escolhidos.remove(&n) {
                self.escolhidos.insert(n);
            }
            self.desde = Some(i);
        }
    }
    /// Com o Shift: tudo entre o começo da escolha e `ate`.
    fn esticar(&mut self, ate: usize) {
        if self.pode_mexer() && ate < self.total() {
            let de = self.desde.unwrap_or(ate).min(self.total() - 1);
            self.desde = Some(de);
            self.escolhidos = self.a.vistos[de.min(ate)..=de.max(ate)].iter().copied().collect();
        }
    }
    fn largar_a_escolha(&mut self) {
        self.escolhidos.clear();
        self.desde = None;
    }

    fn abrir_menu(&mut self) {
        if self.pergunta.is_some() || !self.a.chegou {
            return;
        }
        let n = self.alvos().len();
        let mut v = Vec::new();
        if let Some((e, _)) = &self.escolha {
            // Escolhendo, só o que ajuda a escolher.
            if self.confirmar().is_some_and(|c| c.1) {
                v.push(Opcao::Entregar);
            }
            if e.tipo == Tipo::Varios && n == 1 && self.escolhidos.is_empty() {
                v.push(Opcao::Escolher);
            }
            if self.pode_mexer() {
                v.push(Opcao::NovaPasta);
            }
            v.push(Opcao::NovaAba);
            return self.perguntar(Questao::Menu(v), 0);
        }
        if n > 0 {
            if n == 1 && self.escolhidos.is_empty() {
                v.extend([Opcao::Abrir, Opcao::Escolher]);
            }
            v.extend([Opcao::Copiar, Opcao::Recortar]);
        }
        if self.pode_mexer() && acoes::ha_na_area() {
            v.push(Opcao::Colar);
        }
        if n == 1 {
            v.push(Opcao::Nome);
        }
        if n > 0 {
            v.push(Opcao::Lixeira);
        }
        if self.pode_mexer() {
            v.push(Opcao::NovaPasta);
        }
        v.push(Opcao::NovaAba);
        if self.pode_mexer() {
            // Os destes são dos outros programas.
            if n == 1 && !self.alvo_e_pasta() {
                v.push(Opcao::AbrirCom);
            }
            v.extend([Opcao::Mais, Opcao::Propriedades]);
        }
        if !obras().is_empty() {
            v.push(Opcao::Parar);
        }
        self.perguntar(Questao::Menu(v), 0);
    }

    fn opcao(&mut self, o: Opcao) -> Feito {
        match o {
            Opcao::Abrir => {
                if let Some(Onde::Item(i)) = self.foco {
                    return self.abrir_item(i);
                }
            }
            Opcao::Escolher => {
                if let Some(Onde::Item(i)) = self.foco {
                    self.alternar_escolha(i);
                }
            }
            Opcao::Copiar => self.para_a_area(false),
            Opcao::Recortar => self.para_a_area(true),
            Opcao::Colar => self.colar(),
            Opcao::Nome => self.mudar_o_nome(),
            Opcao::Lixeira => self.perguntar_da_lixeira(),
            Opcao::NovaPasta => {
                if self.pode_mexer() {
                    self.editar(Edita { de: None, texto: "Nova pasta".into(), fim: String::new(), salvar: false });
                }
            }
            Opcao::NovaAba => self.nova_aba(None),
            Opcao::Entregar if self.escolha.as_ref().is_some_and(|e| e.0.tipo == Tipo::Pasta) => {
                let v = self.a_entregar(false);
                return self.responder_escolha(v);
            }
            Opcao::Entregar => return self.entregar(),
            Opcao::Mais => self.mais_opcoes(),
            Opcao::AbrirCom | Opcao::Propriedades => {
                let mut v = self.alvos();
                if v.is_empty() {
                    v.push(self.aqui().into());
                }
                let p = self.pedido_aos_programas(crate::recado![if o == Opcao::AbrirCom { "abrir com" } else { "propriedades" }], v);
                self.chamar_programas(p);
                if let Some((_, d)) = &self.programas {
                    d.soltar();
                }
            }
            Opcao::Parar => {
                obras().iter().for_each(|o| o.3.parar());
                self.recado = "Parando…".into();
            }
        }
        Feito::default()
    }

    /// O único alvo é uma pasta?
    fn alvo_e_pasta(&self) -> bool {
        let i = match self.foco {
            _ if !self.escolhidos.is_empty() => self.escolhidos.first().copied(),
            Some(Onde::Item(i)) => self.a.vistos.get(i).copied(),
            _ => None,
        };
        i.is_some_and(|i| self.a.dados.itens[i as usize].pasta())
    }

    /* ---- as opções dos outros programas ---- */

    /// Abre o ajudante delas e diz a ele o que se quer.
    fn chamar_programas(&mut self, pedido: Recado) {
        let vez = VEZ.fetch_add(1, Ordering::AcqRel) + 1;
        ajudante::deixar_na_frente();
        let d = Distante::novo("menu", move |r| responder(vez, Volta::Programas(r)));
        d.dizer(pedido);
        self.programas = Some((vez, d));
        unsafe { SetTimer(self.hwnd, RELOGIO_DOS_PROGRAMAS, ESPERA_DOS_PROGRAMAS_MS, None) };
    }
    /// O pedido e em quem ele vale: os escolhidos, ou a pasta aberta.
    fn pedido_aos_programas(&self, antes: Recado, v: Vec<PathBuf>) -> Recado {
        antes.into_iter().chain(v.into_iter().map(Into::into)).collect()
    }
    fn mais_opcoes(&mut self) {
        let v = self.alvos();
        let titulo = match &v[..] {
            [] => nome_da(self.aqui()),
            [p] => p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()),
            v => quantos(v.len()),
        };
        let pedido = if v.is_empty() { self.pedido_aos_programas(crate::recado!["menu", "fundo"], vec![self.aqui().into()]) } else { self.pedido_aos_programas(crate::recado!["menu", "itens"], v) };
        self.perguntar(Questao::Programas(titulo, Vec::new()), 0);
        self.chamar_programas(pedido);
    }
    /// Um botão do menu deles.
    fn usar_programa(&mut self, botao: usize) -> Feito {
        let Some(Questao::Programas(_, v)) = &mut self.pergunta else { return Feito::default() };
        let volta = (v.len() > 1) as usize;
        if botao < volta {
            v.pop();
            (self.foco, self.pergunta_de) = (Some(Onde::Botao(0)), 0);
            return Feito::default();
        }
        let Some(i) = v.last().and_then(|v| v.get(botao - volta)).cloned() else { return self.responder_pergunta(usize::MAX) };
        let Some((_, d)) = &self.programas else { return Feito::default() };
        if i.abre {
            d.dizer(crate::recado!["abrir", i.qual.to_string()]);
            return Feito::default();
        }
        ajudante::deixar_na_frente();
        d.dizer(crate::recado!["usar", i.qual.to_string()]);
        d.soltar();
        // Ele continua ligado: diz se deu, e as janelas dele não fecham esta.
        let d = self.programas.take();
        self.responder_pergunta(usize::MAX);
        self.programas = d;
        Feito::default()
    }
    fn dos_programas(&mut self, r: Option<Recado>) -> Feito {
        let esperando = matches!(&self.pergunta, Some(Questao::Programas(..)));
        let sair = |j: &mut Janela, s: &str| {
            if esperando {
                j.responder_pergunta(usize::MAX);
            }
            j.programas = None;
            j.recado = s.into();
        };
        let Some(r) = r else {
            if esperando {
                sair(self, "Uma extensão de outro programa caiu, e o menu dela foi junto");
            }
            self.programas = None;
            return Feito { traz: true, ..Default::default() };
        };
        match r[0].to_str().unwrap_or("") {
            "menu" => {
                let itens = programas::itens(&r);
                if let Some(Questao::Programas(_, v)) = &mut self.pergunta {
                    let primeiro = v.is_empty();
                    if !itens.is_empty() {
                        v.push(itens);
                        (self.foco, self.pergunta_de) = (Some(Onde::Botao(!primeiro as usize)), 0);
                    } else if primeiro {
                        sair(self, "Nenhum programa tem opções para isto");
                    }
                }
            }
            "erro" => sair(self, "O Windows não conseguiu ler as opções"),
            "usado" => {
                // Desistir não é erro, e a pasta pode ter mudado.
                const DESISTIU: [i32; 3] = [0, 0x8007_04C7u32 as i32, 0x8027_0000u32 as i32];
                if !DESISTIU.contains(&ajudante::numero(&r, 1)) {
                    self.recado = "O programa não conseguiu fazer isso".into();
                }
                self.marcar_releitura();
            }
            "janela" if ajudante::dito(&r, 1) == "0" => return Feito { traz: true, ..Default::default() },
            _ => {}
        }
        Feito::default()
    }

    fn para_a_area(&mut self, mover: bool) {
        let v = self.alvos();
        if v.is_empty() {
            return;
        }
        self.recado = if !acoes::por_na_area(self.hwnd, &v, mover) {
            "O Windows não deixou copiar agora: tente de novo".into()
        } else {
            format!("{} para {}: abra a pasta e cole", quantos(v.len()), if mover { "mover" } else { "copiar" })
        };
    }
    fn colar(&mut self) {
        if !self.pode_mexer() {
            return;
        }
        match acoes::da_area(self.hwnd) {
            Some((v, mover)) => self.fazer(if mover { Fazer::Mover } else { Fazer::Copiar }, v, String::new(), mover.then(acoes::numero_da_area)),
            None => self.recado = "Não há arquivos para colar".into(),
        }
    }
    fn perguntar_da_lixeira(&mut self) {
        let v = self.alvos();
        if !v.is_empty() {
            self.perguntar(Questao::Lixeira(v), 1);
        }
    }

    fn mudar_o_nome(&mut self) {
        let mut v = self.alvos();
        let (Some(p), true) = (v.pop(), v.is_empty()) else { return };
        let pasta = self.a.vistos.iter().find(|i| p.file_name() == Some(self.a.dados.arquivo(**i as usize).as_os_str())).is_some_and(|i| self.a.dados.itens[*i as usize].pasta());
        let texto = |s: Option<&std::ffi::OsStr>| s.map_or(String::new(), |s| s.to_string_lossy().into_owned());
        let e = if pasta { Edita { texto: texto(p.file_name()), fim: String::new(), salvar: false, de: Some(p) } } else { Edita { texto: texto(p.file_stem()), fim: p.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy())), salvar: false, de: Some(p) } };
        self.editar(e);
    }
    fn editar(&mut self, e: Edita) {
        self.anotar();
        self.recado.clear();
        self.edita = Some(e);
        pedir_teclado(self);
    }
    fn largar_o_nome(&mut self) {
        if self.edita.take().is_some() {
            self.recado.clear();
            self.foco = self.m.abas[self.m.aba].aqui.foco.clone().and_then(|f| self.achar(&f)).map(Onde::Item);
        }
    }
    fn confirmar_o_nome(&mut self) -> Feito {
        let Some(e) = self.edita.clone() else { return Feito::default() };
        let nome = match acoes::nome_serve(&(e.texto.trim().to_string() + &e.fim)).and_then(|n| if e.texto.trim().is_empty() { Err("Escreva um nome") } else { Ok(n) }) {
            Ok(n) => n,
            Err(m) => {
                self.recado = m.into();
                return Feito::default();
            }
        };
        if e.salvar {
            return self.salvar_como(nome);
        }
        let era = e.de.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
        if era.as_deref() == Some(nome.as_str()) {
            self.largar_o_nome();
            return Feito::default();
        }
        // Mudar só a caixa das letras é o mesmo arquivo.
        let igual = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        if !era.is_some_and(|x| igual(&x, &nome)) && (0..self.a.dados.itens.len()).any(|i| igual(&self.a.dados.nome(i), &nome)) {
            self.recado = "Já existe um com esse nome aqui".into();
            return Feito::default();
        }
        self.largar_o_nome();
        self.largar_a_escolha();
        self.esperado = Some(nome.clone().into());
        match e.de {
            Some(p) => self.fazer(Fazer::Nome, vec![p], nome, None),
            None => self.fazer(Fazer::Pasta, Vec::new(), nome, None),
        }
        Feito::default()
    }

    fn fazer(&mut self, fazer: Fazer, itens: Vec<PathBuf>, nome: String, area: Option<u32>) {
        self.fazer_em(self.aqui().into(), fazer, itens, nome, area, None);
    }
    /// `espera`: quem soltou os arquivos aqui e quer saber quando acabou.
    fn fazer_em(&mut self, para: PathBuf, fazer: Fazer, itens: Vec<PathBuf>, nome: String, area: Option<u32>, espera: Option<Distante>) {
        self.recado.clear();
        let n = itens.len();
        let p = acoes::Pedido { fazer, itens, para, nome: nome.into() };
        let vez = VEZ.fetch_add(1, Ordering::AcqRel) + 1;
        // Quem responde é outra thread, e ela só acha a obra depois que esta a guardou.
        let mut guarda = obras();
        let obra = acoes::fazer(
            p,
            move |n| match n {
                Nota::Andou(a) => {
                    if let Some(o) = obras().iter_mut().find(|o| o.0 == vez) {
                        o.2 = a;
                    }
                    responder(0, Volta::Andou);
                }
                Nota::Pergunta(true) => {}
                Nota::Pergunta(false) => responder(0, Volta::Respondida),
            },
            move |fim| {
                obras().retain(|o| o.0 != vez);
                if let Some(d) = espera {
                    d.dizer(crate::recado!["acabou"]);
                }
                responder(0, Volta::Fez(fazer, n, area, fim));
            },
        );
        guarda.push((vez, fazer, Andamento::default(), obra));
    }
    fn fez(&mut self, fazer: Fazer, n: usize, area: Option<u32>, fim: Fim) {
        if let (Some(a), Fim::Feito) = (area, fim) {
            acoes::esvaziar_a_area(self.hwnd, a);
        }
        if fim != Fim::Feito {
            self.esperado = None;
        }
        self.recado = match (fim, fazer) {
            (Fim::Feito, Fazer::Copiar) => format!("{} {}", quantos(n), if n == 1 { "copiado" } else { "copiados" }),
            (Fim::Feito, Fazer::Mover) => format!("{} {}", quantos(n), if n == 1 { "movido" } else { "movidos" }),
            (Fim::Feito, Fazer::Lixeira) => format!("{} na Lixeira", quantos(n)),
            (Fim::Feito, _) => String::new(),
            (Fim::Parou, _) => "Parou antes do fim: o que já foi feito ficou".into(),
            (Fim::Falhou, _) => "O Windows não conseguiu fazer isso".into(),
            (Fim::SemDireitos, _) => "Nada foi feito: não deu para trabalhar sem administrador".into(),
        };
        self.marcar_releitura();
    }

    /* ---- arrastar e soltar ---- */

    /// O botão está apertado fora daqui e o cursor anda: pode ser um arrasto de outro programa. O alvo dele
    /// fica pronto por cima da janela.
    fn pode_ser_um_arrasto(&mut self) {
        let mut p = POINT::default();
        if self.levador.is_some() || self.escolha.is_some() || !botao_apertado() || unsafe { GetCursorPos(&mut p) }.is_err() {
            return;
        }
        let de = *self.saiu_em.get_or_insert(p);
        if (p.x - de.x).abs().max((p.y - de.y).abs()) > limiar() * 2 {
            self.chamar_levador();
            self.por_o_alvo();
        }
    }
    fn chamar_levador(&mut self) {
        if self.levador.is_none() {
            let vez = VEZ.fetch_add(1, Ordering::AcqRel) + 1;
            let d = Distante::novo("arrasto", move |r| responder(0, Volta::Arrasto(vez, r)));
            // Ele acaba sozinho quando a conversa fecha: derrubado, deixaria o outro programa no meio de um arrasto.
            d.soltar();
            self.levador = Some((vez, d));
        }
    }
    /// O alvo cobre o painel, sem a sombra.
    fn por_o_alvo(&self) {
        let (m, l) = (&self.medidas, &self.lugar);
        let n = |v: f32| (v as i32).to_string();
        if let Some((_, d)) = &self.levador {
            d.dizer(crate::recado!["alvo", n(l.left as f32 + m.canto.0), n(l.top as f32 + m.canto.1), n(m.w), n(m.h)]);
        }
    }

    /// O cursor andou com o botão apertado num item.
    fn comecar_arrasto(&mut self, i: usize, p: (f32, f32)) {
        let Some(&n) = self.a.vistos.get(i).filter(|_| self.pode_mexer() && self.escolha.is_none()) else { return };
        // Num dos escolhidos vão todos; noutro, só ele.
        if !self.escolhidos.contains(&n) {
            self.largar_a_escolha();
            self.foco = Some(Onde::Item(i));
        }
        (self.apertou, self.clicou_em, self.desceu) = (None, None, None);
        self.recado.clear();
        // Sem ponto ainda: assim o primeiro passo é sempre novidade, e o que se leva aparece já.
        self.arrasto = Some(Arrasto { itens: self.alvos(), deixa: arrasto::COPIAR | arrasto::MOVER, daqui: true, leva: Leva::Nos, ponto: None, teclas: (false, false), sobre: None, para: None, conta: None, vez: 0, parado: Instant::now() });
        // Já a caminho: quando o cursor sair da janela, ele tem de estar pronto.
        self.chamar_levador();
        self.arrastar(Some(p), (apertada(VK_CONTROL), apertada(VK_SHIFT)));
        unsafe { SetTimer(self.hwnd, RELOGIO_DO_ARRASTO, 50, None) };
    }

    /// A pasta em que cairia o que se soltasse em cima de `o`.
    fn pasta_em(&self, o: Option<Onde>, p: (f32, f32)) -> Option<PathBuf> {
        let daqui = || self.pode_mexer().then(|| self.aqui().to_path_buf());
        match o {
            Some(Onde::Item(i)) if self.pode_mexer() => {
                let pasta = self.a.vistos.get(i).is_some_and(|n| self.a.dados.itens[*n as usize].pasta());
                if pasta { self.caminho_do(i) } else { daqui() }
            }
            Some(Onde::Aba(i) | Onde::Fechar(i)) => self.m.abas.get(i).map(|a| a.aqui.caminho.clone()),
            Some(Onde::Lugar(i)) => self.lugares.get(i).map(|l| l.caminho.clone()),
            Some(Onde::Trilha(i)) => partes(self.aqui()).get(i).map(|p| p.1.clone()),
            Some(Onde::Subir) => self.aqui().parent().map(Path::to_path_buf),
            // O vazio da lista é a pasta aberta.
            None => {
                let l = self.medidas.lista;
                (p.0 >= l.x && p.0 < l.right() && p.1 >= l.y && p.1 < l.bottom()).then(daqui).flatten()
            }
            _ => None,
        }
    }

    /// O arrasto está em `p` (`None`: fora da janela). Só pinta quando a resposta muda.
    fn arrastar(&mut self, p: Option<(f32, f32)>, teclas: (bool, bool)) {
        let sobre = p.and_then(|p| self.em(p));
        let pasta = p.and_then(|p| self.pasta_em(sobre, p));
        let Some(a) = &mut self.arrasto else { return };
        if let Some(d) = pasta.as_ref().filter(|d| a.conta.as_ref().is_none_or(|c| (&c.0, c.1) != (*d, teclas))) {
            a.conta = Some((d.clone(), teclas, arrasto::efeito(&a.itens, d, teclas, a.deixa)));
        }
        let para = pasta.and(a.conta.as_ref()).filter(|c| c.2 != 0).map(|c| (c.0.clone(), c.2));
        if sobre != a.sobre {
            a.parado = Instant::now();
        }
        let igual = (a.ponto.is_some(), a.sobre, a.teclas) == (p.is_some(), sobre, teclas) && a.para == para;
        (a.ponto, a.sobre, a.teclas, a.para) = (p, sobre, teclas, para);
        let nos = a.leva == Leva::Nos && a.daqui;
        self.ponto = p;
        if let Some(p) = p {
            self.painel.levado_em(p);
        }
        if !igual {
            self.repintar();
            let dito = self.dito_do_arrasto();
            self.painel.levar(dito.as_ref().filter(|_| nos && p.is_some()).map(|d| (d.0.as_str(), d.1.as_str())));
        }
        let s = self.debaixo();
        self.painel.cursor(p, s);
    }

    /// O que acender debaixo do cursor.
    fn debaixo(&self) -> Option<Onde> {
        match &self.arrasto {
            // A pasta aberta inteira não acende: quem diz é o rodapé.
            Some(a) => a.sobre.filter(|o| a.para.is_some() && !matches!(o, Onde::Item(_) if a.para.as_ref().is_some_and(|p| p.0 == self.aqui()))),
            None => self.sobre.filter(|_| !self.controle),
        }
    }

    /// O que se arrasta, e o que soltar aqui faz.
    fn dito_do_arrasto(&self) -> Option<(String, String)> {
        let a = self.arrasto.as_ref()?;
        let o_que = match &a.itens[..] {
            [] => "Arquivos de outro programa".into(),
            [p] => p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned()),
            v => quantos(v.len()),
        };
        let faz = match &a.para {
            Some((p, arrasto::MOVER)) => format!("Mover para {}", nome_da(p)),
            Some((p, _)) => format!("Copiar para {}", nome_da(p)),
            None => "Leve até uma pasta, uma aba ou um lugar".into(),
        };
        Some((o_que, faz))
    }

    /// O arrasto daqui saiu da janela: passa para o Windows.
    fn passar_para_o_windows(&mut self) {
        let Some(a) = self.arrasto.as_mut().filter(|a| a.leva == Leva::Nos) else { return };
        a.leva = Leva::Passando(0);
        let itens = a.itens.clone();
        self.chamar_levador();
        self.por_o_alvo();
        if let Some((_, d)) = &self.levador {
            d.dizer(crate::recado!["levar"].into_iter().chain(itens.into_iter().map(Into::into)).collect());
        }
    }

    /// O puxador está na tela: passa a ele o botão do mouse, que continua apertado.
    fn passar_o_botao(&mut self, puxador: HWND) {
        let Some(Leva::Passando(n)) = self.arrasto.as_ref().map(|a| a.leva) else { return };
        if !botao_apertado() {
            return self.largar_arrasto();
        }
        let mut p = POINT::default();
        // Só com ele mesmo debaixo do cursor: noutra janela, isto seria um clique nela.
        let nele = ajudante::e_dele(puxador) && unsafe { GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == puxador };
        if !nele {
            if n >= 20 {
                return self.largar_arrasto();
            }
            if let Some(a) = &mut self.arrasto {
                a.leva = Leva::Passando(n + 1);
            }
            if let Some((_, d)) = &self.levador {
                d.dizer(crate::recado!["aqui"]);
            }
            return;
        }
        if let Some(a) = &mut self.arrasto {
            a.leva = Leva::Windows;
        }
        unsafe {
            ajudante::deixar_na_frente();
            let _ = ReleaseCapture();
            // Sobe e desce de uma vez: nada entra no meio, e o botão termina como a pessoa o tem.
            let (sobe, desce) = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { (MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_RIGHTDOWN) } else { (MOUSEEVENTF_LEFTUP, MOUSEEVENTF_LEFTDOWN) };
            let v = [sobe, desce].map(|f| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: f, ..Default::default() } } });
            SendInput(&v, std::mem::size_of::<INPUT>() as i32);
        }
    }

    /// O arrasto acabou, ou a pessoa desistiu.
    fn largar_arrasto(&mut self) {
        if let Some((_, d)) = self.levador.take() {
            d.dizer(crate::recado!["desistir"]);
            d.dizer(crate::recado!["sem alvo"]);
        }
        (self.arrasto, self.desceu, self.saiu_em) = (None, None, None);
        self.painel.levar(None);
        unsafe {
            let _ = KillTimer(self.hwnd, RELOGIO_DO_ARRASTO);
        }
        self.repintar();
    }

    /// Soltou aqui dentro.
    fn soltar_o_arrasto(&mut self) {
        let feito = self.arrasto.as_mut().map(|a| (std::mem::take(&mut a.itens), a.para.take()));
        self.largar_arrasto();
        if let Some((itens, Some((para, e)))) = feito.filter(|f| !f.0.is_empty()) {
            self.largar_a_escolha();
            self.receber_arquivos(para, e, itens, None);
        }
    }
    fn receber_arquivos(&mut self, para: PathBuf, efeito: u32, itens: Vec<PathBuf>, espera: Option<Distante>) {
        self.fazer_em(para, if efeito == arrasto::MOVER { Fazer::Mover } else { Fazer::Copiar }, itens, String::new(), None, espera);
        self.repintar();
    }

    /// O que o ajudante do arrasto conta.
    fn do_arrasto(&mut self, vez: u64, r: Option<Recado>) -> Feito {
        if self.levador.as_ref().is_none_or(|l| l.0 != vez) {
            // De um que já foi largado, só interessa a frente que estava com ele.
            return Feito { traz: r.is_none_or(|r| r[0] == "levado"), ..Default::default() };
        }
        let Some(r) = r else {
            // Ele caiu. O arrasto dentro da janela não precisa dele.
            self.levador = None;
            if self.arrasto.as_ref().is_some_and(|a| a.leva != Leva::Nos || !a.daqui) {
                self.largar_arrasto();
            }
            return Feito { traz: true, ..Default::default() };
        };
        let n = |i| ajudante::numero(&r, i);
        let fora = self.arrasto.as_ref().is_some_and(|a| a.daqui);
        match r[0].to_str().unwrap_or("") {
            "pegue" => self.passar_o_botao(HWND(ajudante::dito(&r, 1).parse::<isize>().unwrap_or(0) as *mut _)),
            "entrou" if !fora => {
                let itens = ajudante::caminhos(&r, 3);
                // O que ainda não é arquivo (de dentro de um zip aberto) só se copia.
                let deixa = if !itens.is_empty() { n(1) as u32 } else if n(2) == 1 { n(1) as u32 & arrasto::COPIAR } else { 0 };
                self.recado.clear();
                self.pergunta = None;
                self.arrasto = Some(Arrasto { itens, deixa, daqui: false, leva: Leva::Windows, ponto: None, teclas: (false, false), sobre: None, para: None, conta: None, vez: 0, parado: Instant::now() });
                unsafe { SetTimer(self.hwnd, RELOGIO_DO_ARRASTO, 50, None) };
            }
            "sobre" => {
                let p = (n(2) as f32 - self.lugar.left as f32 - self.medidas.canto.0, n(3) as f32 - self.lugar.top as f32 - self.medidas.canto.1);
                self.arrastar(Some(p), (n(4) == 1, n(5) == 1));
                if let Some(a) = &mut self.arrasto {
                    a.vez = n(1);
                }
                self.dizer_se_pode();
            }
            "saiu" if fora => self.arrastar(None, (false, false)),
            "saiu" => {
                self.arrasto = None;
                self.ponto = None;
                self.repintar();
            }
            "soltou" => {
                let itens = ajudante::caminhos(&r, 2);
                let para = self.arrasto.as_mut().and_then(|a| a.para.take());
                let espera = self.levador.clone().map(|l| l.1);
                self.largar_arrasto();
                if let Some((para, _)) = para {
                    self.receber_arquivos(para, n(1) as u32, itens, espera);
                } else if let Some(d) = espera {
                    d.dizer(crate::recado!["acabou"]);
                }
                self.com_ele = Some(Instant::now());
                return Feito { traz: true, ..Default::default() };
            }
            "entregue" => {
                self.largar_arrasto();
                if n(1) == 0 {
                    self.recado = "O Windows não conseguiu trazer estes arquivos".into();
                }
                self.com_ele = Some(Instant::now());
                return Feito { traz: true, ..Default::default() };
            }
            "levado" => {
                if fora {
                    self.largar_arrasto();
                }
                return Feito { traz: true, ..Default::default() };
            }
            _ => {}
        }
        Feito::default()
    }

    /// Responde ao ajudante o que soltar ali faz.
    fn dizer_se_pode(&self) {
        let (Some(a), Some((_, d))) = (&self.arrasto, &self.levador) else { return };
        let (para, e) = a.para.clone().unwrap_or_default();
        d.dizer(crate::recado!["pode", a.vez.to_string(), e.to_string(), para]);
    }

    /// De tempos em tempos durante um arrasto: a beirada rola a lista, e parado numa pasta ela abre.
    fn passo_do_arrasto(&mut self) {
        let Some(a) = &self.arrasto else { return };
        unsafe { SetTimer(self.hwnd, RELOGIO_DO_ARRASTO, 50, None) };
        // Com o cursor parado, o que está debaixo dele muda: a pasta que abriu acabou de chegar.
        if let Some(p) = a.ponto {
            let (era, teclas) = (a.para.clone(), a.teclas);
            self.arrastar(Some(p), teclas);
            if self.arrasto.as_ref().is_some_and(|a| a.vez > 0 && a.para != era) {
                self.dizer_se_pode();
            }
        }
        let Some(a) = &self.arrasto else { return };
        let (Some(p), sobre, teclas, parado) = (a.ponto, a.sobre, a.teclas, a.parado.elapsed()) else { return };
        let (l, beira) = (self.medidas.lista, 26. * self.medidas.k);
        if p.0 >= l.x && p.0 < l.right() && self.total() > 0 {
            let anda = if p.1 >= l.y && p.1 < l.y + beira { -1 } else if p.1 >= l.bottom() - beira && p.1 < l.bottom() + beira { 1 } else { 0 };
            let era = self.rolagem();
            // Os cartões são altos: um passo a cada 50 ms seria uma corrida.
            if anda != 0 && (!self.m.grade || parado.as_millis() / 50 % 4 == 0) {
                self.rolar(anda);
                if self.rolagem() != era {
                    self.repintar();
                    return self.arrastar(Some(p), teclas);
                }
            }
        }
        if parado < PARADO_ABRE {
            return;
        }
        let vai = match sobre {
            Some(Onde::Aba(i)) if i != self.m.aba => {
                self.trocar_aba(i);
                true
            }
            Some(Onde::Voltar) => self.historico(true),
            Some(Onde::Avancar) => self.historico(false),
            Some(Onde::Item(_) | Onde::Lugar(_) | Onde::Trilha(_) | Onde::Subir) => match self.pasta_em(sobre, p) {
                Some(d) if d != self.aqui() && !self.arrasto.as_ref().is_some_and(|a| a.itens.contains(&d)) => {
                    self.ir(d, false);
                    true
                }
                _ => false,
            },
            _ => false,
        };
        if let Some(a) = &mut self.arrasto {
            a.parado = Instant::now();
        }
        if vai {
            self.repintar();
            self.arrastar(Some(p), teclas);
        }
    }

    fn usar(&mut self, o: Onde) -> Feito {
        match o {
            Onde::Aba(i) => self.trocar_aba(i),
            Onde::Fechar(i) => return Feito { fecha: self.fechar_aba(i), ..Default::default() },
            Onde::NovaAba => self.nova_aba(None),
            Onde::Voltar => drop(self.historico(true)),
            Onde::Avancar => drop(self.historico(false)),
            Onde::Subir => self.subir(),
            Onde::Trilha(i) => {
                if let Some((_, p)) = partes(self.aqui()).get(i).cloned() {
                    // O nome por onde se desceu fica em foco lá.
                    let filho = partes(self.aqui()).get(i + 1).and_then(|p| p.1.file_name().map(|n| n.to_os_string()));
                    if p != self.aqui() {
                        self.ir(p, false);
                        self.aba().aqui.foco = filho;
                    }
                }
            }
            Onde::Busca => pedir_teclado(self),
            Onde::Modo => self.trocar_modo(),
            Onde::Lugar(i) => {
                if let Some(l) = self.lugares.get(i).cloned() {
                    self.ir(l.caminho, false);
                }
            }
            Onde::Coluna(i) => {
                let o = Ordem::TODAS[i.min(3)];
                self.ordenar(o, o == self.m.ordem && !self.m.inverso);
            }
            Onde::Item(i) => return self.abrir_item(i),
            Onde::Botao(i) => return self.responder_pergunta(i),
            Onde::Rolagem => {}
            Onde::Confirmar => return self.entregar(),
            Onde::Desistir => return Feito { fecha: true, ..Default::default() },
        }
        Feito::default()
    }

    /// Enter com algo digitado: um caminho, ou o primeiro que a busca achou.
    fn enter(&mut self) -> Feito {
        if self.edita.is_some() {
            return self.confirmar_o_nome();
        }
        if let (Some(p), None | Some(Onde::Busca)) = (caminho_digitado(&self.busca), self.foco) {
            self.ir(p, false);
            return Feito::default();
        }
        match self.foco.filter(|f| *f != Onde::Busca) {
            Some(o) => self.usar(o),
            None if self.busca.trim().is_empty() => Feito::default(),
            None if self.total() > 0 => self.abrir_item(0),
            // Aqui não há: se o índice do PC souber onde está, vai até lá.
            None => {
                if let Some(p) = crate::arquivos_indice::buscar(self.busca.trim(), 1).and_then(|mut v| v.pop()) {
                    if let Some(pai) = p.parent() {
                        self.ir(pai.into(), false);
                        self.aba().aqui.foco = p.file_name().map(|n| n.to_os_string());
                    }
                }
                Feito::default()
            }
        }
    }

    /// B e Esc: desfaz o último passo, do menor para o maior. `true`: fechar a janela.
    fn voltar(&mut self) -> bool {
        if matches!(&self.pergunta, Some(Questao::Programas(_, v)) if v.len() > 1) {
            // Um menu de dentro volta ao de fora.
            self.usar_programa(0);
        } else if self.pergunta.is_some() {
            self.responder_pergunta(usize::MAX);
        } else if self.edita.is_some() {
            self.largar_o_nome();
        } else if !self.escolhidos.is_empty() {
            self.largar_a_escolha();
        } else if !self.busca.is_empty() {
            self.buscar(String::new());
            let foco = self.aba().aqui.foco.clone();
            self.foco = foco.and_then(|f| self.achar(&f)).map(Onde::Item).or((self.controle && self.total() > 0).then_some(Onde::Item(0)));
            self.mostrar_o_foco();
        } else if !self.historico(true) {
            return self.fechar_aba(self.m.aba);
        }
        false
    }

    /* ---- andar ---- */

    fn paginar(&mut self, para_baixo: bool) {
        let passo = self.medidas.inteiras() * self.medidas.colunas;
        if self.total() == 0 || self.pergunta.is_some() {
            return;
        }
        let i = match self.foco {
            Some(Onde::Item(i)) => i,
            _ => self.rolagem() * self.medidas.colunas,
        };
        let novo = if para_baixo { (i + passo).min(self.total() - 1) } else { i.saturating_sub(passo) };
        let anda = (novo / self.medidas.colunas) as i64 - (i / self.medidas.colunas) as i64;
        let r = (self.rolagem() as i64 + anda).max(0) as usize;
        self.aba().aqui.rolagem = r;
        self.foco = Some(Onde::Item(novo));
        self.limitar();
        self.mostrar_o_foco();
    }

    fn rolar(&mut self, linhas: i32) {
        let r = (self.rolagem() as i64 + linhas as i64).max(0) as usize;
        self.aba().aqui.rolagem = r;
        self.limitar();
    }

    /// Os botões do alto, da esquerda para a direita.
    fn do_alto(&self) -> Vec<Onde> {
        let trilha = self.painel.cena.as_ref().map_or(Vec::new(), |c| (0..c.trilha.len()).map(Onde::Trilha).filter(|o| c.lugar(*o).is_some()).collect());
        [Onde::Voltar, Onde::Avancar, Onde::Subir].into_iter().chain(trilha).chain([Onde::Busca, Onde::Modo]).collect()
    }

    fn andar(&mut self, dx: i32, dy: i32) {
        self.foco = Some(self.vizinho(dx, dy));
        self.mostrar_o_foco();
        self.mostrar_o_botao();
    }

    fn vizinho(&self, dx: i32, dy: i32) -> Onde {
        let (n, cs) = (self.total(), self.medidas.colunas);
        // O item de que se saiu, se ainda se vê; senão o primeiro à vista.
        let vista = self.medidas.a_vista(n, self.rolagem());
        let na_lista = || if n > 0 { Onde::Item(vista.start) } else { Onde::Lugar(0) };
        let lugar_daqui = || Onde::Lugar(self.lugares.iter().position(|l| l.caminho == self.aqui()).unwrap_or(0));
        let andar_em = |v: &[Onde], o: Onde, d: i32| {
            let i = v.iter().position(|x| *x == o).unwrap_or(0) as i32;
            v[(i + d).clamp(0, v.len() as i32 - 1) as usize]
        };
        if self.pergunta.is_some() {
            let i = if let Some(Onde::Botao(i)) = self.foco { i as i32 + dy } else { 0 };
            return Onde::Botao(i.clamp(0, self.botoes().len().max(1) as i32 - 1) as usize);
        }
        let alto = self.do_alto();
        let abas: Vec<Onde> = (0..self.m.abas.len()).map(Onde::Aba).chain([Onde::NovaAba]).collect();
        match self.foco.unwrap_or(Onde::Rolagem) {
            Onde::Item(i) if n > 0 => {
                let i = i.min(n - 1);
                match (dx, dy) {
                    (-1, _) if i % cs == 0 => lugar_daqui(),
                    (-1, _) => Onde::Item(i - 1),
                    (1, _) if cs > 1 => Onde::Item((i + 1).min(n - 1)),
                    (_, -1) if i < cs => *alto.iter().rev().find(|o| matches!(o, Onde::Trilha(_))).unwrap_or(&Onde::Subir),
                    (_, -1) => Onde::Item(i - cs),
                    // Da penúltima fileira se chega à última, mesmo que ela não tenha esta coluna.
                    (_, 1) if i + cs < n => Onde::Item(i + cs),
                    (_, 1) if i / cs < (n - 1) / cs => Onde::Item(n - 1),
                    (_, 1) if self.escolha.is_some() => Onde::Confirmar,
                    _ => Onde::Item(i),
                }
            }
            Onde::Lugar(i) => match (dx, dy) {
                (1, _) => na_lista(),
                (_, -1) if i == 0 => Onde::Voltar,
                (_, -1) => Onde::Lugar(i - 1),
                (_, 1) if i + 1 >= self.lugares.len() && self.escolha.is_some() => Onde::Desistir,
                (_, 1) => Onde::Lugar((i + 1).min(self.lugares.len().max(1) - 1)),
                _ => Onde::Lugar(i),
            },
            o @ (Onde::Confirmar | Onde::Desistir) => match (dx, dy) {
                (_, -1) if n > 0 => Onde::Item(vista.end - 1),
                (_, -1) => na_lista(),
                (-1, _) => Onde::Desistir,
                (1, _) => Onde::Confirmar,
                _ => o,
            },
            o @ (Onde::Aba(_) | Onde::NovaAba | Onde::Fechar(_)) => match (dx, dy) {
                (_, 1) => Onde::Voltar,
                (d, 0) => andar_em(&abas, o, d),
                _ => o,
            },
            o if alto.contains(&o) => match (dx, dy) {
                (_, -1) => Onde::Aba(self.m.aba),
                (_, 1) if matches!(o, Onde::Voltar | Onde::Avancar | Onde::Subir) => lugar_daqui(),
                (_, 1) => na_lista(),
                (d, _) => andar_em(&alto, o, d),
            },
            _ => na_lista(),
        }
    }

    /* ---- o que se vê ---- */

    /// `n`: o lugar na lista; `i`: qual dos lidos.
    fn linha(&self, n: usize, i: u32, pedidos: &mut [Vec<icones::Pedido>; 2]) -> Linha {
        let i = i as usize;
        let (d, t) = (&self.a.dados, self.a.dados.itens[i]);
        let ext = if t.pasta() { String::new() } else { extensao(d, i) };
        let caminho = self.a.dos_dados.join(d.arquivo(i));
        let lado = self.medidas.icone();
        // De um arquivo na nuvem, só o ícone da extensão: abri-lo o baixaria.
        let p = icones::do_item(&caminho, t.pasta(), if t.na_nuvem() { "" } else { &ext }, lado);
        let mini = (!t.pasta() && !t.na_nuvem() && icones::tem_miniatura(&ext)).then(|| icones::da_miniatura(&caminho, t.data, lado));
        let numero = |p: &icones::Pedido| {
            use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
            BuildHasherDefault::<DefaultHasher>::default().hash_one(&p.chave).max(1)
        };
        let tam = if t.pasta() { crate::arquivos_indice::tamanho_da_pasta(&caminho) } else { Some(t.tamanho) };
        let mut l = Linha { nome: d.nome(i), tipo: tipo(&ext, t.pasta(), t.ligacao()), data: data(t.data), tamanho: tam.map_or(String::new(), tamanho), fraco: t.oculto(), ligacao: t.ligacao(), escolhida: self.escolhidos.contains(&(i as u32)), icone: Imagem { chave: numero(mini.as_ref().unwrap_or(&p)), ..Default::default() } };
        if self.painel.pintada(self.pasta_na_tela(), &self.medidas, n, &l) {
            return l;
        }
        let pronto = |p: &icones::Pedido| self.icones.pegar(&p.chave).map(|b| Imagem { chave: numero(p), pontos: Some(b), vem: false });
        l.icone = mini.as_ref().and_then(pronto).or_else(|| pronto(&p)).unwrap_or_else(|| Imagem { vem: self.icones.vem(&p.chave), ..Default::default() });
        pedidos[0].push(p);
        pedidos[1].extend(mini);
        l
    }

    fn lateral(&self) -> Vec<Lateral> {
        let mut v = Vec::new();
        let mut grupo: Option<Grupo> = None;
        for (i, l) in self.lugares.iter().enumerate() {
            if grupo != Some(l.grupo) {
                grupo = Some(l.grupo);
                v.push(Lateral { nome: l.grupo.nome().into(), ..Default::default() });
            }
            let (cheio, em_baixo) = match l.espaco {
                Some((livre, total)) => (Some(1. - livre as f32 / total as f32), format!("{} livres de {}", tamanho(livre), tamanho(total))),
                None => (None, String::new()),
            };
            v.push(Lateral { nome: l.nome.clone(), sinal: l.sinal, em_baixo, cheio, qual: Some(i), aqui: l.caminho == self.aqui() });
        }
        v
    }

    fn vazio(&self) -> Option<(String, String)> {
        if let Some(e) = &self.a.erro {
            let (t, d) = e.frase();
            return Some((t, d.into()));
        }
        if self.total() > 0 {
            return None;
        }
        if self.a.lendo {
            return Some(("Abrindo a pasta…".into(), String::new()));
        }
        if !self.busca.trim().is_empty() {
            return Some((format!("Nada com \"{}\" nesta pasta", self.busca.trim()), "A busca olha só os nomes daqui, sem entrar nas pastas.".into()));
        }
        if self.escolha.as_ref().is_some_and(|e| !e.0.tipos.is_empty() || e.0.tipo == Tipo::Pasta) && !self.a.dados.itens.is_empty() {
            return Some(("Nada daqui serve".into(), "Há arquivos nesta pasta, mas não do tipo pedido.".into()));
        }
        let ocultos = self.a.dados.itens.len();
        Some(("Esta pasta está vazia".into(), if ocultos > 0 { format!("{} ocultos: Ctrl+H mostra", milhar(ocultos)) } else { String::new() }))
    }

    fn rodape(&self) -> String {
        if let Some((o_que, faz)) = self.dito_do_arrasto() {
            let resto = if self.arrasto.as_ref().is_some_and(|a| a.para.is_some()) { "Ctrl copia, Shift move, Esc desiste" } else { "Esc desiste" };
            return format!("{o_que} · {faz} · {resto}");
        }
        if !self.recado.is_empty() {
            return self.recado.clone();
        }
        if let Some((e, _)) = self.escolha.as_ref().filter(|_| self.edita.as_ref().is_none_or(|e| e.salvar)) {
            let tipos = if e.tipos.is_empty() { String::new() } else { format!(" · {}", e.tipos.join(", ")) };
            return format!("{}{tipos}", e.titulo);
        }
        if let Some(e) = &self.edita {
            let fim = if e.fim.is_empty() { String::new() } else { format!(" (o {} continua)", e.fim) };
            return format!("{}{fim}: Enter confirma, Esc desiste", if e.de.is_some() { "Escreva o nome novo" } else { "Escreva o nome da pasta" });
        }
        if let Some(s) = self.obra() {
            return s;
        }
        if !self.escolhidos.is_empty() {
            return format!("{} {}", quantos(self.escolhidos.len()), if self.escolhidos.len() == 1 { "escolhido" } else { "escolhidos" });
        }
        if self.a.erro.is_some() || !self.a.chegou {
            return String::new();
        }
        let (n, tudo) = (self.total(), self.a.ordem.len());
        let itens = |n: usize| format!("{} {}", milhar(n), if n == 1 { "item" } else { "itens" });
        let mut s = if self.busca.trim().is_empty() || n == tudo { itens(tudo) } else { format!("{} de {}", milhar(n), itens(tudo)) };
        let ocultos = self.a.dados.itens.len() - tudo;
        if ocultos > 0 {
            s += &format!(" · {} {}", milhar(ocultos), if ocultos == 1 { "oculto" } else { "ocultos" });
        }
        if self.a.lendo {
            s += " · lendo o resto…";
        }
        s
    }

    /// O que está sendo feito, para o rodapé.
    fn obra(&self) -> Option<String> {
        let v = obras();
        let (_, fazer, a, _) = v.last()?;
        let o_que = match fazer {
            Fazer::Copiar => "Copiando",
            Fazer::Mover => "Movendo",
            Fazer::Lixeira => "Mandando para a Lixeira",
            // Num instante: dizer só piscaria.
            Fazer::Nome | Fazer::Pasta => return None,
        };
        let quanto = if a.parte > 0. { format!(" {:.0}%", (a.parte * 100.).floor()) } else { "…".into() };
        let resto = if v.len() > 1 { format!(" (e mais {})", v.len() - 1) } else { String::new() };
        Some(format!("{o_que}{quanto}{resto}{}{}", if a.nome.is_empty() { "" } else { ": " }, a.nome))
    }
    fn andamento(&self) -> Option<f32> {
        obras().iter().rev().find(|o| matches!(o.1, Fazer::Copiar | Fazer::Mover | Fazer::Lixeira)).map(|o| o.2.parte)
    }

    fn dicas(&self) -> Vec<(Vec<Button>, &'static str)> {
        if !self.controle {
            return Vec::new();
        }
        if self.pergunta.is_some() {
            return vec![(vec![Button::Accept], "Escolher"), (vec![Button::Back], "Cancelar")];
        }
        use Button::*;
        if self.edita.is_some() {
            return vec![(vec![Accept], "Confirmar"), (vec![Search], "Teclado"), (vec![Back], "Desistir")];
        }
        if self.escolha.is_some() {
            return vec![(vec![Accept], if self.escolhidos.is_empty() { "Abrir" } else { "Marcar" }), (vec![Menu], "Opções"), (vec![Back], "Voltar")];
        }
        if !self.escolhidos.is_empty() {
            return vec![(vec![Accept], "Escolher"), (vec![Menu], "Opções"), (vec![Back], "Largar"), (vec![LeftTrigger, RightTrigger], "Página")];
        }
        let mut v = vec![(vec![Accept], "Abrir"), (vec![Back], "Voltar"), (vec![Alternate], "Ordem"), (vec![Search], "Buscar"), (vec![Menu], "Opções")];
        if self.m.abas.len() > 1 {
            v.push((vec![LeftShoulder, RightShoulder], "Aba"));
        }
        v.push((vec![LeftTrigger, RightTrigger], "Página"));
        v
    }

    fn cena(&mut self) -> Cena {
        let n = self.total();
        let vista = self.medidas.a_vista(n, self.rolagem());
        // Uma fileira de sobra de cada lado, para a rolagem não mostrar um vazio.
        let c = self.medidas.colunas;
        let com_sobra = vista.start.saturating_sub(c)..(vista.end + c).min(n);
        let mut pedidos: [Vec<icones::Pedido>; 2] = Default::default();
        let linhas: Vec<(usize, Linha)> = com_sobra.map(|i| (i, self.linha(i, self.a.vistos[i], &mut pedidos))).collect();
        let [mut p, minis] = pedidos;
        p.extend(minis);
        self.icones.querer(p);
        let trilha: Vec<String> = partes(self.aqui()).into_iter().map(|p| p.0).collect();
        let vazio = self.vazio();
        let a = &self.m.abas[self.m.aba];
        let mut cena = Cena {
            medidas: self.medidas,
            cores: self.ancora.cores.clone(),
            fechado: self.ancora.fechado,
            abas: self.m.abas.iter().map(|a| nome_da(&a.aqui.caminho)).collect(),
            aba: self.m.aba,
            pode: [!a.atras.is_empty(), !a.frente.is_empty(), a.aqui.caminho.parent().is_some()],
            trilha_em: self.painel.medir_trilha(&trilha, &self.medidas),
            trilha,
            busca: self.edita.as_ref().map_or(&self.busca, |e| &e.texto).clone(),
            nome_de: self.edita.as_ref().map(|e| if e.salvar { "Nome do arquivo" } else if e.de.is_some() { "Nome novo" } else { "Nome da pasta" }),
            lateral: self.lateral(),
            lateral_subiu: 0.,
            ordem: (self.m.ordem as usize, self.m.inverso),
            pasta: self.pasta_na_tela(),
            total: n,
            rolagem: a.aqui.rolagem,
            linhas,
            vazio,
            rodape: self.rodape(),
            andamento: self.andamento(),
            dicas: self.dicas(),
            controle: if PLAYSTATION.load(Ordering::Relaxed) { Family::PlayStation } else { Family::Xbox },
            foco: self.foco,
            confirmar: self.confirmar(),
            pergunta: self.pergunta.as_ref().map(|q| {
                let nome = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let (titulo, texto) = match q {
                    Questao::Instalar(p) => (nome(p), "O Matrix pode instalar este sozinho, na pasta de jogos. Se for um repack, as partes já usadas são apagadas enquanto ele instala: para guardar os arquivos, abra no Windows.".into()),
                    Questao::Menu(_) => {
                        // Com a pergunta na frente, o foco é dela: o item é o anotado.
                        let um = self.m.abas[self.m.aba].aqui.foco.as_ref().map(|n| n.to_string_lossy().into_owned());
                        (if self.escolhidos.is_empty() { um.unwrap_or_else(|| nome_da(self.aqui())) } else { quantos(self.escolhidos.len()) }, String::new())
                    }
                    Questao::Programas(t, v) => (t.clone(), if v.is_empty() { "Perguntando aos outros programas…".into() } else { String::new() }),
                    Questao::Trocar(p) => (nome(p), "Já existe um com este nome aqui. Salvar por cima troca o que está nele.".into()),
                    Questao::Lixeira(v) => (if let [p] = &v[..] { nome(p) } else { quantos(v.len()) }, "Vai para a Lixeira do Windows, de onde dá para restaurar. O que não couber nela o Windows pergunta antes de apagar.".into()),
                };
                let todos = self.botoes();
                let tantos = todos.len();
                let de = self.pergunta_de.min(tantos.saturating_sub(BOTOES_A_VISTA));
                Pergunta { titulo, texto, botoes: todos.into_iter().skip(de).take(BOTOES_A_VISTA).collect(), de, tantos }
            }),
        };
        self.lateral_subiu = self.lateral_subiu.clamp(0., (cena.lateral_alta() - self.medidas.lateral.h).max(0.));
        cena.lateral_subiu = self.lateral_subiu;
        cena
    }

    fn pasta_na_tela(&self) -> u64 {
        if self.a.chegou { self.a.vez } else { 0 }
    }

    /// Pinta agora, ou assim que a pintura anterior estiver na tela: rolando depressa, o que ficou no meio
    /// não seria visto, e pintá-lo empilhava folhas à espera (170 MB; com o processador ocupado, 276).
    fn repintar(&mut self) {
        let espera = self.pintou_em.elapsed();
        // Duas podem andar juntas: a janela vazia não atrasa a lista que chega logo depois dela.
        if self.pinturas.wrapping_sub(self.mostradas) >= 2 && espera < ESPERA_DA_PINTURA || self.painel.ocupado() && espera < PACIENCIA {
            if !std::mem::replace(&mut self.falta_pintar, true) {
                unsafe { SetTimer(self.hwnd, RELOGIO_DA_PINTURA, 10, None) };
            }
            return;
        }
        self.pintar();
    }

    /// A pintura anterior chegou ao compositor.
    fn mostrada(&mut self, vez: u32) {
        self.mostradas = vez;
        if self.falta_pintar {
            self.repintar();
        }
    }

    fn pintar(&mut self) {
        self.falta_pintar = false;
        self.pintar_ja();
        self.pinturas = self.pinturas.wrapping_add(1);
        self.pintou_em = Instant::now();
        let (h, vez) = (self.hwnd.0 as usize, self.pinturas as usize);
        let pediu = self.painel.quando_mostrar(move || {
            let _ = unsafe { PostMessageW(HWND(h as *mut _), MOSTRADA, WPARAM(vez), LPARAM(0)) };
        });
        if !pediu {
            self.mostradas = self.pinturas;
        }
        unsafe { SetTimer(self.hwnd, RELOGIO_DO_DESCANSO, DESCANSO_MS, None) };
    }

    fn pintar_ja(&mut self) {
        let c = self.cena();
        self.painel.mostrar(c);
        if std::mem::take(&mut self.painel.refazer_icones) {
            let c = self.cena();
            self.painel.mostrar(c);
            self.painel.refazer_icones = false;
        }
        // A lista andou debaixo de um cursor parado.
        if let (Some(p), None) = (self.ponto, self.apertou) {
            self.sobre = self.em(p);
        }
        let (p, s) = (self.ponto, self.debaixo());
        self.painel.cursor(p, s);
    }

    /// O que há neste ponto da janela.
    fn em(&self, p: (f32, f32)) -> Option<Onde> {
        self.painel.cena.as_ref()?.em(p)
    }

    /* ---- o que chega das outras threads ---- */

    fn chegou(&mut self) -> Feito {
        let mut feito = Feito::default();
        let mut pintar = false;
        for (vez, v) in std::mem::take(&mut *CHEGARAM.lock().unwrap_or_else(|e| e.into_inner())) {
            if let Volta::Lugares(l) = v {
                self.lugares = l;
                pintar = true;
                continue;
            }
            if let Volta::Fez(fazer, n, area, fim) = v {
                self.fez(fazer, n, area, fim);
                pintar = true;
                continue;
            }
            if let Volta::Andou | Volta::Respondida = v {
                feito.traz |= matches!(v, Volta::Respondida);
                pintar = true;
                continue;
            }
            if let Volta::Arrasto(vez, r) = v {
                let f = self.do_arrasto(vez, r);
                feito.traz |= f.traz;
                continue;
            }
            if let Volta::Programas(r) = v {
                if self.programas.as_ref().is_some_and(|p| p.0 == vez) {
                    let f = self.dos_programas(r);
                    feito.traz |= f.traz;
                    pintar = true;
                }
                continue;
            }
            if vez != self.a.vez {
                continue;
            }
            // Um aviso que não se desenha não apaga o desenho pedido por outro da mesma leva.
            let antes = std::mem::replace(&mut pintar, true);
            match v {
                Volta::Pasta(Chegou::Parte(d, o)) => self.receber(d, o),
                Volta::Pasta(Chegou::Pronta(l)) => {
                    self.a.leitura = None;
                    self.a.lendo = false;
                    self.a.erro = None;
                    self.a.levou = l.levou;
                    self.a.lida_as = Some(l.hora);
                    self.a.real = l.real;
                    // A junção voltava para trás: o caminho é o de verdade, e não mais fundo.
                    if l.onde != self.aqui() {
                        self.aba().aqui.caminho = l.onde;
                    }
                    let relida = std::mem::take(&mut self.a.relendo);
                    if !relida || *self.a.dados != *l.dados || self.a.ordem != l.ordem {
                        self.receber(l.dados, l.ordem);
                    }
                    if std::mem::take(&mut self.a.mudou_no_meio) || self.escapou() {
                        self.marcar_releitura();
                    }
                }
                Volta::Pasta(Chegou::Falhou(e)) => {
                    let vez = self.a.vez;
                    self.largar_a_pasta();
                    self.a = Aberta { vez, dos_dados: self.aqui().into(), erro: Some(e), chegou: true, ..Default::default() };
                    if matches!(self.foco, Some(Onde::Item(_))) {
                        self.foco = self.controle.then_some(Onde::Voltar);
                    }
                }
                Volta::Ordenada(o) => {
                    let d = self.a.dados.clone();
                    if self.a.leitura.is_none() {
                        self.receber(d, o);
                    }
                }
                Volta::Ouvindo(h, hora) => {
                    pintar = antes;
                    self.a.ouvida_as = Some(hora);
                    if self.escapou() {
                        self.marcar_releitura();
                    }
                    if let Some(v) = &mut self.a.vigia {
                        v.alca = h;
                        self.a.aviso_do_disco = unsafe { avisar_se_o_disco_sair(self.hwnd, h) };
                    }
                }
                Volta::Aviso(Aviso::Mudou) => {
                    pintar = antes;
                    self.marcar_releitura();
                }
                Volta::Aviso(Aviso::Perdeu) => {
                    // Ler de novo é o que diz se a pasta sumiu ou se só o aviso acabou.
                    pintar = antes;
                    self.largar_a_pasta();
                    self.marcar_releitura();
                }
                Volta::Decidido(Decisao::Entrar(p)) => self.ir(p, true),
                Volta::Decidido(Decisao::Abrir(p)) => feito = self.abrir_arquivo(p),
                Volta::Decidido(Decisao::Oferecer(p)) => {
                    self.perguntar(Questao::Instalar(p), 0);
                }
                Volta::Lugares(_) | Volta::Fez(..) | Volta::Andou | Volta::Respondida | Volta::Arrasto(..) | Volta::Programas(_) => {}
            }
        }
        if pintar {
            self.repintar();
        }
        feito
    }

    /// Algo mudou depois da leitura e antes de o aviso valer? Só a primeira leitura pode ter perdido isso.
    fn escapou(&mut self) -> bool {
        let (Some(l), Some(o)) = (self.a.lida_as, self.a.ouvida_as) else { return false };
        self.a.ouvida_as = None;
        l < o
    }

    /// Lê de novo daqui a pouco: um programa que grava mil arquivos avisa mil vezes. Uma pasta que demora
    /// para ler espera mais, e nunca passa um quarto do tempo sendo relida.
    fn marcar_releitura(&mut self) {
        let espera = 120 + self.a.levou.as_millis().min(3000) as u32 * 3;
        if !std::mem::replace(&mut self.a.marcada, true) {
            unsafe { SetTimer(self.hwnd, RELOGIO_DE_RELER, espera, None) };
        }
    }

    /// Um disco chegou, vai sair ou saiu.
    fn disco(&mut self, o_que: u32, dados: isize) {
        let este = || unsafe {
            let c = dados as *const DEV_BROADCAST_HDR;
            !c.is_null() && (*c).dbch_devicetype == DBT_DEVTYP_HANDLE
        };
        match o_que {
            DBT_DEVICEQUERYREMOVE if este() => {
                // "Remover com segurança": a pasta é largada antes da resposta, ou o Windows recusaria.
                self.a.leitura = None;
                if let Some(v) = self.a.vigia.take() {
                    v.largar_ja();
                }
            }
            DBT_DEVICEQUERYREMOVEFAILED if este() => {
                self.largar_a_pasta();
                self.ler_pasta(None);
            }
            DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE => {
                reler_lugares();
                if este() || self.a.erro.is_some() || !self.a.dos_dados.starts_with(r"C:\") {
                    self.marcar_releitura();
                }
            }
            _ => {}
        }
    }
}

unsafe fn avisar_se_o_disco_sair(janela: HWND, pasta: usize) -> isize {
    let f = DEV_BROADCAST_HANDLE { dbch_size: std::mem::size_of::<DEV_BROADCAST_HANDLE>() as u32, dbch_devicetype: DBT_DEVTYP_HANDLE.0, dbch_handle: HANDLE(pasta as *mut _), ..Default::default() };
    RegisterDeviceNotificationW(HANDLE(janela.0), &f as *const _ as *const _, DEVICE_NOTIFY_WINDOW_HANDLE).map_or(0, |h| h.0 as isize)
}

/// Busca com o controle: o teclado da área de trabalho digita aqui.
fn pedir_teclado(j: &mut Janela) {
    j.foco = Some(Onde::Busca);
    if j.controle {
        let _ = TECLADO.compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire);
    }
}

/// O que se fez vira fechar a janela e pedidos ao laço.
fn acabar(f: Option<Feito>) -> Vec<Acao> {
    let Some(f) = f else { return Vec::new() };
    if f.fecha {
        fechar();
    } else if f.espera {
        fechar_esperando();
    } else if f.traz && com(|j| j.frente() == Frente::Fica && j.com_ele.is_some_and(|t| t.elapsed() < VOLTA_DA_FRENTE)).unwrap_or(false) {
        trazer();
    }
    f.acoes
}

/* ---------------- o controle ---------------- */

/// Um botão do controle com a janela aberta. Devolve o que o laço deve fazer.
pub fn entrada(kind: crate::input::Kind) -> Vec<Acao> {
    use crate::input::{Direction, Kind};
    crate::mouse_controle::anotar_uso();
    // O teclado está com os botões, ou acabou de fechar com este mesmo aperto.
    if digitando() || relogio().saturating_sub(TECLADO_FECHOU.load(Ordering::Acquire)) < 200 {
        return Vec::new();
    }
    crate::barra_console::marcar_controle();
    acabar(com(|j| {
        j.controle = true;
        let mut f = Feito::default();
        let livre = j.pergunta.is_none();
        if j.edita.is_some() && !matches!(kind, Kind::Accept | Kind::Back | Kind::Search) {
            return f;
        }
        match kind {
            Kind::Accept if j.edita.is_some() => f = j.confirmar_o_nome(),
            // Escolhendo vários, o A marca; abrir é de um só.
            Kind::Accept if livre && !j.escolhidos.is_empty() && matches!(j.foco, Some(Onde::Item(_))) => {
                if let Some(Onde::Item(i)) = j.foco {
                    j.alternar_escolha(i);
                }
            }
            Kind::Move(d) => {
                let (dx, dy) = match d { Direction::Left => (-1, 0), Direction::Right => (1, 0), Direction::Up => (0, -1), Direction::Down => (0, 1) };
                j.andar(dx, dy);
            }
            Kind::Accept => {
                if let Some(o) = j.foco {
                    j.painel.apertar(o, None);
                    f = j.usar(o);
                } else {
                    j.andar(0, 1);
                }
            }
            Kind::Back => f.fecha = j.voltar(),
            Kind::Search if livre => pedir_teclado(j),
            Kind::Alternate if livre => j.ordenar(j.m.ordem.seguinte(), false),
            Kind::Menu if livre => j.abrir_menu(),
            Kind::TabPrev | Kind::TabNext if livre && j.m.abas.len() > 1 => {
                let n = j.m.abas.len();
                j.trocar_aba((j.m.aba + if kind == Kind::TabNext { 1 } else { n - 1 }) % n);
            }
            Kind::FilterPrev | Kind::Pagina(false) => j.paginar(false),
            Kind::FilterNext | Kind::Pagina(true) => j.paginar(true),
            _ => return f,
        }
        j.repintar();
        f
    }))
}

/* ---------------- o mouse e o teclado ---------------- */

fn ponto(j: &Janela, l: LPARAM) -> (f32, f32) {
    ((l.0 & 0xffff) as i16 as f32 - j.medidas.canto.0, (l.0 >> 16 & 0xffff) as i16 as f32 - j.medidas.canto.1)
}

/// Quanto o cursor anda, com o botão apertado, até ser um arrasto e não um clique tremido.
fn limiar() -> i32 {
    unsafe { GetSystemMetrics(SM_CXDRAG).max(GetSystemMetrics(SM_CYDRAG)) }.max(4)
}

fn apertada(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) < 0 }
}

fn tecla(j: &mut Janela, k: VIRTUAL_KEY, ctrl: bool, alt: bool, shift: bool) -> Feito {
    let mut f = Feito::default();
    if !digitando() {
        j.controle = false;
    }
    if j.arrasto.is_some() {
        if k == VK_ESCAPE {
            j.largar_arrasto();
        }
        return f;
    }
    if j.pergunta.is_some() {
        match k {
            VK_UP => j.andar(0, -1),
            VK_DOWN => j.andar(0, 1),
            VK_RETURN => f = j.enter(),
            VK_ESCAPE => drop(j.voltar()),
            _ => return f,
        }
        j.repintar();
        return f;
    }
    if j.edita.is_some() {
        match k {
            VK_RETURN => f = j.confirmar_o_nome(),
            VK_ESCAPE => j.largar_o_nome(),
            _ => return f,
        }
        j.repintar();
        return f;
    }
    // Escolhendo para o Matrix não se mexe em nada: só se cria pasta.
    if j.escolha.is_some() && (matches!(k, VK_F2 | VK_DELETE) || ctrl && matches!(k, VK_C | VK_X | VK_V)) {
        return f;
    }
    if ctrl && k == VK_A && j.escolha.as_ref().is_some_and(|e| e.0.tipo != Tipo::Varios) {
        return f;
    }
    let ultimo = j.total().max(1) - 1;
    // Andar com o Shift estica a escolha, com o Ctrl a deixa como está, e sozinho a larga.
    let anda = !alt && matches!(k, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END);
    if let (true, true, None, Some(Onde::Item(i))) = (anda, shift, j.desde, j.foco) {
        j.desde = Some(i);
    }
    match k {
        VK_APPS => j.abrir_menu(),
        VK_F10 if shift => j.abrir_menu(),
        VK_F2 => j.mudar_o_nome(),
        // O Shift+Delete do Explorer apaga de vez: aqui não há isso.
        VK_DELETE if !digitando() => j.perguntar_da_lixeira(),
        VK_C if ctrl => j.para_a_area(false),
        VK_X if ctrl => j.para_a_area(true),
        VK_V if ctrl => j.colar(),
        VK_A if ctrl && j.pode_mexer() => {
            j.escolhidos = j.a.vistos.iter().copied().collect();
            j.desde = None;
        }
        VK_N if ctrl && shift => f = j.opcao(Opcao::NovaPasta),
        VK_SPACE if ctrl => {
            if let Some(Onde::Item(i)) = j.foco {
                j.alternar_escolha(i);
            }
        }
        VK_LEFT if alt => drop(j.historico(true)),
        VK_RIGHT if alt => drop(j.historico(false)),
        VK_UP if alt => j.subir(),
        VK_LEFT => j.andar(-1, 0),
        VK_RIGHT => j.andar(1, 0),
        VK_UP => j.andar(0, -1),
        VK_DOWN => j.andar(0, 1),
        VK_PRIOR => j.paginar(false),
        VK_NEXT => j.paginar(true),
        VK_HOME | VK_END if j.total() > 0 => {
            j.foco = Some(Onde::Item(if k == VK_END { ultimo } else { 0 }));
            j.mostrar_o_foco();
        }
        // Digitando pelo controle, Enter leva ao que se achou: quem abre é o A.
        VK_RETURN if digitando() && caminho_digitado(&j.busca).is_none() => j.foco = (j.total() > 0).then_some(Onde::Item(0)),
        VK_RETURN => f = j.enter(),
        VK_ESCAPE => f.fecha = j.pergunta.is_none() && j.busca.is_empty() && j.escolhidos.is_empty() || j.voltar(),
        VK_TAB if ctrl => {
            let n = j.m.abas.len();
            j.trocar_aba((j.m.aba + if shift { n - 1 } else { 1 }) % n);
        }
        VK_F5 => j.reler(),
        VK_F6 => j.ordenar(j.m.ordem.seguinte(), false),
        VK_T if ctrl => j.nova_aba(None),
        VK_W if ctrl => f.fecha = j.fechar_aba(j.m.aba),
        VK_F | VK_L if ctrl => j.foco = Some(Onde::Busca),
        VK_H if ctrl => {
            j.m.ocultos = !j.m.ocultos;
            j.ordenar(j.m.ordem, j.m.inverso);
        }
        _ => return f,
    }
    if anda {
        match j.foco {
            Some(Onde::Item(i)) if shift => j.esticar(i),
            _ if ctrl => {}
            _ => j.largar_a_escolha(),
        }
    }
    j.repintar();
    f
}

fn soltou(j: &mut Janela, onde: (f32, f32)) -> Feito {
    let apertou = j.apertou.take();
    let agora = j.em(onde);
    let fora = !j.painel.cena.as_ref().is_some_and(|c| c.no_painel(onde));
    // Só vale o que desceu e subiu no mesmo lugar.
    let Some(o) = agora.filter(|o| Some(*o) == apertou) else {
        // Fora do menu, ele sai; fora de um nome sendo escrito, também.
        if apertou.is_none() && !fora && (matches!(j.pergunta, Some(Questao::Menu(_))) || j.edita.is_some()) {
            j.voltar();
            j.repintar();
            return Feito::default();
        }
        // A sombra em volta também é da janela dele.
        return Feito { fecha: apertou.is_none() && fora, ..Default::default() };
    };
    let mut f = Feito::default();
    if o == Onde::Busca && j.edita.is_some() {
        return f;
    }
    if o == Onde::Confirmar {
        f = j.entregar();
        j.repintar();
        return f;
    }
    j.largar_o_nome();
    match o {
        Onde::Item(i) if apertada(VK_SHIFT) || apertada(VK_CONTROL) => {
            j.clicou_em = None;
            let era = if let Some(Onde::Item(e)) = j.foco { Some(e) } else { None };
            j.foco = Some(o);
            if apertada(VK_SHIFT) {
                j.desde = j.desde.or(era);
                j.esticar(i);
            } else {
                // O que só estava em foco entra na escolha, como no Explorer.
                if let Some(e) = era.filter(|e| j.escolhidos.is_empty() && *e != i) {
                    j.alternar_escolha(e);
                }
                j.alternar_escolha(i);
            }
        }
        Onde::Item(i) => {
            // Um clique escolhe, dois abrem.
            let duplo = j.clicou_em.take().is_some_and(|(q, t)| q == i && t.elapsed() < DUPLO);
            j.foco = Some(o);
            j.largar_a_escolha();
            if duplo {
                f = j.usar(o);
            } else {
                j.clicou_em = Some((i, Instant::now()));
            }
        }
        Onde::Rolagem => {}
        o => f = j.usar(o),
    }
    j.repintar();
    f
}

/// Ctrl ou Shift mudaram: o que soltar faz pode ter mudado, com o cursor parado.
fn teclas_do_arrasto() {
    com(|j| {
        if let Some(p) = j.arrasto.as_ref().filter(|a| a.leva == Leva::Nos).map(|a| a.ponto) {
            j.arrastar(p, (apertada(VK_CONTROL), apertada(VK_SHIFT)));
        }
    });
}

fn pedir(f: Option<Feito>) {
    acabar(f).into_iter().for_each(crate::barra_console::pedir_acao);
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_HOTKEY => {
            crate::barra_console::atalho_da_frente(h, wp.0);
            return LRESULT(0);
        }
        // Um clique fora, um Alt+Tab, a tecla Windows: a frente já é de outro.
        WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => {
            let _ = PostMessageW(h, CONFERIR, WPARAM(0), LPARAM(0));
        }
        CONFERIR => {
            conferir_a_frente();
            return LRESULT(0);
        }
        WM_CLOSE => {
            fechar();
            return LRESULT(0);
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(wp.0 as u32).filter(|_| !apertada(VK_CONTROL) || apertada(VK_MENU) || wp.0 == 0x7f) {
                com(|j| {
                    if !digitando() {
                        j.controle = false;
                    }
                    j.digitar(c);
                });
            }
            return LRESULT(0);
        }
        // Com Alt, as setas vêm por aqui; o resto (Alt+F4) é do Windows.
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let k = VIRTUAL_KEY(wp.0 as u16);
            if matches!(k, VK_CONTROL | VK_SHIFT) {
                teclas_do_arrasto();
            }
            if m == WM_KEYDOWN || matches!(k, VK_LEFT | VK_RIGHT | VK_UP) {
                pedir(com(|j| tecla(j, k, apertada(VK_CONTROL), m == WM_SYSKEYDOWN, apertada(VK_SHIFT))));
                return LRESULT(0);
            }
        }
        WM_KEYUP => teclas_do_arrasto(),
        WM_CAPTURECHANGED => {
            // Outro tomou o mouse no meio do nosso arrasto.
            com(|j| {
                if j.arrasto.as_ref().is_some_and(|a| a.daqui && a.leva == Leva::Nos) {
                    j.largar_arrasto();
                }
            });
        }
        WM_MOUSEMOVE => {
            let arrasta = com(|j| {
                let p = ponto(j, lp);
                if let (Some(d), Some(Onde::Item(i)), true, None) = (j.desceu, j.apertou, wp.0 & 1 != 0 && j.pergunta.is_none(), &j.arrasto) {
                    if (p.0 - d.0).abs().max((p.1 - d.1).abs()) > limiar() as f32 {
                        j.controle = false;
                        j.comecar_arrasto(i, p);
                        return j.arrasto.is_some();
                    }
                }
                let Some(leva) = j.arrasto.as_ref().map(|a| a.leva) else { return false };
                if leva == Leva::Nos {
                    let dentro = j.painel.cena.as_ref().is_some_and(|c| c.no_painel(p));
                    j.arrastar(dentro.then_some(p), (apertada(VK_CONTROL), apertada(VK_SHIFT)));
                    if !dentro {
                        j.passar_para_o_windows();
                    }
                }
                true
            });
            if arrasta == Some(true) {
                // O cursor é nosso até soltar, mesmo fora da janela. Com o Windows levando, não.
                if GetCapture() != h && com(|j| j.arrasto.as_ref().is_some_and(|a| a.daqui && a.leva != Leva::Windows)) == Some(true) {
                    SetCapture(h);
                }
                return LRESULT(0);
            }
            com(|j| {
                let p = ponto(j, lp);
                // Abrir debaixo de um cursor parado não acende nada: só quando ele anda.
                if j.ponto == Some(p) {
                    return;
                }
                let entrou = j.ponto.replace(p).is_none();
                j.sobre = j.em(p);
                // Na pergunta, o cursor leva o foco.
                if let Some(b @ Onde::Botao(_)) = j.sobre.filter(|b| !entrou && j.foco != Some(*b)) {
                    j.foco = Some(b);
                    j.repintar();
                }
                if j.apertou == Some(Onde::Rolagem) {
                    let r = j.medidas.rolagem_em(j.total(), p.1);
                    if r != j.rolagem() {
                        j.aba().aqui.rolagem = r;
                        j.repintar();
                    }
                }
                // Voltou para o mouse: as dicas do controle saem.
                if !entrou && std::mem::take(&mut j.controle) {
                    j.repintar();
                }
                let s = j.sobre;
                j.painel.cursor(Some(p), s);
                if entrou {
                    let mut aviso = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut aviso);
                }
            });
            return LRESULT(0);
        }
        SAIU => {
            com(|j| {
                (j.ponto, j.sobre) = (None, None);
                j.painel.cursor(None, None);
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let rolando = com(|j| {
                let p = ponto(j, lp);
                j.controle = false;
                j.apertou = j.em(p);
                j.desceu = Some(p);
                if let Some(o) = j.apertou {
                    if o == Onde::Rolagem {
                        let r = j.medidas.rolagem_em(j.total(), p.1);
                        j.aba().aqui.rolagem = r;
                        j.repintar();
                    } else {
                        j.painel.apertar(o, Some(p));
                    }
                }
                j.apertou == Some(Onde::Rolagem)
            });
            // O puxador segue o mouse mesmo fora da janela.
            if rolando == Some(true) {
                SetCapture(h);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let f = com(|j| {
                let p = ponto(j, lp);
                j.desceu = None;
                match j.arrasto.as_ref().map(|a| a.leva) {
                    Some(Leva::Nos) => j.soltar_o_arrasto(),
                    // Soltou fora antes de o Windows pegar: não caiu em lugar nenhum.
                    Some(Leva::Passando(_)) => j.largar_arrasto(),
                    Some(Leva::Windows) => {}
                    None => return soltou(j, p),
                }
                Feito::default()
            });
            if GetCapture() == h {
                let _ = ReleaseCapture();
            }
            pedir(f);
            return LRESULT(0);
        }
        // O menu do item, ou o da pasta.
        WM_RBUTTONUP => {
            com(|j| {
                j.controle = false;
                if j.pergunta.is_some() {
                    return;
                }
                j.largar_o_nome();
                match j.em(ponto(j, lp)) {
                    Some(Onde::Item(i)) => {
                        // Num dos escolhidos, vale para todos.
                        if j.a.vistos.get(i).is_none_or(|n| !j.escolhidos.contains(n)) {
                            j.largar_a_escolha();
                        }
                        j.foco = Some(Onde::Item(i));
                    }
                    Some(_) => return,
                    None if !j.painel.cena.as_ref().is_some_and(|c| c.no_painel(ponto(j, lp))) => return,
                    None => {
                        j.largar_a_escolha();
                        j.foco = None;
                    }
                }
                j.abrir_menu();
                j.repintar();
            });
            return LRESULT(0);
        }
        WM_MBUTTONUP => {
            pedir(com(|j| {
                let mut f = Feito::default();
                match j.em(ponto(j, lp)) {
                    Some(Onde::Aba(i)) => f.fecha = j.fechar_aba(i),
                    Some(Onde::Lugar(i)) => {
                        let p = j.lugares.get(i).map(|l| l.caminho.clone());
                        j.nova_aba(p);
                    }
                    Some(Onde::Item(i)) if j.a.chegou && j.a.vistos.get(i).is_some_and(|n| j.a.dados.itens[*n as usize].pasta()) => {
                        let p = j.caminho_do(i);
                        j.nova_aba(p);
                    }
                    _ => return f,
                }
                j.repintar();
                f
            }));
            return LRESULT(0);
        }
        // Os botões do lado do mouse: voltar e avançar.
        WM_XBUTTONUP => {
            com(|j| {
                if j.pergunta.is_none() && j.historico(wp.0 >> 16 & 0xffff == 1) {
                    j.repintar();
                }
            });
            return LRESULT(1);
        }
        WM_MOUSEWHEEL => {
            thread_local!(static RESTO: Cell<i32> = const { Cell::new(0) });
            // As rodas finas mandam pedaços de um passo: juntam-se até dar uma linha.
            let soma = RESTO.get() + (wp.0 >> 16) as u16 as i16 as i32;
            com(|j| {
                if j.pergunta.is_some() {
                    RESTO.set(soma % 40);
                    let fim = j.botoes().len().saturating_sub(BOTOES_A_VISTA) as i32;
                    j.pergunta_de = (j.pergunta_de as i32 - soma / 40).clamp(0, fim) as usize;
                    return j.repintar();
                }
                if matches!(j.sobre, Some(Onde::Lugar(_))) {
                    RESTO.set(0);
                    j.lateral_subiu -= soma as f32 / 120. * 60. * j.medidas.k;
                } else {
                    let por_linha = if j.m.grade { 120 } else { 40 };
                    RESTO.set(soma % por_linha);
                    if soma / por_linha == 0 {
                        return;
                    }
                    j.rolar(-(soma / por_linha));
                }
                j.repintar();
            });
            return LRESULT(0);
        }
        MOSTRADA => {
            com(|j| j.mostrada(wp.0 as u32));
            return LRESULT(0);
        }
        CHEGOU => {
            pedir(com(Janela::chegou));
            return LRESULT(0);
        }
        CHEGOU_ICONE => {
            // Uns poucos milissegundos juntam os que vêm em seguida num desenho só.
            SetTimer(h, RELOGIO_DOS_ICONES, 10, None);
            return LRESULT(0);
        }
        WM_DEVICECHANGE => {
            com(|j| j.disco(wp.0 as u32, lp.0));
            return LRESULT(1);
        }
        WM_TIMER => {
            let _ = KillTimer(h, wp.0);
            match wp.0 {
                RELOGIO_DO_FIM if !aberto() => encerrar(),
                RELOGIO_DA_FRENTE if aberto() => conferir_a_frente(),
                RELOGIO_DO_ARRASTO => {
                    com(Janela::passo_do_arrasto);
                }
                RELOGIO_DOS_PROGRAMAS => {
                    com(|j| {
                        if matches!(&j.pergunta, Some(Questao::Programas(_, v)) if v.is_empty()) {
                            j.responder_pergunta(usize::MAX);
                            j.recado = "Os outros programas não responderam a tempo".into();
                            j.repintar();
                        }
                    });
                }
                RELOGIO_DA_PINTURA => {
                    com(|j| {
                        if std::mem::take(&mut j.falta_pintar) {
                            j.repintar();
                        }
                    });
                }
                RELOGIO_DO_DESCANSO => {
                    com(|j| j.painel.descansar());
                }
                RELOGIO_DOS_ICONES => {
                    ICONE_A_CAMINHO.store(false, Ordering::Release);
                    com(Janela::repintar);
                }
                RELOGIO_DE_RELER => {
                    com(|j| {
                        j.a.marcada = false;
                        j.reler();
                        if j.a.lendo {
                            j.repintar();
                        }
                    });
                }
                RELOGIO_DA_ESPERA => {
                    com(|j| {
                        if !j.a.chegou {
                            // A pasta de antes não pode ficar passando por esta.
                            (j.a.ordem, j.a.vistos, j.a.dados) = Default::default();
                            j.repintar();
                        }
                    });
                }
                _ => {}
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

#[cfg(test)]
#[path = "arquivos_testes.rs"]
pub(crate) mod testes;
#[cfg(test)]
#[path = "arquivos_soltar_testes.rs"]
mod soltar_testes;

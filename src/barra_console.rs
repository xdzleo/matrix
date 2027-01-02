//! A BARRA DO CONSOLE: no lugar da barra de tarefas do Windows, na tela do console.
//!
//! A barra do Windows é feita para mouse: ícones pequenos, menus de clique direito, a
//! bandeja. Esta é para o controle. Ela ocupa a mesma faixa que o Windows reserva para a
//! dele (presa e escondida por `barra_tarefas`), então janela maximizada já a respeita.
//!
//! O QUE TEM: os apps fixados na barra do Windows (os mesmos atalhos, na mesma pasta que o
//! Explorer usa) e os apps abertos, juntos por programa, como a barra do Windows faz. Um
//! traço debaixo do ícone diz que o programa está aberto; laranja, que está na frente. À
//! direita, a memória, o processador e o relógio. O primeiro ícone é o Iniciar (`iniciar`; o botão direito abre o menu do Win+X).
//!
//! OS JOGOS ficam numa ilha ao lado, com a capa por ícone: o aberto, os do quick resume (com a
//! seta que volta por cima) e os jogados por último. O A abre ou volta de onde parou.
//!
//! O CARTÃO DO PERFIL, na ponta esquerda: a foto, a gamertag e o gamerscore do Xbox. O clique, ou o A
//! nele (à esquerda do primeiro ícone), abre o perfil no Matrix. Sem conta do Xbox não há cartão.
//!
//! QUANDO APARECE: sempre no modo livre (o PC usado como PC, com o controle de mouse). Por
//! cima do jogo, só quando chamada: um toque no botão Xbox/PS.
//!
//! O CONTROLE NA BARRA: o toque no Xbox/PS a põe em foco (ela toma a frente do Windows, e o
//! jogo ou o app não recebem os botões). Esquerda e direita andam; A traz o app para a
//! frente (de novo, a próxima janela dele) ou abre o fixado; X fecha a janela; B devolve
//! a frente a quem estava. Outro toque no Xbox/PS sai da barra, como o B; segurado, ele
//! abre a troca de aplicativo, por onde se volta à Tungsten. Com o cursor do analógico (ou um mouse), um clique no ícone vale o A.
//!
//! DOIS OU MAIS MONITORES: uma barra em cada tela. A do console lista tudo (um número no
//! canto do ícone diz em que tela está a janela que não é dali); as outras, os mesmos fixados e só as
//! janelas delas: o que se abre por uma barra nasce na tela dela. LB e RB passam o foco de uma barra para a outra.
//! Onde o Windows não tem barra, a faixa é reservada como uma appbar comum, e janela
//! maximizada para em cima dela.
//!
//! ARRUMAR (o Y): a janela do ícone em foco passa a obedecer ao direcional (metades,
//! quartos, maximizar, a tela do lado) e LB/RB a levam de tela em tela. A confirma, B põe
//! tudo como estava. Quem mexe nas janelas é `encaixe`.
//!
//! No meio do arrumar, X divide a tela com outra janela (de novo, com a seguinte), e Menu põe
//! todas as janelas da tela num arranjo (de novo, o próximo). Fora dele, com mais de uma tela,
//! Menu junta todas as janelas nesta, e de novo devolve cada uma.
//!
//! O MOUSE: clique traz (no que já está na frente, minimiza), o botão direito abre o menu
//! (`barra_menu`: outra tela, fechar, encerrar), o do meio fecha.
//!
//! FORA DO MODO LIVRE, com o Matrix na tela dele, as OUTRAS telas já têm a barra (`FORA`): a
//! área de trabalho delas é a nossa, e sem isto ficavam sem barra até a pessoa sair do Matrix.
//!
//! O CURSOR EM CIMA (o do controle ou o mouse): o ícone acende e cresce um pouco;
//! apertado, afunda. O relógio da animação só existe enquanto ela anda:
//! com o cursor parado ou longe, a barra não gasta nada.
//!
//! QUEM CHAMA: com a barra do Windows escondida, o programa que pisca pedindo atenção e o
//! pedido de administrador esperando sumiam junto. Aqui o ícone deles fica aceso até a
//! pessoa ir lá.
//!
//! A PRÉVIA (`barra_previa`): o cursor parado num ícone, ou o foco do controle nele, mostra as
//! janelas do programa ao vivo. No controle, cima e baixo escolhem uma delas: é a que o A traz
//! e o X fecha.
//!
//! O DESENHO é o de `barra_vidro`: ilhas de vidro que reagem ao cursor, uma vez e um quarto mais
//! altas que a barra do Windows. Sem o compositor do Windows, a barra lisa de `pintar`.
//!
//! POR EVENTOS: o Windows avisa quando uma janela abre, fecha ou vem para a frente, e a
//! barra se refaz na hora. Quem ouve, lista e lê os fixados é `janelas_vivas`, e quem lê os
//! ícones é `barra_icones`, cada um na sua thread: aqui só se compara e se pinta.
//!
//! TOMAR A FRENTE: o botão do controle não conta como entrada para o Windows, e quem não
//! recebeu a última entrada não pode trazer janela nenhuma. A barra registra uma tecla de
//! atalho e a aperta: a mensagem chega à barra, e com ela o direito. É o caminho da
//! dashboard, com a mesma F24 (ver `try_focus_dashboard`). A F23 não: ela é a tecla do
//! Copilot no Windows 11 e pode abrir a Pesquisa, que fecha encoberta e fica com a frente.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use crate::barra_vidro::{posicoes, Cartao, Cena, Cores, Dica, Reservas, Miudo, Vidro, CARTAO, PRIMEIRO, RELOGIO};
use crate::bandeja_barra;
use crate::janelas_vivas::Fixado;
use std::time::{Duration, Instant};
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// O que a barra pede ao laço da Tungsten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Acao {
    /// Trazer esta janela para a frente.
    Trazer(usize),
    /// Abrir o atalho fixado. O executável dele, para as janelas virem para a tela da barra.
    Abrir { atalho: PathBuf, exe: String, tela: isize },
    Minimizar(usize),
    /// A janela para a próxima tela.
    OutraTela(usize),
    /// O pedido de fechar (o X da janela).
    Fechar(usize),
    /// O segundo X: mata o programa.
    Forcar(usize),
    /// Abrir este jogo, ou voltar a ele no quick resume.
    Jogar(String),
    /// O menu Iniciar, na barra desta tela.
    Iniciar(isize),
    /// O painel das telas, na barra desta tela.
    Telas(isize),
    /// Os arquivos, na barra desta tela.
    Arquivos(isize),
    /// Um arquivo escolhido neles: abre com o programa dele.
    AbrirArquivo { caminho: PathBuf, tela: isize },
    /// Um instalador escolhido neles: o Matrix instala.
    InstalarArquivo { titulo: String, setup: PathBuf },
    /// O gerenciador de tarefas, na barra desta tela.
    Tarefas(isize),
    /// O painel rápido, na barra desta tela.
    Rapido(isize),
    /// O calendário, no relógio dela.
    Calendario(isize),
    /// A central de avisos, na hora da barra desta tela.
    Avisos(isize),
    /// Testar este modo numa tela (`\\.\DISPLAY2`), com a pergunta de 15 segundos.
    TrocarModo { tela: String, modo: crate::display_mode::Mode },
    /// A lista para desinstalar programas, nesta tela.
    Programas(isize),
    /// Chamar o desinstalador deste, já confirmado.
    Desinstalar(Box<crate::programas::Programa>),
    /// O menu do botão direito dele (Win+X).
    MenuDoIniciar,
    /// Um app do menu Iniciar.
    AbrirApp { id: String, nome: String, exe: String, tela: isize },
    /// Suspender, reiniciar ou desligar, já confirmado.
    Energia(crate::console_model::PowerAction),
    /// Trancar o PC.
    Bloquear,
    /// O perfil do Xbox, na tela do Matrix.
    Perfil,
    /// O ícone do próprio Matrix: volta para a tela inicial dele.
    Painel,
}

/// Onde e com que cara o menu Iniciar abre.
#[derive(Clone)]
pub struct Ancora {
    /// A janela da barra.
    pub barra: usize,
    pub tela: isize,
    pub tudo: RECT,
    pub faixa: RECT,
    /// O meio do botão Iniciar.
    pub botao: i32,
    pub cores: Cores,
    pub fechado: bool,
    /// Quem estava na frente.
    pub volta: usize,
}

const ATALHO_FOCO: i32 = 0x5655;
/// `WM_MOUSELEAVE`: o cursor deixou a janela.
const SAIU_O_CURSOR: u32 = 0x02A3;
/// O relógio da animação do cursor em cima de um ícone.
const RELOGIO_DO_CURSOR: usize = 0x5656;
/// O cursor parou num ícone: hora da prévia.
const RELOGIO_DA_PREVIA: usize = 0x5658;
/// O cursor parou num ícone de perto do relógio: hora do nome dele.
const RELOGIO_DA_DICA: usize = 0x5659;
/// Um ícone lido chegou (de outra thread).
const CHEGOU_ICONE: u32 = WM_APP + 0x31;
/// A tecla Windows foi tocada (da thread do gancho).
const TECLA_WINDOWS: u32 = WM_APP + 0x32;
/// Quanto leva para o ícone acender ou apagar por inteiro, em segundos.
const ACENDER: f32 = 0.11;
/// Quanto tempo a barra espera a frente chegar pela tecla de atalho antes de desistir.
const FOLGA_FOCO: Duration = Duration::from_millis(1200);

/// Um jogo na barra. Quem sabe deles é o laço (`jogos`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Jogo {
    pub alvo: String,
    pub nome: String,
    /// A chave da capa no cache; vazia sem capa.
    pub capa: String,
    /// A janela do que está aberto; 0 nos outros.
    pub janela: usize,
    /// No quick resume.
    pub guardado: bool,
}

/// Quantos jogos cabem na ilha deles.
const JOGOS: usize = 6;
/// Os jogados por último só completam até aqui.
const JOGOS_RECENTES: usize = 3;

/// A lista da ilha: o aberto, os guardados e, faltando, os jogados por último. O mesmo jogo uma
/// vez só.
pub fn escolher_jogos(aberto: Option<Jogo>, guardados: Vec<Jogo>, recentes: impl Iterator<Item = Jogo>) -> Vec<Jogo> {
    let mut v: Vec<Jogo> = Vec::new();
    for j in aberto.into_iter().chain(guardados) {
        if v.len() < JOGOS && !v.iter().any(|i| i.alvo.eq_ignore_ascii_case(&j.alvo)) {
            v.push(j);
        }
    }
    for j in recentes {
        if v.len() >= JOGOS_RECENTES {
            break;
        }
        if !v.iter().any(|i| i.alvo.eq_ignore_ascii_case(&j.alvo) || i.nome == j.nome) {
            v.push(j);
        }
    }
    v
}

/// Os jogos de agora. Valem na próxima volta.
pub fn jogos(v: Vec<Jogo>) {
    LISTA_DE_JOGOS.set(v);
}

/// O perfil do Xbox que a barra mostra. Quem sabe dele é o laço (`perfil`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Perfil {
    pub nome: String,
    /// O gamerscore, já escrito.
    pub pontos: String,
    /// O endereço da foto, quando ela já está no cache.
    pub foto: String,
}

/// O perfil de agora. Vale na próxima volta.
pub fn perfil(p: Option<Perfil>) {
    PERFIL.with(|v| {
        let mut v = v.borrow_mut();
        if v.0 != p {
            *v = (p, true);
        }
    });
}

/// Um programa na barra: fixado, aberto, ou os dois.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub nome: String,
    /// O executável, em minúsculas (vazio num fixado que não aponta para um).
    pub exe: String,
    pub atalho: Option<PathBuf>,
    /// As janelas dele, com o título de cada uma, na ordem em que apareceram.
    pub janelas: Vec<(usize, String)>,
    /// A usada por último.
    pub recente: usize,
    /// A tela (contada da esquerda, de 1) das janelas dele, quando nenhuma está na tela
    /// desta barra; 0 nos outros casos.
    pub tela: u8,
    /// Pedindo atenção.
    pub chama: bool,
    /// O nome do app para o Windows; vazio no programa comum.
    pub aumid: String,
    /// O botão Iniciar, e não um programa.
    pub iniciar: bool,
    /// O ícone das telas, o último da fila.
    pub telas: bool,
    /// O botão dos arquivos (`arquivos`).
    pub arquivos: bool,
    /// O do gerenciador de tarefas, ao lado dele.
    pub tarefas: bool,
    /// O do painel rápido, o último da fila.
    pub rapido: bool,
    pub jogo: Option<Jogo>,
}

impl Item {
    /// De onde sai o ícone: o atalho (o que a pessoa vê na barra do Windows), o app da Loja (o
    /// executável dele quase nunca tem o ícone certo), o executável ou, sem nenhum, a janela.
    fn chave_icone(&self) -> String {
        if let Some(j) = self.jogo.as_ref().filter(|j| !j.capa.is_empty()) {
            return crate::barra_icones::da_capa(&j.capa);
        }
        if let Some(a) = &self.atalho {
            return a.to_string_lossy().into_owned();
        }
        if da_loja(&self.aumid) && (self.exe.is_empty() || self.exe.contains(r"\windowsapps\") || self.exe.contains(r"\systemapps\")) {
            return format!(r"shell:AppsFolder\{}", self.aumid);
        }
        match self.janelas.first() {
            Some((h, _)) if self.exe.is_empty() => crate::barra_icones::da_janela(*h),
            _ => self.exe.clone(),
        }
    }
}

/// O nome é de um app empacotado (família e app)?
fn da_loja(aumid: &str) -> bool {
    aumid.contains('!')
}

/// Junta os fixados e as janelas abertas: cada janela vai para o fixado do mesmo
/// programa; as que sobram viram um item por programa, na ordem em que aparecem. O mesmo
/// programa é o mesmo nome de app ou o mesmo executável, menos quando são dois apps da Loja: há
/// vários que rodam dentro do mesmo.
pub fn juntar(fixados: &[Fixado], janelas: &[crate::alternar::Janela]) -> Vec<Item> {
    let mut itens: Vec<Item> = fixados
        .iter()
        .map(|f| Item { nome: f.nome.clone(), exe: f.exe.clone(), atalho: Some(f.atalho.clone()), aumid: f.aumid.clone(), ..Default::default() })
        .collect();
    for j in janelas {
        let exe = j.icone.strip_prefix("app-icone:").unwrap_or("");
        let dono = itens
            .iter()
            .position(|i| !j.aumid.is_empty() && i.aumid == j.aumid && (i.atalho.is_some() || da_loja(&j.aumid)))
            .or_else(|| itens.iter().position(|i| !exe.is_empty() && i.exe == exe && !(da_loja(&i.aumid) && da_loja(&j.aumid))));
        match dono {
            Some(i) => itens[i].janelas.push((j.hwnd, j.titulo.clone())),
            None => itens.push(Item { nome: j.titulo.clone(), exe: exe.to_string(), aumid: j.aumid.clone(), janelas: vec![(j.hwnd, j.titulo.clone())], ..Default::default() }),
        }
    }
    itens
}

impl Item {
    /// O jogo aberto leva a janela dele, tirada das dos apps.
    fn do_jogo(j: Jogo, janela: Option<&crate::alternar::Janela>) -> Item {
        let exe = janela.and_then(|j| j.icone.strip_prefix("app-icone:")).unwrap_or("").to_string();
        let janelas: Vec<_> = janela.iter().map(|j| (j.hwnd, j.titulo.clone())).collect();
        let nome = if j.guardado { format!("{} · Quick resume", j.nome) } else { j.nome.clone() };
        Item { nome, exe, recente: janelas.first().map_or(0, |j| j.0), janelas, jogo: Some(j), ..Default::default() }
    }

    pub(crate) fn botao_iniciar() -> Item {
        Item { nome: "Iniciar".into(), iniciar: true, ..Default::default() }
    }

    fn botao_telas() -> Item {
        Item { nome: "Telas".into(), telas: true, ..Default::default() }
    }

    fn botao_arquivos() -> Item {
        Item { nome: "Arquivos".into(), arquivos: true, ..Default::default() }
    }

    fn botao_tarefas() -> Item {
        Item { nome: "Gerenciador de tarefas".into(), tarefas: true, ..Default::default() }
    }

    fn botao_rapido() -> Item {
        Item { nome: "Painel rápido".into(), rapido: true, ..Default::default() }
    }

    /// Um botão da barra, e não um programa: não há ícone para ler.
    pub(crate) fn botao(&self) -> bool {
        self.iniciar || self.telas || self.arquivos || self.tarefas || self.rapido
    }

    fn mais_recente(&self) -> Option<&(usize, String)> {
        self.janelas.iter().find(|j| j.0 == self.recente).or(self.janelas.first())
    }
}

/// NINGUÉM TROCA DE LUGAR. O Windows lista as janelas da mais recente para a mais antiga, e a
/// barra dançava a cada clique: o ícone que se ia apertar já era outro. O que estava na barra
/// fica onde estava, e o que nasceu vai para o fim; as janelas de um programa, igual.
fn assentar(itens: &mut Vec<Item>, antes: &[Item]) {
    let mut lugares = Vec::with_capacity(itens.len());
    for (i, item) in itens.iter_mut().enumerate() {
        item.recente = item.janelas.first().map_or(0, |j| j.0);
        let velho = antes.iter().position(|v| if item.atalho.is_some() { v.atalho == item.atalho } else { v.atalho.is_none() && v.janelas.iter().any(|(h, _)| item.janelas.iter().any(|(n, _)| n == h)) });
        if let Some(v) = velho {
            let ordem = |h: usize| antes[v].janelas.iter().position(|j| j.0 == h).unwrap_or(usize::MAX);
            item.janelas.sort_by_key(|j| ordem(j.0));
        }
        lugares.push(match velho {
            _ if item.atalho.is_some() => (0, i),
            Some(v) => (1, v),
            None => (2, i),
        });
    }
    let mut com_lugar: Vec<_> = lugares.into_iter().zip(std::mem::take(itens)).collect();
    com_lugar.sort_by_key(|c| c.0);
    itens.extend(com_lugar.into_iter().map(|c| c.1));
}

/// O que o A faz num item. `frente`: a janela que está na frente agora. Um programa com
/// várias janelas, já na frente, passa para a próxima dele.
pub fn acao_de(item: &Item, frente: usize, tela: isize) -> Option<Acao> {
    if item.iniciar {
        return Some(Acao::Iniciar(tela));
    }
    if item.telas {
        return Some(Acao::Telas(tela));
    }
    if item.arquivos {
        return Some(Acao::Arquivos(tela));
    }
    if item.tarefas {
        return Some(Acao::Tarefas(tela));
    }
    if item.rapido {
        return Some(Acao::Rapido(tela));
    }
    // Aberto como um app qualquer, ele ficaria no modo livre, esperando uma janela que nunca vem.
    if e_o_matrix(&item.exe) {
        return Some(Acao::Painel);
    }
    if let Some(j) = item.jogo.as_ref().filter(|_| item.janelas.is_empty()) {
        return Some(Acao::Jogar(j.alvo.clone()));
    }
    match item.janelas.iter().position(|(h, _)| *h == frente) {
        Some(i) if item.janelas.len() > 1 => Some(Acao::Trazer(item.janelas[(i + 1) % item.janelas.len()].0)),
        _ => match item.mais_recente() {
            Some((h, _)) => Some(Acao::Trazer(*h)),
            None => item.atalho.clone().map(|atalho| Acao::Abrir { atalho, exe: item.exe.clone(), tela }),
        },
    }
}

/// Marca com o número da tela os programas que só têm janela em outra. `onde`: a tela de
/// cada janela (de 1).
fn marcar_telas(itens: &mut [Item], daqui: u8, onde: &HashMap<usize, u8>) {
    for i in itens {
        let mut telas = i.janelas.iter().filter_map(|(h, _)| onde.get(h).copied()).peekable();
        let primeira = telas.peek().copied().unwrap_or(0);
        i.tela = if telas.any(|t| t == daqui) { 0 } else { primeira };
    }
}

struct Barra {
    hwnd: HWND,
    /// O monitor dela (HMONITOR). Monitor desligado, a barra dele vai embora.
    tela: isize,
    /// A da tela do console: lista as janelas de todas as telas e os fixados.
    principal: bool,
    /// A janela sendo arrumada pelo direcional.
    arrumando: Option<usize>,
    /// A faixa reservada por nós (tela sem barra do Windows) e quando foi pedida.
    reservada: Option<(RECT, Instant)>,
    /// Quantas vezes seguidas a mesma faixa foi pedida. O Explorer que não a dá não é amolado
    /// para sempre: cada pedido faz todo programa refazer o lugar das janelas.
    insistiu: u8,
    /// Quem desenha. `None`: a barra lisa, pintada aqui.
    vidro: Option<Vidro>,
    /// O Windows está sem os efeitos de transparência.
    fechado: bool,
    varias_telas: bool,
    /// Várias janelas estão se mexendo a pedido daqui: a frente que uma delas tomar volta.
    mexendo: Option<Instant>,
    itens: Vec<Item>,
    foco: usize,
    /// A janela escolhida com cima e baixo, entre as do ícone em foco.
    escolha: Option<usize>,
    focada: bool,
    /// Pedido de frente feito agora, ainda sem resposta.
    pedido_em: Option<Instant>,
    /// Quem estava na frente quando a barra tomou o foco.
    anterior: HWND,
    /// A janela na frente, para o destaque.
    frente: usize,
    passiva: bool,
    faixa: RECT,
    /// O que as pontas guardam, do último desenho: é por ela que se sabe onde cada ícone está.
    reservas: Reservas,
    fonte: HFONT,
    fonte_peq: HFONT,
    altura_fonte: i32,
    minuto: u16,
    cursor: Cursor,
    /// Os ícones de perto do relógio, do último desenho.
    bandeja: Vec<Miudo>,
}

/// O cursor em cima dos ícones: em qual, se está apertado, e quanto cada um já acendeu (0 a 1).
#[derive(Default)]
struct Cursor {
    sobre: Option<usize>,
    apertado: bool,
    luz: Vec<f32>,
    andou: Option<Instant>,
}

impl Cursor {
    /// Para onde a luz do ícone `i` vai: apertado, ele recua.
    fn alvo(&self, i: usize) -> f32 {
        match self.sobre {
            Some(s) if s == i => if self.apertado { 0.4 } else { 1. },
            _ => 0.,
        }
    }

    /// Um passo da animação. Devolve se ainda falta.
    fn passo(&mut self, dt: f32) -> bool {
        let anda = (dt / ACENDER).clamp(0., 1.);
        let mut falta = false;
        for i in 0..self.luz.len() {
            let alvo = self.alvo(i);
            let d = alvo - self.luz[i];
            // Chega exato: a conta arredondada nunca daria o alvo, e o relógio não pararia.
            self.luz[i] = if d.abs() <= anda { alvo } else { falta = true; self.luz[i] + anda.copysign(d) };
        }
        falta
    }

    /// A lista de ícones mudou, ou a barra se escondeu: a luz não pode ficar no vizinho, nem
    /// acesa para a próxima vez.
    fn refazer(&mut self, n: usize, sobre: Option<usize>) {
        self.apertado &= sobre.is_some();
        self.sobre = sobre.filter(|i| *i < n || *i >= PRIMEIRO);
        self.luz = (0..n).map(|i| self.alvo(i)).collect();
    }
}

impl Barra {
    fn nova(hwnd: HWND, tela: isize, vidro: Option<Vidro>) -> Self {
        Barra {
            hwnd,
            tela,
            principal: false,
            arrumando: None,
            reservada: None,
            insistiu: 0,
            vidro,
            fechado: false,
            varias_telas: false,
            mexendo: None,
            itens: Vec::new(),
            foco: 0,
            escolha: None,
            focada: false,
            pedido_em: None,
            anterior: HWND::default(),
            frente: 0,
            passiva: false,
            faixa: RECT::default(),
            reservas: Reservas::default(),
            fonte: HFONT::default(),
            fonte_peq: HFONT::default(),
            altura_fonte: 0,
            minuto: u16::MAX,
            cursor: Cursor::default(),
            bandeja: Vec::new(),
        }
    }

    unsafe fn desfazer(self) {
        if self.focada {
            EM_FOCO.store(false, std::sync::atomic::Ordering::Release);
        }
        trocar_registro(self.hwnd.0 as usize, 0);
        if self.reservada.is_some() {
            crate::encaixe::devolver(self.hwnd);
        }
        for f in [self.fonte, self.fonte_peq] {
            if !f.is_invalid() {
                let _ = DeleteObject(f);
            }
        }
        if crate::barra_previa::da_barra(self.hwnd.0 as usize) {
            crate::barra_previa::fechar();
        }
        let _ = DestroyWindow(self.hwnd);
    }
}

impl Barra {
    /// O mais escondido que ela fica: sem luz acesa e sem prévia.
    unsafe fn sumir(&mut self) {
        self.cursor.refazer(self.itens.len(), None);
        if crate::barra_previa::da_barra(self.hwnd.0 as usize) {
            crate::barra_previa::fechar();
        }
        if let Some(v) = &mut self.vidro {
            v.esconder();
        }
        let _ = KillTimer(self.hwnd, RELOGIO_DA_PREVIA);
        let _ = KillTimer(self.hwnd, RELOGIO_DA_DICA);
        if self.principal {
            crate::bandeja::lugares(Vec::new());
            bandeja_barra::passou(None, (0, 0));
            crate::avisos_vidro::largar_dica();
        }
        let _ = ShowWindow(self.hwnd, SW_HIDE);
    }

    /// O que mudou vai para a tela.
    fn repintar(&mut self) {
        if self.vidro.is_none() {
            unsafe {
                let _ = InvalidateRect(self.hwnd, None, false);
            }
            return;
        }
        // Antes da primeira volta a barra ainda não sabe o tamanho que tem.
        if self.faixa.bottom > self.faixa.top {
            let cartao = self.cartao();
            self.bandeja = if self.principal { bandeja_barra::a_mostrar() } else { Vec::new() };
            let (r, jogos, n) = (self.faixa, quantos_jogos(&self.itens), self.itens.len());
            self.reservas = self.vidro.as_mut().unwrap().reservas(jogos, n, r.right - r.left, r.bottom - r.top, cartao.as_ref(), self.bandeja.len());
            // O cartão saiu com o foco nele: ele vai para o primeiro app.
            if self.foco == CARTAO && self.reservas.cartao == 0 {
                self.foco = primeiro_app(&self.itens);
            }
            // O programa do ícone em foco fechou.
            if self.foco >= PRIMEIRO && self.foco < RELOGIO && self.foco - PRIMEIRO >= self.bandeja.len() {
                self.foco = primeiro_app(&self.itens);
            }
            let cena = self.cena(cartao);
            self.vidro.as_mut().unwrap().mostrar(cena);
            if self.principal {
                crate::bandeja::lugares((0..self.bandeja.len()).filter_map(|i| Some((self.bandeja[i].id, self.lugar_do_miudo(i)?))).collect());
            }
        }
    }

    /// Onde está este ícone de perto do relógio, na tela.
    fn lugar_do_miudo(&self, i: usize) -> Option<RECT> {
        let (r, f) = (self.vidro.as_ref()?.lugar_do_miudo(i)?, self.faixa);
        Some(RECT { left: r.left + f.left, top: r.top + f.top, right: r.right + f.left, bottom: r.bottom + f.top })
    }

    /// Os lugares do foco depois do último ícone da fila.
    fn depois_dos_apps(&self) -> Vec<usize> {
        let relogio = self.tem_relogio();
        (0..self.bandeja.len()).map(|i| PRIMEIRO + i).chain(relogio.then_some(RELOGIO)).collect()
    }

    /// O nome do ícone `i` (de perto do relógio), em cima dele.
    fn dizer_dica(&self, i: usize, pelo_controle: bool) {
        let miudo = i.checked_sub(PRIMEIRO).and_then(|i| Some((self.bandeja.get(i)?.id, self.lugar_do_miudo(i)?)));
        match miudo.and_then(|(id, r)| Some((bandeja_barra::dica(id, pelo_controle)?, r))) {
            Some((texto, r)) => crate::avisos_vidro::dica(&texto, (r.left + r.right) / 2, &self.ancora()),
            None => crate::avisos_vidro::largar_dica(),
        }
    }

    /// Onde e com que cara abre o que nasce da hora.
    fn ancora(&self) -> Ancora {
        let r = self.faixa;
        Ancora {
            barra: self.hwnd.0 as usize,
            tela: self.tela,
            tudo: crate::monitors::rect_of_id(self.tela).unwrap_or(r),
            faixa: r,
            botao: r.right - (r.bottom - r.top),
            cores: cores_do_vidro(crate::temas::no_xbox()),
            fechado: self.fechado,
            volta: if self.focada { self.anterior.0 as usize } else { self.frente },
        }
    }

    /// O cartão do perfil: só na barra da tela do console.
    fn cartao(&self) -> Option<Cartao> {
        let lado = crate::barra_vidro::lado_da_foto(self.faixa.bottom - self.faixa.top);
        PERFIL.with(|p| {
            let p = p.borrow();
            p.0.as_ref().filter(|_| self.principal).map(|p| Cartao {
                nome: p.nome.clone(),
                pontos: p.pontos.clone(),
                foto: Some(&p.foto).filter(|f| !f.is_empty()).and_then(|f| crate::barra_icones::pegar(&crate::barra_icones::da_foto(f), lado)).map_or(0, |b| b.0 as isize),
            })
        })
    }

    /// O relógio de vidro está à vista, e dá para ir até ele?
    fn tem_relogio(&self) -> bool {
        self.vidro.as_ref().is_some_and(|v| v.relogio_em().is_some())
    }

    /// Onde fica cada ícone na faixa: (x, lado).
    fn posicoes(&self) -> Vec<(i32, i32)> {
        let r = self.faixa;
        posicoes(quantos_jogos(&self.itens), self.itens.len(), r.right - r.left, r.bottom - r.top, self.reservas)
    }

    /// Tudo o que o vidro mostra.
    fn cena(&self, cartao: Option<Cartao>) -> Cena {
        let altura = self.faixa.bottom - self.faixa.top;
        let lado = crate::barra_vidro::lado_do_icone(altura);
        let mut itens: Vec<crate::barra_vidro::Item> = Vec::with_capacity(self.itens.len());
        for i in &self.itens {
            let mut chave = match &i.atalho {
                _ if i.iniciar => "iniciar".into(),
                _ if i.telas => "telas".into(),
                _ if i.arquivos => "arquivos".into(),
                _ if i.tarefas => "tarefas".into(),
                _ if i.rapido => "rapido".into(),
                _ if i.jogo.is_some() => format!("jogo|{}", i.jogo.as_ref().map_or("", |j| &j.alvo)),
                Some(a) => a.to_string_lossy().into_owned(),
                None => format!("{}|{}|{}", i.aumid, i.exe, if i.exe.is_empty() { i.janelas.first().map_or(0, |j| j.0) } else { 0 }),
            };
            while itens.iter().any(|v| v.chave == chave) {
                chave.push('+');
            }
            itens.push(crate::barra_vidro::Item {
                chave,
                icone: crate::barra_icones::pegar(&i.chave_icone(), lado).map_or(0, |b| b.0 as isize),
                inicial: inicial(&i.nome),
                janelas: i.janelas.len(),
                na_frente: i.janelas.iter().any(|(j, _)| *j == self.frente) || i.iniciar && crate::iniciar::na_tela(self.tela) || i.telas && crate::telas_painel::na_tela(self.tela) || i.arquivos && crate::arquivos::na_tela(self.tela) || i.tarefas && crate::tarefas_painel::na_tela(self.tela) || i.rapido && crate::rapido::na_tela(self.tela),
                chama: i.chama,
                tela: if self.varias_telas { i.tela } else { 0 },
                iniciar: i.iniciar,
                telas: i.telas,
                arquivos: i.arquivos,
                tarefas: i.tarefas,
                rapido: i.rapido,
                jogo: i.jogo.is_some(),
                guardado: i.jogo.as_ref().is_some_and(|j| j.guardado),
            });
        }
        let xbox = crate::temas::no_xbox();
        let t = agora_minuto();
        Cena {
            largura: self.faixa.right - self.faixa.left,
            altura,
            cores: cores_do_vidro(xbox),
            fechado: self.fechado,
            itens,
            foco: self.focada.then_some(self.foco),
            cartao,
            reservas: self.reservas,
            hora: format!("{:02}:{:02}", t / 60, t % 60),
            novas: crate::avisos_de_fora::novas() > 0,
            bandeja: self.bandeja.clone(),
            uso: MEDIDOR.with(|m| m.borrow().uso()),
            dicas: self.dicas().into_iter().map(|(botao, cor, rotulo)| Dica { botao, rotulo, cor: tinta(cor), anel: xbox }).collect(),
        }
    }

    /// Os botões do controle, com ele na barra, da direita para a esquerda.
    fn dicas(&self) -> Vec<(&'static str, COLORREF, &'static str)> {
        if !self.focada {
            return Vec::new();
        }
        let xbox = crate::temas::no_xbox();
        let tom = |casa: COLORREF, console: COLORREF| if xbox { console } else { casa };
        let (vermelho, azul, verde, amarelo, cinza) = (tom(cor(210, 64, 64), cor(223, 122, 114)), tom(cor(44, 124, 222), cor(118, 169, 220)), tom(cor(60, 170, 60), cor(134, 192, 108)), tom(cor(206, 160, 30), cor(217, 183, 102)), tom(cor(96, 91, 86), cor(200, 200, 200)));
        let forcar = crate::encaixe::AGRESSIVO.load(std::sync::atomic::Ordering::Relaxed) && self.alvo_do_foco().is_some_and(|h| fechando(h, Instant::now()).is_some());
        let mut dicas = if self.arrumando.is_some() {
            vec![("B", vermelho, "Desfazer"), ("A", verde, "Pronto"), ("X", azul, "Dividir"), ("+", cinza, "Encaixar"), ("=", cinza, "Arranjo")]
        } else if self.foco == CARTAO {
            vec![("B", vermelho, "Voltar"), ("A", verde, "Perfil")]
        } else if self.foco == RELOGIO {
            if crate::avisos_de_fora::ligadas() {
                vec![("B", vermelho, "Voltar"), ("X", azul, "Calendário"), ("A", verde, "Avisos")]
            } else {
                vec![("B", vermelho, "Voltar"), ("A", verde, "Calendário")]
            }
        } else if self.foco >= PRIMEIRO {
            vec![("B", vermelho, "Voltar"), ("X", azul, "Menu"), ("A", verde, "Abrir")]
        } else {
            let abrir = match self.itens.get(self.foco).filter(|i| i.janelas.is_empty()).and_then(|i| i.jogo.as_ref()) {
                Some(j) if j.guardado => "Retomar",
                Some(_) => "Jogar",
                None => "Abrir",
            };
            vec![("B", vermelho, "Voltar"), ("X", azul, if forcar { "Forçar" } else { "Fechar" }), ("A", verde, abrir), ("Y", amarelo, "Arrumar")]
        };
        if self.arrumando.is_none() && self.itens.get(self.foco).is_some_and(|i| i.janelas.len() > 1) {
            dicas.push(("+", cinza, "Escolher"));
        }
        if self.varias_telas {
            dicas.push(("LR", cinza, "Tela"));
            if self.arrumando.is_none() {
                let juntou = crate::encaixe::JUNTOU.load(std::sync::atomic::Ordering::Acquire);
                dicas.push(("=", cinza, if juntou { "Devolver" } else { "Juntar" }));
            }
        }
        dicas
    }

    /// A janela em que o A e o X mexem agora: a escolhida ou a que o A traria.
    fn alvo_do_foco(&self) -> Option<usize> {
        let i = self.itens.get(self.foco)?;
        self.escolha.filter(|e| i.janelas.iter().any(|(h, _)| h == e)).or_else(|| match acao_de(i, self.anterior.0 as usize, self.tela) {
            Some(Acao::Trazer(h)) => Some(h),
            _ => None,
        })
    }

    /// O pedido da prévia do ícone `i`.
    fn previa_de(&self, i: usize) -> Option<crate::barra_previa::Pedido> {
        let (item, r) = (self.itens.get(i)?, self.faixa);
        let (x, lado) = *self.posicoes().get(i)?;
        let tela = crate::monitors::rect_of_id(self.tela).unwrap_or(r);
        Some(crate::barra_previa::Pedido {
            barra: self.hwnd.0 as usize,
            meio: r.left + x + lado / 2,
            topo: r.top,
            tela,
            // A prévia continua do tamanho que tinha com a barra da altura da do Windows.
            altura: (r.bottom - r.top) * 4 / 5,
            icone: item.chave_icone(),
            janelas: item.janelas.clone(),
            escolhida: self.focada.then(|| self.alvo_do_foco()).flatten(),
        })
    }

    /// Com o controle na barra, a prévia é a do ícone em foco, sem esperar.
    fn previa_do_foco(&self) {
        if !self.focada {
            return;
        }
        self.dizer_dica(self.foco, true);
        match self.previa_de(self.foco).filter(|_| self.arrumando.is_none()) {
            Some(p) => crate::barra_previa::mostrar(p),
            None => crate::barra_previa::fechar(),
        }
    }

    /// A lista mudou com a prévia aberta: ela segue o programa que mostrava.
    fn acertar_previa(&self) {
        if self.focada {
            return self.previa_do_foco();
        }
        if !crate::barra_previa::da_barra(self.hwnd.0 as usize) {
            return;
        }
        let Some(icone) = crate::barra_previa::icone() else { return };
        match self.itens.iter().position(|i| i.chave_icone() == icone).and_then(|i| self.previa_de(i)) {
            Some(p) => crate::barra_previa::acertar(p),
            None => crate::barra_previa::fechar(),
        }
    }

    /// Todos os tamanhos por que os ícones passam: primeiro o parado, de todos.
    fn pedir_icones(&self) {
        let altura = self.faixa.bottom - self.faixa.top;
        if self.vidro.is_some() {
            // Um tamanho só: quem o faz crescer é o compositor.
            for i in self.itens.iter().filter(|i| !i.botao()) {
                crate::barra_icones::pedir(&i.chave_icone(), &[crate::barra_vidro::lado_do_icone(altura)]);
            }
            let foto = PERFIL.with(|p| p.borrow().0.as_ref().map(|p| p.foto.clone())).filter(|f| self.principal && !f.is_empty());
            if let Some(f) = foto {
                crate::barra_icones::pedir(&crate::barra_icones::da_foto(&f), &[crate::barra_vidro::lado_da_foto(altura)]);
            }
            return;
        }
        let lados = lados_do_icone(altura);
        let chaves: Vec<String> = self.itens.iter().filter(|i| !i.botao()).map(Item::chave_icone).collect();
        for parte in [&lados[..1], &lados[1..]] {
            for c in &chaves {
                crate::barra_icones::pedir(c, parte);
            }
        }
    }
}

/// O lado do ícone numa barra desta altura, e os maiores, até o de baixo do cursor.
fn lados_do_icone(altura: i32) -> Vec<i32> {
    let parado = lado_parado(altura);
    (parado..=lado_com_luz(parado, 1.)).step_by(2).collect()
}

fn lado_parado(altura: i32) -> i32 {
    ((altura as f32) * 0.5) as i32
}

/// Lê os ícones dos fixados antes de a barra aparecer pela primeira vez (da thread das janelas).
pub fn aquecer_icones(fixados: &[Fixado]) {
    let mut alturas: Vec<i32> = crate::encaixe::telas().iter().map(|t| faixa(t, do_windows(t, crate::barra_tarefas::rodape(t.monitor()), None))).map(|r| r.bottom - r.top).collect();
    alturas.sort();
    alturas.dedup();
    let itens = juntar(fixados, &[]);
    for a in alturas {
        for i in &itens {
            crate::barra_icones::pedir(&i.chave_icone(), &[crate::barra_vidro::lado_do_icone(a)]);
        }
    }
}

/// Um ícone ficou pronto (de outra thread): as barras se pintam de novo.
pub fn chegou_icone() {
    for j in &JANELAS {
        let h = j.load(std::sync::atomic::Ordering::Acquire);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(HWND(h as *mut _), CHEGOU_ICONE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// A tecla Windows, tocada sozinha: o pedido vai para uma barra à vista. `false`: não há nenhuma que
/// responda, e a tecla é do Windows. De qualquer thread.
pub fn tecla_windows() -> bool {
    tecla(0)
}

/// Win+E, com a opção ligada: os arquivos do Matrix. `false`: a tecla é do Windows.
pub fn tecla_dos_arquivos() -> bool {
    tecla(1)
}

/// Win+A, igual: o painel rápido.
pub fn tecla_do_rapido() -> bool {
    tecla(2)
}

/// Win+número: o app daquele lugar da barra (1 é o primeiro depois dos botões e dos jogos).
pub fn tecla_do_numero(n: u8) -> bool {
    tecla(100 + n as usize)
}

fn tecla(qual: usize) -> bool {
    /* COM A BARRA SÓ NAS OUTRAS TELAS e a pessoa na do Matrix, a tecla segue o caminho de quando
     * não há barra: senão o Iniciar abria no outro monitor. */
    let aqui = FORA.load(std::sync::atomic::Ordering::Acquire).then(|| unsafe { crate::monitors::of_window(GetForegroundWindow()) });
    JANELAS.iter().map(|j| HWND(j.load(std::sync::atomic::Ordering::Acquire) as *mut _)).any(|h| unsafe {
        !h.is_invalid() && aqui.is_none_or(|a| crate::monitors::of_window(h) == a) && !h.is_invalid() && IsWindowVisible(h).as_bool() && !IsHungAppWindow(h).as_bool() && PostMessageW(h, TECLA_WINDOWS, WPARAM(qual), LPARAM(0)).is_ok()
    })
}

/// Alguma janela abriu, fechou, mudou de tela ou veio para a frente desde a última vez?
pub fn mudou() -> bool {
    crate::janelas_vivas::mudou()
}

/// Fora do modo livre, a barra fica nas telas que não são a do console (ver o topo).
pub static FORA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Este pedido tira a pessoa do Matrix (e liga o modo livre)? O clique na barra do outro monitor, com o
/// Matrix na tela dele, não: o controle continua sendo de quem está na TV. `tela`: a do pedido, quando há.
pub fn sai_do_matrix(tela: Option<isize>, console: isize) -> bool {
    !FORA.load(std::sync::atomic::Ordering::Acquire) || pelo_controle() || tela == Some(console)
}

/// A janela da barra e se ela está em foco, para a thread do mouse do controle (que não vê
/// o estado daqui): com a barra na frente SEM foco, o mouse continua valendo.
static JANELAS: [std::sync::atomic::AtomicUsize; 8] = [const { std::sync::atomic::AtomicUsize::new(0) }; 8];
pub static EM_FOCO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A janela é uma das barras? De qualquer thread.
pub fn e_barra(h: usize) -> bool {
    h != 0 && JANELAS.iter().any(|j| j.load(std::sync::atomic::Ordering::Acquire) == h)
}

fn trocar_registro(de: usize, para: usize) {
    use std::sync::atomic::Ordering::*;
    let _ = JANELAS.iter().any(|j| j.compare_exchange(de, para, AcqRel, Acquire).is_ok());
}

fn marcar_foco(b: &mut Barra, foco: bool) {
    b.focada = foco;
    EM_FOCO.store(foco, std::sync::atomic::Ordering::Release);
}

thread_local! {
    static BARRAS: RefCell<Vec<Barra>> = const { RefCell::new(Vec::new()) };
    /// O último pedido veio do controle (o cursor acompanha a janela) ou do mouse?
    static PELO_CONTROLE: Cell<bool> = const { Cell::new(false) };
    /// O que o mouse pediu, na barra e na prévia, e o laço ainda não fez.
    static PEDIDAS: RefCell<Vec<Acao>> = const { RefCell::new(Vec::new()) };
    /// As janelas que piscaram pedindo atenção e ainda não foram vistas.
    static CHAMANDO: RefCell<std::collections::HashSet<usize>> = RefCell::new(Default::default());
    /// A janela que já recebeu o pedido de fechar, e quando.
    static FECHANDO: Cell<Option<(usize, Instant)>> = const { Cell::new(None) };
    /// As janelas já vistas no modo livre; a que não está aqui acabou de nascer.
    static CONHECIDAS: RefCell<Option<std::collections::HashSet<usize>>> = const { RefCell::new(None) };
    static CLASSE: Cell<bool> = const { Cell::new(false) };
}

/// A pasta dos atalhos fixados na barra do Windows.
pub fn pasta_fixados() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"))
}

/// Os fixados, na ordem da barra do Windows.
pub fn ler_fixados() -> Vec<Fixado> {
    let Some(pasta) = pasta_fixados() else { return Vec::new() };
    let Ok(lista) = std::fs::read_dir(pasta) else { return Vec::new() };
    let mut atalhos: Vec<(std::time::SystemTime, PathBuf)> = lista
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")))
        .map(|p| (p.metadata().and_then(|m| m.created()).unwrap_or(std::time::UNIX_EPOCH), p))
        .collect();
    atalhos.sort();
    let mut atalhos: Vec<PathBuf> = atalhos.into_iter().map(|(_, p)| p).collect();
    ordenar_fixados(&mut atalhos, &bloco_dos_fixados());
    atalhos
        .into_iter()
        .map(|p| {
            let (exe, aumid) = unsafe { destino(&p) }.unwrap_or_default();
            let nome = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let nome = nome_do_fixado(nome, &exe);
            Fixado { atalho: p, exe, nome, aumid }
        })
        .collect()
}

/// O executável (em minúsculas) é o do Matrix?
pub fn e_o_matrix(exe: &str) -> bool {
    [r"\vitrine_shell.exe", r"\vitrine.exe"].iter().any(|e| exe.ends_with(e))
}

/// O atalho fixado antes da 3.0 ainda se chama Tungsten; o app é o Matrix.
fn nome_do_fixado(nome: String, exe: &str) -> String {
    if e_o_matrix(exe) && matches!(nome.as_str(), "Tungsten" | "Vitrine") { "Matrix".into() } else { nome }
}

/// O executável para onde o atalho aponta, em minúsculas, e o nome do app para o Windows. Um
/// atalho de app da Loja não aponta para arquivo nenhum: vazio, e o nome é que diz qual é.
unsafe fn destino(lnk: &std::path::Path) -> Option<(String, String)> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    crate::covers::init_com();
    let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
    let arquivo: IPersistFile = link.cast().ok()?;
    let largo: Vec<u16> = lnk.as_os_str().encode_wide_z();
    arquivo.Load(PCWSTR(largo.as_ptr()), STGM_READ).ok()?;
    let mut caminho = [0u16; 520];
    let _ = link.GetPath(&mut caminho, std::ptr::null_mut(), 0);
    let n = caminho.iter().position(|&c| c == 0).unwrap_or(caminho.len());
    let mut exe = String::from_utf16_lossy(&caminho[..n]).to_lowercase();
    let aumid = link.cast().ok().and_then(|l| crate::alternar::nome_na_loja(&l)).unwrap_or_default();
    // O Explorador de Arquivos é fixado sem dizer o arquivo.
    if exe.is_empty() && aumid.eq_ignore_ascii_case("Microsoft.Windows.Explorer") {
        exe = format!(r"{}\explorer.exe", std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())).to_lowercase();
    }
    Some((exe, aumid))
}

trait Largo {
    fn encode_wide_z(&self) -> Vec<u16>;
}
impl Largo for std::ffi::OsStr {
    fn encode_wide_z(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain(Some(0)).collect()
    }
}

/// A ORDEM DOS FIXADOS é a da barra do Windows. Ela está no registro, num bloco de formato
/// não documentado; o que se usa dele é só em que ponto aparece o nome de cada atalho. Sem
/// achar o nome, o atalho vai para o fim, na ordem em que foi criado.
fn ordenar_fixados(atalhos: &mut [PathBuf], bloco: &[u8]) {
    let bloco = bloco.to_ascii_lowercase();
    let acha = |agulha: &[u8]| if agulha.is_empty() { None } else { bloco.windows(agulha.len()).position(|j| j == agulha) };
    let onde = |p: &PathBuf| {
        // Com a barra antes: "Edge.lnk" não pode casar com o fim de "Microsoft Edge.lnk".
        let nome = format!("\\{}", p.file_name()?.to_string_lossy()).to_ascii_lowercase();
        let largo: Vec<u8> = nome.encode_utf16().flat_map(u16::to_le_bytes).collect();
        [acha(nome.as_bytes()), acha(&largo), acha(&largo[2..])].into_iter().flatten().min()
    };
    atalhos.sort_by_cached_key(|p| onde(p).unwrap_or(usize::MAX));
}

fn bloco_dos_fixados() -> Vec<u8> {
    use windows::Win32::System::Registry::*;
    let (chave, valor) = (w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband"), w!("FavoritesResolve"));
    let mut n = 0u32;
    unsafe {
        if RegGetValueW(HKEY_CURRENT_USER, chave, valor, RRF_RT_REG_BINARY, None, None, Some(&mut n)).is_err() || n > 4 << 20 {
            return Vec::new();
        }
        let mut dados = vec![0u8; n as usize];
        if RegGetValueW(HKEY_CURRENT_USER, chave, valor, RRF_RT_REG_BINARY, None, Some(dados.as_mut_ptr() as *mut _), Some(&mut n)).is_err() {
            return Vec::new();
        }
        dados.truncate(n as usize);
        dados
    }
}

/// O programa pediu atenção: o Windows avisa as janelas que se registram como shell.
fn aviso_de_shell() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) })
}

/// O Explorer reiniciou e refez as barras dele.
fn aviso_de_barra_nova() -> u32 {
    static M: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

/// Quanto do pé da tela o Windows reserva para a barra dele: 0 sem barra ali, ou com ela em
/// ocultar automaticamente. `rodape`: onde ela está. `nossa`: a faixa que já reservamos; do pé
/// da tela, ela diz que o Windows não reservava nada.
fn do_windows(t: &crate::encaixe::Tela, rodape: Option<RECT>, nossa: Option<RECT>) -> i32 {
    let (m, l) = (t.tudo, t.livre);
    if nossa.is_some_and(|n| n.bottom == m.bottom && l.bottom <= n.top) {
        return 0;
    }
    match rodape {
        Some(r) if r.left <= m.left && r.right >= m.right && r.bottom >= m.bottom && m.bottom - r.top >= 24 && l.bottom <= r.top => m.bottom - r.top,
        _ => 0,
    }
}

/// A faixa da nossa barra, no pé da tela: um quarto mais alta que a do Windows. Sem ela ali (ou
/// com ela se ocultando), a altura é a que ela teria nesta escala: ligar o ocultar automaticamente
/// não pode encolher a nossa pela metade.
fn faixa(t: &crate::encaixe::Tela, do_windows: i32) -> RECT {
    let m = t.tudo;
    let base = if do_windows > 0 { do_windows } else { ((m.bottom - m.top) / 30).max(40).max((unsafe { crate::encaixe::escala(t) } * 48.) as i32) };
    RECT { left: m.left, top: m.bottom - base * 5 / 4, right: m.right, bottom: m.bottom }
}

pub unsafe fn criar_fonte(altura: i32, peso: i32) -> HFONT {
    crate::text::registrar_fontes();
    CreateFontW(-altura.max(8), 0, 0, 0, peso, 0, 0, 0, DEFAULT_CHARSET.0 as u32, OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32, CLEARTYPE_QUALITY.0 as u32, 0, w!("Tungsten Sans Medium"))
}

unsafe fn criar() -> Option<(HWND, Option<Vidro>)> {
    // Uma janela sem fundo não se pinta com o GDI: qual das duas ela é se decide ao nascer.
    if crate::barra_vidro::compositor().is_some() {
        let h = criar_janela(true)?;
        if let Some(v) = Vidro::novo(h) {
            return Some((h, Some(v)));
        }
        let _ = DestroyWindow(h);
    }
    criar_janela(false).map(|h| (h, None))
}

unsafe fn criar_janela(sem_fundo: bool) -> Option<HWND> {
    let instancia = GetModuleHandleW(None).ok()?;
    let nome = w!("tungsten-barra-console");
    if !CLASSE.get() {
        let classe = WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: nome, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&classe);
        CLASSE.set(true);
    }
    // Sem WS_EX_NOACTIVATE: com o controle a barra precisa tomar a frente. O clique do
    // mouse não ativa (WM_MOUSEACTIVATE), para não tirar o foco do app.
    let hwnd = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | if sem_fundo { WS_EX_NOREDIRECTIONBITMAP } else { WINDOW_EX_STYLE(0) }, nome, w!("Barra do Matrix"), WS_POPUP, 0, 0, 100, 40, None, None, instancia, None).ok()?;
    let escuro = BOOL(1);
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &escuro as *const _ as *const _, std::mem::size_of_val(&escuro) as u32);
    let canto = DWMWCP_DONOTROUND;
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &canto as *const _ as *const _, std::mem::size_of_val(&canto) as u32);
    // A Tungsten roda como administrador: o aviso só passa com a licença explícita.
    for aviso in [aviso_de_shell(), aviso_de_barra_nova()] {
        let _ = ChangeWindowMessageFilterEx(hwnd, aviso, MSGFLT_ALLOW, None);
    }
    let _ = RegisterShellHookWindow(hwnd);
    Some(hwnd)
}

fn agora_minuto() -> u16 {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    t.wHour * 60 + t.wMinute
}

/// Chamada pelo laço da Tungsten algumas vezes por segundo e a cada aviso do Windows.
/// `passiva`: a barra deve estar à vista sem foco (o modo livre). Com foco, ela fica à vista
/// de qualquer jeito. `outras`: também nas telas que não são a do console.
pub fn atualizar(console: HMONITOR, passiva: bool, outras: bool) {
    let focada = focada();
    let fora = outras && FORA.load(std::sync::atomic::Ordering::Acquire);
    let alguma = passiva || fora;
    let vazia = BARRAS.with(|b| b.borrow().is_empty());
    if !alguma && !focada && vazia {
        return;
    }
    unsafe {
        let frente = GetAncestor(GetForegroundWindow(), GA_ROOT);
        let telas = crate::encaixe::telas();
        crate::janelas_vivas::ligar(crate::janelas_vivas::Dono::Barra, alguma || focada);
        if !passiva {
            CONHECIDAS.with(|c| *c.borrow_mut() = None);
        }
        if !alguma && !focada {
            // Nada à vista: esconde e devolve as faixas, sem ler janela nenhuma.
            BARRAS.with(|b| {
                for b in b.borrow_mut().iter_mut() {
                    b.passiva = false;
                    esconder(b);
                }
            });
            return;
        }
        let quero: Vec<(usize, crate::encaixe::Tela)> = telas.iter().copied().enumerate().filter(|(_, t)| t.alca == console.0 as isize || outras).take(JANELAS.len()).collect();
        // Monitor desligado (ou a opção das outras telas desligada): a barra dele sai.
        let sairam: Vec<Barra> = BARRAS.with(|b| {
            let mut b = b.borrow_mut();
            let (ficam, saem) = std::mem::take(&mut *b).into_iter().partition(|b: &Barra| quero.iter().any(|(_, t)| t.alca == b.tela));
            *b = ficam;
            saem
        });
        for b in sairam {
            let (focada, arrumando, anterior) = (b.focada, b.arrumando, b.anterior);
            b.desfazer();
            if focada && arrumando.is_none() && IsWindow(anterior).as_bool() {
                let _ = SetForegroundWindow(anterior);
            }
        }
        for (_, t) in &quero {
            if BARRAS.with(|b| b.borrow().iter().any(|b| b.tela == t.alca)) || t.alca == console.0 as isize && !passiva && !focada {
                continue;
            }
            let Some((hwnd, vidro)) = criar() else { continue };
            trocar_registro(0, hwnd.0 as usize);
            BARRAS.with(|b| b.borrow_mut().push(Barra::nova(hwnd, t.alca, vidro)));
        }
        let retrato = crate::janelas_vivas::retrato();
        let janelas = &retrato.janelas;
        if passiva {
            for h in novas(janelas.iter().map(|j| j.hwnd)) {
                if crate::encaixe::AGRESSIVO.load(std::sync::atomic::Ordering::Relaxed) && crate::mouse_controle::controle_em_uso() && !retrato.admin.contains(&h) {
                    crate::encaixe::assumir(h);
                }
            }
        }
        let chamando = CHAMANDO.with(|c| {
            let mut c = c.borrow_mut();
            c.retain(|h| *h != frente.0 as usize && IsWindow(HWND(*h as *mut _)).as_bool());
            let mut c = c.clone();
            c.extend(&retrato.admin);
            c
        });
        let onde: HashMap<usize, u8> = janelas
            .iter()
            .filter_map(|j| telas.iter().position(|t| t.alca == j.tela).map(|i| (j.hwnd, i as u8 + 1)))
            .collect();
        // A janela de um jogo no quick resume está parada: trazê-la prenderia a frente.
        let guardadas: Vec<usize> = if crate::retomar::quantos() == 0 { Vec::new() } else {
            let dele = |h: usize| { let mut pid = 0; GetWindowThreadProcessId(HWND(h as *mut _), Some(&mut pid)); crate::retomar::e_guardado(pid) };
            janelas.iter().map(|j| j.hwnd).filter(|h| dele(*h)).collect()
        };
        let minuto = agora_minuto();
        let mediu = MEDIDOR.with(|m| m.borrow_mut().ler(Instant::now()));
        let outro_perfil = PERFIL.with(|p| std::mem::take(&mut p.borrow_mut().1));
        BARRAS.with(|todas| {
            let mut todas = todas.borrow_mut();
            for b in todas.iter_mut() {
                let Some((numero, t)) = quero.iter().find(|(_, t)| t.alca == b.tela).map(|(i, t)| (*i as u8 + 1, t)) else { continue };
                let passiva = passiva || fora && t.alca != console.0 as isize;
                let era_principal = std::mem::replace(&mut b.principal, t.alca == console.0 as isize);
                let eram_varias = std::mem::replace(&mut b.varias_telas, telas.len() > 1);
                if b.focada && frente == b.hwnd {
                    b.pedido_em = None;
                } else if b.focada && b.pedido_em.is_none_or(|t| t.elapsed() > FOLGA_FOCO) {
                    if b.arrumando.is_some_and(|a| a == frente.0 as usize) || b.mexendo.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
                        // A janela arrumada tomou a frente ao se mexer: o controle volta para cá.
                        b.pedido_em = Some(Instant::now());
                        tomar_frente(b.hwnd);
                    } else {
                        // A frente foi para outro lugar (Alt+Tab, um clique fora).
                        marcar_foco(b, false);
                        b.arrumando = None;
                        b.pedido_em = None;
                        crate::barra_previa::fechar();
                    }
                }
                // Um app de verdade em tela cheia (vídeo, apresentação) fica sem a barra por
                // cima, como a do Windows faz. Vale a janela de cima DESTA tela, que pode não
                // ser a da frente: o vídeo num monitor e a pessoa no outro.
                let de_cima = if crate::monitors::of_window(frente).0 as isize == b.tela && !e_barra(frente.0 as usize) && !crate::monitors::is_shell(frente) {
                    frente
                } else {
                    janelas.iter().filter(|j| onde.get(&j.hwnd) == Some(&numero)).map(|j| HWND(j.hwnd as *mut _)).find(|h| !IsIconic(*h).as_bool()).unwrap_or_default()
                };
                let coberta = !focada && cobre_a_tela(de_cima, t.tudo);
                b.passiva = passiva && !coberta;
                let pe = do_windows(t, crate::barra_tarefas::rodape(t.monitor()), b.reservada.map(|r| r.0));
                let r = faixa(t, pe);
                reservar(b, t, r, pe, passiva);
                if !(b.passiva || focada) {
                    if IsWindowVisible(b.hwnd).as_bool() {
                        b.sumir();
                    }
                    continue;
                }
                let mut mudou = outro_perfil && b.principal || era_principal != b.principal || eram_varias != b.varias_telas;
                if !focada && !e_barra(frente.0 as usize) && !crate::barra_menu::e_ele(frente.0 as usize) && !crate::iniciar::e_ele(frente.0 as usize) && !crate::telas_painel::e_ele(frente.0 as usize) && !crate::arquivos::e_ele(frente.0 as usize) && !crate::tarefas_painel::e_ele(frente.0 as usize) && !crate::rapido::e_ele(frente.0 as usize) && !crate::calendario::e_ele(frente.0 as usize) && !crate::programas_painel::e_ele(frente.0 as usize) && !crate::central_avisos::e_ela(frente.0 as usize) && !crate::copiados_vidro::e_ele(frente.0 as usize) && !crate::executar_vidro::e_ele(frente.0 as usize) && !crate::arranjo_completar::e_ela(frente.0 as usize) && b.frente != frente.0 as usize {
                    b.frente = frente.0 as usize;
                    mudou = true;
                }
                // Os jogos são só da barra do console, e o aberto sai do meio dos apps.
                let jogos = if b.principal { LISTA_DE_JOGOS.with(|j| j.borrow().clone()) } else { Vec::new() };
                let fica = |j: &&crate::alternar::Janela| !guardadas.contains(&j.hwnd) && !jogos.iter().any(|g| g.janela == j.hwnd);
                let mut itens = if b.principal {
                    juntar(&retrato.fixados, &janelas.iter().filter(fica).cloned().collect::<Vec<_>>())
                } else {
                    let dela: Vec<_> = janelas.iter().filter(fica).filter(|j| onde.get(&j.hwnd) == Some(&numero)).cloned().collect();
                    juntar(&retrato.fixados, &dela)
                };
                assentar(&mut itens, &b.itens);
                itens.insert(0, Item::botao_iniciar());
                // Sem o vidro não há painel para abrir.
                if b.vidro.is_some() {
                    itens.push(Item::botao_arquivos());
                    itens.push(Item::botao_tarefas());
                    itens.push(Item::botao_telas());
                    itens.push(Item::botao_rapido());
                }
                itens.splice(0..0, jogos.into_iter().map(|j| { let janela = janelas.iter().find(|w| w.hwnd == j.janela); Item::do_jogo(j, janela) }));
                marcar_telas(&mut itens, numero, &onde);
                for i in &mut itens {
                    i.chama = i.janelas.iter().any(|(h, _)| chamando.contains(h));
                }
                let mut refez = false;
                if itens != b.itens {
                    // O foco segue o programa, não a posição: uma janela que abre ou fecha no
                    // meio não pode trocar o alvo do próximo botão.
                    if let Some(i) = b.itens.get(b.foco).and_then(|velho| mesmo_item(velho, &itens)) {
                        b.foco = i;
                    }
                    if b.foco < PRIMEIRO {
                        b.foco = b.foco.min(itens.len().saturating_sub(1));
                    }
                    b.itens = itens;
                    let sobre = b.cursor.sobre.and_then(|_| icone_no_cursor(b));
                    b.cursor.refazer(b.itens.len(), sobre);
                    refez = true;
                }
                if r != b.faixa || b.fonte.is_invalid() {
                    b.faixa = r;
                    mudou = true;
                    let h = r.bottom - r.top;
                    if b.altura_fonte != h {
                        for f in [b.fonte, b.fonte_peq] {
                            if !f.is_invalid() {
                                let _ = DeleteObject(f);
                            }
                        }
                        b.fonte = criar_fonte((h as f32 * 0.26) as i32, 500);
                        b.fonte_peq = criar_fonte((h as f32 * 0.21) as i32, 500);
                        b.altura_fonte = h;
                    }
                }
                let escondida = !IsWindowVisible(b.hwnd).as_bool();
                if escondida {
                    b.fechado = crate::barra_vidro::sem_transparencia();
                    mudou = true;
                }
                if !no_lugar(b.hwnd, r) {
                    if let Some(v) = &b.vidro {
                        v.lugar(r, escondida);
                    }
                    let _ = SetWindowPos(b.hwnd, HWND_TOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
                }
                if refez || mudou {
                    b.pedir_icones();
                    mudou = true;
                }
                b.acertar_previa();
                if mudou || minuto != b.minuto || mediu && b.vidro.is_some() {
                    b.minuto = minuto;
                    b.repintar();
                }
            }
        });
    }
}

/// A barra já está à vista, neste retângulo e sem ninguém por cima? Então não há o que pedir.
unsafe fn no_lugar(h: HWND, r: RECT) -> bool {
    let mut atual = RECT::default();
    if !IsWindowVisible(h).as_bool() || GetWindowRect(h, &mut atual).is_err() || atual != r || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 == 0 {
        return false;
    }
    let mut acima = h;
    for _ in 0..256 {
        acima = GetWindow(acima, GW_HWNDPREV).unwrap_or_default();
        if acima.0.is_null() {
            return true;
        }
        let mut a = RECT::default();
        // A do vidro é dela, e fica sempre logo acima.
        if GetWindow(acima, GW_OWNER).is_ok_and(|d| d == h) {
            continue;
        }
        if IsWindowVisible(acima).as_bool() && !e_barra(acima.0 as usize) && GetWindowRect(acima, &mut a).is_ok() && a.left < r.right && a.right > r.left && a.top < r.bottom && a.bottom > r.top {
            return false;
        }
    }
    false
}

/// As janelas que nasceram desde a última volta. Na primeira, nenhuma: as que já estavam
/// abertas são da pessoa, do jeito que ela deixou.
fn novas(agora: impl Iterator<Item = usize>) -> Vec<usize> {
    CONHECIDAS.with(|c| {
        let mut c = c.borrow_mut();
        match c.as_mut() {
            None => {
                *c = Some(agora.collect());
                Vec::new()
            }
            Some(c) => agora.filter(|h| c.insert(*h)).collect(),
        }
    })
}

/// O que o X faz agora nesta janela: o primeiro pede, o segundo mata.
fn fechar_ou_forcar(h: usize, agora: Instant) -> Acao {
    let insiste = crate::encaixe::AGRESSIVO.load(std::sync::atomic::Ordering::Relaxed) && fechando(h, agora) == Some(true);
    FECHANDO.set(if insiste { None } else { Some((h, agora)) });
    if insiste { Acao::Forcar(h) } else { Acao::Fechar(h) }
}

/// Esta janela já recebeu o pedido? `true` depois do instante que separa o segundo aperto
/// de um toque duplo sem querer.
fn fechando(h: usize, agora: Instant) -> Option<bool> {
    let (qual, quando) = FECHANDO.get()?;
    let passou = agora.duration_since(quando);
    (qual == h && passou < Duration::from_secs(15)).then_some(passou >= Duration::from_millis(800))
}

/// A memória e o processador do PC, lidos só com a barra à vista: a cada 2 s, como no Smooth.
#[derive(Default)]
struct Medidor {
    lido: Option<Instant>,
    /// (ocioso, total) da última leitura: o uso é a diferença entre duas.
    tempos: (u64, u64),
    processador: std::collections::VecDeque<f32>,
    /// (em uso, total), em bytes.
    memoria: (u64, u64),
}

/// Quantas leituras o gráfico mostra.
const LEITURAS: usize = 30;

impl Medidor {
    /// Hora de ler de novo? Diz se há novidade.
    fn ler(&mut self, agora: Instant) -> bool {
        // As duas primeiras são logo, para o número não demorar.
        let espera = Duration::from_millis(if self.processador.is_empty() { 250 } else { 2000 });
        if self.lido.is_some_and(|t| agora.duration_since(t) < espera) {
            return false;
        }
        self.lido = Some(agora);
        let Some(tempos) = crate::processos::sistema() else { return false };
        self.anotar(tempos, crate::processos::memoria_total())
    }

    fn anotar(&mut self, tempos: (u64, u64), memoria: (u64, u64)) -> bool {
        self.memoria = memoria;
        let antes = std::mem::replace(&mut self.tempos, tempos);
        let (parado, total) = (tempos.0.saturating_sub(antes.0), tempos.1.saturating_sub(antes.1));
        if antes.1 == 0 || total == 0 {
            return false;
        }
        self.processador.push_back((1. - parado as f32 / total as f32).clamp(0., 1.));
        if self.processador.len() > LEITURAS {
            self.processador.pop_front();
        }
        true
    }

    fn uso(&self) -> Option<crate::barra_vidro::Uso> {
        let (usada, total) = self.memoria;
        if self.processador.is_empty() || total == 0 {
            return None;
        }
        let gb = |b: u64| format!("{:.1} GB", b as f64 / (1u64 << 30) as f64).replace('.', ",");
        let mut processador = vec![0.; LEITURAS - self.processador.len()];
        processador.extend(&self.processador);
        Some(crate::barra_vidro::Uso { memoria: usada as f32 / total as f32, usada: gb(usada), total: gb(total), processador })
    }
}

thread_local! {
    static MEDIDOR: RefCell<Medidor> = RefCell::default();
    static LISTA_DE_JOGOS: RefCell<Vec<Jogo>> = RefCell::default();
    /// O perfil do cartão, e se ele mudou desde a última volta.
    static PERFIL: RefCell<(Option<Perfil>, bool)> = RefCell::default();
}

/// O mesmo programa na lista nova: pela janela, ou pelo atalho de um fixado.
fn mesmo_item(velho: &Item, novos: &[Item]) -> Option<usize> {
    novos
        .iter()
        .position(|n| match (&velho.jogo, &n.jogo) {
            (Some(a), Some(b)) => a.alvo == b.alvo,
            _ => velho.iniciar && n.iniciar || velho.telas && n.telas || velho.arquivos && n.arquivos || velho.tarefas && n.tarefas || velho.rapido && n.rapido || velho.atalho.is_some() && n.atalho == velho.atalho,
        })
        .or_else(|| novos.iter().position(|n| n.janelas.iter().any(|(h, _)| velho.janelas.iter().any(|(v, _)| v == h))))
}

unsafe fn esconder(b: &mut Barra) {
    if b.reservada.take().is_some() {
        crate::encaixe::devolver(b.hwnd);
    }
    if IsWindowVisible(b.hwnd).as_bool() {
        b.sumir();
    }
}

/// O que falta reservar da nossa faixa: ela toda, numa tela sem barra do Windows, ou o tanto que
/// passa da dele. Só no modo livre: por cima do jogo a barra é passageira, e as janelas não devem
/// encolher e voltar por causa dela.
unsafe fn reservar(b: &mut Barra, t: &crate::encaixe::Tela, faixa: RECT, do_windows: i32, quer: bool) {
    if !quer {
        b.insistiu = 0;
        if b.reservada.take().is_some() {
            crate::encaixe::devolver(b.hwnd);
        }
        return;
    }
    let r = RECT { bottom: t.tudo.bottom - do_windows, ..faixa };
    let pedir = match b.reservada {
        // Outra appbar já ocupa o pé desta tela: não se empilha.
        None => t.livre.bottom == r.bottom,
        // A tela mudou de tamanho, ou o Explorer reiniciou e esqueceu a reserva.
        Some((antes, _)) if antes != r => {
            b.insistiu = 0;
            true
        }
        Some((_, quando)) => t.livre.bottom > r.top && b.insistiu < 4 && quando.elapsed() > Duration::from_secs(5),
    };
    if pedir {
        b.insistiu += 1;
        b.reservada = Some((r, Instant::now()));
        crate::encaixe::reservar(b.hwnd, r);
    }
}

unsafe fn cobre_a_tela(janela: HWND, tela: RECT) -> bool {
    // Escondida não cobre nada: o Matrix, ao ir para a área de trabalho, às vezes continua sendo a janela
    // da frente, e a barra não aparecia por causa dele.
    if janela.0.is_null() || !IsWindowVisible(janela).as_bool() || crate::monitors::is_shell(janela) {
        return false;
    }
    // Um enfeite do tamanho da tela (o clique passa, ou nunca toma a frente) não é tela cheia.
    if crate::alternar::atravessa(janela) || GetWindowLongW(janela, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 {
        return false;
    }
    // Maximizada não é tela cheia, mesmo numa tela sem faixa reservada; o vídeo em tela cheia de
    // um navegador que estava maximizado é.
    let mut r = RECT::default();
    let mut classe = [0u16; 128];
    let n = GetClassNameW(janela, &mut classe).max(0) as usize;
    let estilo = WINDOW_STYLE(GetWindowLongW(janela, GWL_STYLE) as u32);
    GetWindowRect(janela, &mut r).is_ok() && crate::smooth::janelas::is_fullscreen_window(&String::from_utf16_lossy(&classe[..n]), estilo, IsZoomed(janela).as_bool(), r, tela)
}

/// A barra em foco, se há uma.
fn com_foco<T>(f: impl FnOnce(&mut Barra) -> T) -> Option<T> {
    BARRAS.with(|b| b.borrow_mut().iter_mut().find(|b| b.focada).map(f))
}

/// As telas com a nossa barra à vista.
pub fn telas_a_vista() -> Vec<isize> {
    BARRAS.with(|b| b.borrow().iter().filter(|b| b.passiva || b.focada).map(|b| b.tela).collect())
}

/// A janela da frente está nesta tela, e em tela cheia?
pub fn tela_cheia_em(tela: isize) -> bool {
    unsafe {
        let frente = GetAncestor(GetForegroundWindow(), GA_ROOT);
        crate::monitors::of_window(frente).0 as isize == tela && crate::encaixe::telas().iter().any(|t| t.alca == tela && cobre_a_tela(frente, t.tudo))
    }
}

pub fn focada() -> bool {
    BARRAS.with(|b| b.borrow().iter().any(|b| b.focada))
}

/// O toque no Xbox/PS: a barra do console aparece em foco e toma a frente.
pub fn focar(console: HMONITOR, outras: bool) {
    unsafe {
        let anterior = GetAncestor(GetForegroundWindow(), GA_ROOT);
        let tem = || BARRAS.with(|b| b.borrow().iter().any(|b| b.tela == console.0 as isize));
        if !tem() {
            let Some((hwnd, vidro)) = criar() else { return };
            trocar_registro(0, hwnd.0 as usize);
            BARRAS.with(|b| b.borrow_mut().push(Barra::nova(hwnd, console.0 as isize, vidro)));
        }
        let passiva = BARRAS.with(|b| {
            let mut todas = b.borrow_mut();
            let passiva = todas.iter().any(|b| b.passiva && b.tela == console.0 as isize);
            if let Some(b) = todas.iter_mut().find(|b| b.tela == console.0 as isize) {
                marcar_foco(b, true);
                b.arrumando = None;
                b.escolha = None;
                b.pedido_em = Some(Instant::now());
            }
            for b in todas.iter_mut() {
                b.anterior = anterior;
                b.frente = anterior.0 as usize;
            }
            passiva
        });
        atualizar(console, passiva, outras);
        com_foco(|b| {
            // O foco começa no programa da frente, ou no primeiro (depois do Iniciar).
            b.foco = b.itens.iter().position(|i| i.janelas.iter().any(|(h, _)| *h == b.frente)).unwrap_or_else(|| primeiro_app(&b.itens));
            b.repintar();
            tomar_frente(b.hwnd);
            b.previa_do_foco();
        });
    }
}

/// LB/RB: o foco passa para a barra da próxima tela (da esquerda para a direita).
unsafe fn outra_barra(passo: i32) {
    let ordem = crate::encaixe::telas();
    BARRAS.with(|b| {
        let mut todas = b.borrow_mut();
        todas.sort_by_key(|b| ordem.iter().position(|t| t.alca == b.tela));
        let n = todas.len();
        let Some(de) = todas.iter().position(|b| b.focada).filter(|_| n > 1) else { return };
        let para = (de as i32 + passo).rem_euclid(n as i32) as usize;
        let (anterior, frente) = (todas[de].anterior, todas[de].frente);
        todas[de].focada = false;
        todas[de].pedido_em = None;
        todas[de].repintar();
        let b = &mut todas[para];
        marcar_foco(b, true);
        b.escolha = None;
        b.pedido_em = Some(Instant::now());
        b.anterior = anterior;
        b.frente = frente;
        b.foco = b.itens.iter().position(|i| i.janelas.iter().any(|(h, _)| *h == frente)).unwrap_or_else(|| primeiro_app(&b.itens));
        b.repintar();
        // A frente já é nossa (a outra barra): o pedido direto basta; senão, o atalho.
        if !SetForegroundWindow(b.hwnd).as_bool() {
            tomar_frente(b.hwnd);
        }
        b.previa_do_foco();
    });
}

/// A tecla de atalho chegou a esta janela: a frente é dela.
pub unsafe fn atalho_da_frente(h: HWND, qual: usize) {
    if qual == ATALHO_FOCO as usize {
        let _ = UnregisterHotKey(h, ATALHO_FOCO);
        let _ = SetForegroundWindow(h);
    }
}

/// O lugar do menu Iniciar na barra desta tela; `None` com a barra lisa, que não tem vidro.
pub fn ancora(tela: isize) -> Option<Ancora> {
    ancora_em(tela, |i| i.iniciar)
}

/// O do menu Iniciar com a barra fora da vista: o lugar é o mesmo que ela daria.
pub fn ancora_sem_barra(tela: isize, volta: usize) -> Option<Ancora> {
    let t = crate::monitors::rect_of_id(tela)?;
    let alto = ((t.bottom - t.top) as f32 / 18.).round() as i32;
    Some(Ancora { barra: 0, tela, tudo: t, faixa: RECT { top: t.bottom - alto, ..t }, botao: (t.left + t.right) / 2, cores: cores_do_vidro(crate::temas::no_xbox()), fechado: crate::barra_vidro::sem_transparencia(), volta })
}

/// O do painel das telas.
pub fn ancora_das_telas(tela: isize) -> Option<Ancora> {
    ancora_em(tela, |i| i.telas)
}

pub fn ancora_dos_arquivos(tela: isize) -> Option<Ancora> {
    ancora_em(tela, |i| i.arquivos)
}

/// O da central de avisos, que nasce da hora.
pub fn ancora_dos_avisos(tela: isize) -> Option<Ancora> {
    BARRAS.with(|b| b.borrow().iter().find(|b| b.tela == tela && b.vidro.is_some()).map(Barra::ancora))
}

/// A barra da tela do console, à vista: os avisos aparecem em cima dela.
pub fn ancora_do_console() -> Option<Ancora> {
    BARRAS.with(|b| b.try_borrow().ok()?.iter().find(|b| b.principal && b.vidro.is_some() && (b.passiva || b.focada)).map(Barra::ancora))
}

/// O do gerenciador de tarefas.
pub fn ancora_das_tarefas(tela: isize) -> Option<Ancora> {
    ancora_em(tela, |i| i.tarefas)
}

pub fn ancora_do_rapido(tela: isize) -> Option<Ancora> {
    ancora_em(tela, |i| i.rapido)
}

/// O do calendário: o meio do relógio.
pub fn ancora_do_relogio(tela: isize) -> Option<Ancora> {
    let a = ancora_do_rapido(tela)?;
    let meio = BARRAS.with(|b| b.borrow().iter().find(|b| b.tela == tela).and_then(|b| b.vidro.as_ref()?.relogio_em()))?;
    Some(Ancora { botao: a.faixa.left + meio.cx() as i32, ..a })
}

fn ancora_em(tela: isize, qual: impl Fn(&Item) -> bool) -> Option<Ancora> {
    BARRAS.with(|b| {
        let b = b.borrow();
        let b = b.iter().find(|b| b.tela == tela && b.vidro.is_some())?;
        let r = b.faixa;
        let i = b.itens.iter().position(qual)?;
        let (x, lado) = *b.posicoes().get(i)?;
        Some(Ancora {
            barra: b.hwnd.0 as usize,
            tela,
            tudo: crate::monitors::rect_of_id(tela).unwrap_or(r),
            faixa: r,
            botao: r.left + x + lado / 2,
            cores: cores_do_vidro(crate::temas::no_xbox()),
            fechado: b.fechado,
            volta: if b.focada { b.anterior.0 as usize } else { b.frente },
        })
    })
}

/// O menu Iniciar abriu ou fechou: o botão dele acende ou apaga.
pub fn repintar_todas() {
    BARRAS.with(|b| {
        if let Ok(mut b) = b.try_borrow_mut() {
            b.iter_mut().filter(|b| b.passiva || b.focada).for_each(Barra::repintar);
        }
    });
}

/// O pedido que vem aí é do controle.
pub fn marcar_controle() {
    PELO_CONTROLE.set(true);
}

/// Os botões do controle no menu Iniciar. `fixo`: o que o X faz agora, se faz algo. `abas`: em todos
/// os apps, os ombros trocam de aba e os gatilhos, de letra.
pub fn dicas_do_menu(fixo: Option<&'static str>, abas: bool) -> Vec<Dica> {
    let xbox = crate::temas::no_xbox();
    let tom = |casa: COLORREF, console: COLORREF| tinta(if xbox { console } else { casa });
    let dica = |botao, rotulo, cor| Dica { botao, rotulo, cor, anel: xbox };
    let mut v = vec![dica("A", "Abrir", tom(cor(60, 170, 60), cor(134, 192, 108)))];
    v.extend(fixo.map(|f| dica("X", f, tom(cor(44, 124, 222), cor(118, 169, 220)))));
    v.extend([dica("Y", "Buscar", tom(cor(206, 160, 30), cor(217, 183, 102))), dica("B", "Voltar", tom(cor(210, 64, 64), cor(223, 122, 114)))]);
    if abas {
        let neutra = tom(cor(92, 86, 80), cor(200, 200, 200));
        v.extend([dica("LB RB", "Aba", neutra), dica("LT RT", "Letra", neutra)]);
    }
    v
}

/// A tecla chegou: a janela que a pediu a solta e já pode tomar a frente.
pub unsafe fn soltar_atalho(hwnd: HWND) {
    let _ = UnregisterHotKey(hwnd, ATALHO_FOCO);
}

/// A frente pela tecla de atalho registrada (ver o começo do arquivo).
pub unsafe fn tomar_frente(hwnd: HWND) {
    if GetForegroundWindow() == hwnd {
        return;
    }
    if [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, VK_F24].iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0) {
        let _ = SetForegroundWindow(hwnd);
        return;
    }
    // Um registro que ficou de uma tecla perdida sai antes (ver `try_focus_dashboard`).
    let _ = UnregisterHotKey(hwnd, ATALHO_FOCO);
    if RegisterHotKey(hwnd, ATALHO_FOCO, MOD_NOREPEAT, VK_F24.0 as u32).is_ok() {
        let teclas = [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP].map(|flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_F24, dwFlags: flags, ..Default::default() } } });
        if SendInput(&teclas, std::mem::size_of::<INPUT>() as i32) != 2 {
            let _ = UnregisterHotKey(hwnd, ATALHO_FOCO);
            let _ = SetForegroundWindow(hwnd);
        }
    } else {
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Tira o foco da barra. `devolver`: a frente volta para quem estava (o B); sem isso, quem
/// chamou vai levar a frente para outro lugar (o app escolhido, a Tungsten).
pub fn soltar(devolver: bool) {
    unsafe {
        BARRAS.with(|todas| {
            let mut todas = todas.borrow_mut();
            let Some(b) = todas.iter_mut().find(|b| b.focada) else { return };
            marcar_foco(b, false);
            b.arrumando = None;
            b.pedido_em = None;
            crate::barra_previa::fechar();
            // Nunca para uma janela encoberta (a Pesquisa fechada): ela seguraria o foco invisível.
            if devolver && GetForegroundWindow() == b.hwnd {
                if IsWindow(b.anterior).as_bool() && !crate::monitors::encoberta(b.anterior) {
                    if IsIconic(b.anterior).as_bool() {
                        let _ = ShowWindow(b.anterior, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(b.anterior);
                } else {
                    // Sem para onde voltar: a área de trabalho. A frente não pode ficar na
                    // barra, que é do Tungsten (o mouse do controle se desliga nela).
                    let _ = SetForegroundWindow(GetShellWindow());
                }
            }
            for b in todas.iter_mut() {
                if !b.passiva {
                    b.sumir();
                } else {
                    b.repintar();
                }
            }
        });
    }
}

/// Um botão do controle com a barra em foco. Devolve o que o laço deve fazer.
pub fn entrada(kind: crate::input::Kind) -> Option<Acao> {
    use crate::input::{Direction, Kind};
    PELO_CONTROLE.set(true);
    crate::mouse_controle::anotar_uso();
    if com_foco(|b| b.arrumando.is_some()).unwrap_or(false) {
        return arrumar(kind);
    }
    match kind {
        Kind::Back => {
            soltar(true);
            return None;
        }
        // O recorte de tela: a barra sai da frente antes da foto.
        Kind::R3 => {
            soltar(true);
            crate::recorte::pedir();
            return None;
        }
        Kind::TabPrev => unsafe {
            outra_barra(-1);
            return None;
        },
        Kind::TabNext => unsafe {
            outra_barra(1);
            return None;
        },
        _ => {}
    }
    com_foco(|b| {
        let n = b.itens.len();
        let acao = match kind {
            Kind::Move(Direction::Left) if n > 0 => {
                b.foco = vizinho(b.foco, n, b.reservas.cartao > 0, &b.depois_dos_apps(), false);
                b.escolha = None;
                None
            }
            Kind::Move(Direction::Right) if n > 0 => {
                b.foco = vizinho(b.foco, n, b.reservas.cartao > 0, &b.depois_dos_apps(), true);
                b.escolha = None;
                None
            }
            Kind::Move(d @ (Direction::Up | Direction::Down)) => {
                b.escolha = b.itens.get(b.foco).and_then(|i| vizinha_na_previa(i, b.alvo_do_foco(), d == Direction::Up));
                None
            }
            Kind::Accept if b.foco == CARTAO => Some(Acao::Perfil),
            Kind::Accept | Kind::Alternate if b.foco == RELOGIO => acao_da_hora(b.tela, crate::avisos_de_fora::ligadas(), kind == Kind::Alternate),
            Kind::Accept | Kind::Alternate if b.foco >= PRIMEIRO && b.foco < RELOGIO => {
                let i = b.foco - PRIMEIRO;
                if let (Some(id), Some(r)) = (b.bandeja.get(i).map(|m| m.id), b.lugar_do_miudo(i)) {
                    bandeja_barra::controle(id, kind == Kind::Alternate, ((r.left + r.right) / 2, (r.top + r.bottom) / 2));
                }
                None
            }
            Kind::Accept => b.alvo_do_foco().map(Acao::Trazer).or_else(|| b.itens.get(b.foco).and_then(|i| acao_de(i, b.anterior.0 as usize, b.tela))),
            Kind::Alternate => b.alvo_do_foco().map(|h| fechar_ou_forcar(h, Instant::now())),
            Kind::Search => {
                let escolhida = b.escolha.and(b.alvo_do_foco());
                if let Some(h) = escolhida.or_else(|| b.itens.get(b.foco).and_then(|i| janela_a_arrumar(i, b.anterior.0 as usize))) {
                    b.arrumando = Some(h);
                    crate::encaixe::comecar(h);
                }
                None
            }
            Kind::Menu if b.varias_telas => {
                crate::encaixe::juntar(b.tela);
                b.mexendo = Some(Instant::now());
                b.pedido_em = b.mexendo;
                None
            }
            _ => None,
        };
        // O cursor parado em cima da barra não deixa um segundo destaque aceso; se ele andar, volta.
        if matches!(kind, Kind::Move(_)) && b.cursor.sobre.take().is_some() {
            if let Some(v) = &mut b.vidro {
                v.cursor(None, None);
            }
        }
        b.repintar();
        b.previa_do_foco();
        acao
    })
    .flatten()
}

/// O que a hora abre. Com os avisos dos outros programas ligados, o clique é deles e o botão direito (X no
/// controle) é do calendário; sem eles, o clique é do calendário.
fn acao_da_hora(tela: isize, avisos: bool, outro: bool) -> Option<Acao> {
    match (avisos, outro) {
        (true, false) => Some(Acao::Avisos(tela)),
        (true, true) | (false, false) => Some(Acao::Calendario(tela)),
        (false, true) => None,
    }
}

/// O próximo foco para um lado, dando a volta. O cartão, quando há, vem antes do primeiro ícone.
/// Depois do último vêm os `depois`: os de perto do relógio e a hora.
fn vizinho(foco: usize, n: usize, cartao: bool, depois: &[usize], direita: bool) -> usize {
    let ordem: Vec<usize> = cartao.then_some(CARTAO).into_iter().chain(0..n).chain(depois.iter().copied()).collect();
    let lugar = ordem.iter().position(|o| *o == foco).unwrap_or(0);
    ordem[(lugar + if direita { 1 } else { ordem.len() - 1 }) % ordem.len()]
}

/// A janela seguinte (ou a anterior) entre as do ícone, dando a volta.
fn vizinha_na_previa(item: &Item, de: Option<usize>, seguinte: bool) -> Option<usize> {
    let n = item.janelas.len();
    let i = item.janelas.iter().position(|(h, _)| Some(*h) == de)?;
    item.janelas.get((i + if seguinte { 1 } else { n - 1 }) % n).map(|(h, _)| *h)
}

/// A janela que o Y arruma: a do programa que estava na frente, ou a mais recente dele.
pub(crate) fn janela_a_arrumar(item: &Item, frente: usize) -> Option<usize> {
    item.janelas.iter().find(|(h, _)| *h == frente).or(item.mais_recente()).map(|(h, _)| *h)
}

/// Os botões enquanto uma janela é arrumada.
fn arrumar(kind: crate::input::Kind) -> Option<Acao> {
    use crate::input::Kind;
    com_foco(|b| {
        let mut acao = None;
        match kind {
            Kind::Move(d) => crate::encaixe::andar(d),
            Kind::TabPrev => crate::encaixe::outra_tela(-1),
            Kind::TabNext => crate::encaixe::outra_tela(1),
            Kind::Alternate => {
                crate::encaixe::dividir();
                b.mexendo = Some(Instant::now());
            }
            Kind::Menu => {
                crate::encaixe::arranjar();
                b.mexendo = Some(Instant::now());
            }
            Kind::Accept | Kind::Search => acao = b.arrumando.take().map(Acao::Trazer),
            Kind::Back => {
                crate::encaixe::desfazer();
                b.arrumando = None;
            }
            _ => return None,
        }
        // A janela pode tomar a frente ao se mexer: a barra espera por ela de novo.
        b.pedido_em = Some(Instant::now());
        b.repintar();
        acao
    })
    .flatten()
}

/// O que o mouse (ou o cursor do controle) pediu desde a última volta, na ordem.
pub fn cliques() -> Vec<Acao> {
    let mut v = PEDIDAS.take();
    v.append(&mut DO_MENU.lock().unwrap_or_else(|e| e.into_inner()));
    if !v.is_empty() {
        PELO_CONTROLE.set(false);
    }
    v
}

/// Põe um pedido na fila do laço e o acorda.
pub fn pedir_acao(a: Acao) {
    PEDIDAS.with(|p| p.borrow_mut().push(a));
    crate::wake::notify();
}

/// O escolhido no menu do botão direito, que mora em outra thread.
static DO_MENU: std::sync::Mutex<Vec<Acao>> = std::sync::Mutex::new(Vec::new());
pub fn pedir_do_menu(v: Vec<Acao>) {
    DO_MENU.lock().unwrap_or_else(|e| e.into_inner()).extend(v);
    crate::wake::notify();
}

/// O que cada botão do mouse faz num ícone. O direito, num programa, abre o menu (`barra_menu`).
fn acao_do_mouse(item: &Item, frente: usize, tela: isize, botao: u32) -> Option<Acao> {
    let janela = janela_a_arrumar(item, frente);
    match botao {
        WM_RBUTTONUP if item.iniciar => Some(Acao::MenuDoIniciar),
        WM_RBUTTONUP => None,
        WM_MBUTTONUP => janela.map(Acao::Fechar),
        _ if item.janelas.len() == 1 && item.janelas[0].0 == frente => Some(Acao::Minimizar(frente)),
        _ => acao_de(item, frente, tela),
    }
}

/// O cursor deve acompanhar a janela do último pedido?
pub fn pelo_controle() -> bool {
    PELO_CONTROLE.get()
}

/// Fecha as barras (a Tungsten está saindo).
pub fn destruir() {
    unsafe {
        crate::janelas_vivas::ligar(crate::janelas_vivas::Dono::Barra, false);
        crate::barra_previa::destruir();
        for b in BARRAS.with(|b| std::mem::take(&mut *b.borrow_mut())) {
            b.desfazer();
        }
    }
    // A faixa reservada é devolvida antes de o processo acabar.
    crate::encaixe::esperar(Duration::from_millis(800));
}

/// Quantos dos primeiros são da ilha dos jogos.
fn quantos_jogos(itens: &[Item]) -> usize {
    itens.iter().take_while(|i| i.jogo.is_some()).count()
}

/// O primeiro depois dos jogos e do Iniciar.
fn primeiro_app(itens: &[Item]) -> usize {
    itens.iter().position(|i| !i.botao() && i.jogo.is_none()).unwrap_or(0)
}

/// Em que ícone cai este `x` da barra, ou se é no `CARTAO`.
fn icone_em(b: &Barra, x: i32) -> Option<usize> {
    if b.reservas.no_cartao(x, b.faixa.bottom - b.faixa.top) {
        return Some(CARTAO);
    }
    if let Some(v) = &b.vidro {
        if let Some(i) = v.miudo_em(x) {
            return Some(PRIMEIRO + i);
        }
        if v.no_relogio(x) {
            return Some(RELOGIO);
        }
    }
    b.posicoes().iter().position(|(px, lado)| x >= *px && x < px + lado)
}

unsafe fn icone_no_cursor(b: &Barra) -> Option<usize> {
    let mut p = POINT::default();
    GetCursorPos(&mut p).ok()?;
    let r = b.faixa;
    (p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom).then(|| icone_em(b, p.x - r.left)).flatten()
}

/// O cursor andou, saiu, apertou ou soltou: a animação começa se algo mudou.
/// `onde`: o ponto da barra; sem ele, o cursor saiu.
unsafe fn cursor(h: HWND, onde: Option<(i32, i32)>, f: impl FnOnce(&Barra) -> (Option<usize>, bool)) {
    BARRAS.with(|todas| {
        let Ok(mut todas) = todas.try_borrow_mut() else { return };
        let Some(b) = todas.iter_mut().find(|b| b.hwnd == h) else { return };
        let (sobre, apertado) = f(b);
        // A lente e a luz acompanham cada passo do cursor, mesmo dentro do mesmo ícone.
        if let Some(v) = &mut b.vidro {
            v.cursor(onde.map(|p| p.0 as f32), sobre);
            if let (Some((x, y)), Some(i), true) = (onde, sobre, apertado && !b.cursor.apertado) {
                v.apertar(i, x as f32, y as f32);
            } else if let (Some(i), true) = (b.cursor.sobre, b.cursor.apertado && !apertado) {
                v.soltar(i, false);
            }
        }
        if (sobre, apertado) == (b.cursor.sobre, b.cursor.apertado) {
            return;
        }
        // Só na entrada: o Windows avisa uma vez quando o cursor deixa a janela.
        if b.cursor.sobre.is_none() && sobre.is_some() {
            let mut aviso = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = TrackMouseEvent(&mut aviso);
        }
        // Com o controle na barra, a prévia é a do foco dele.
        if b.cursor.sobre != sobre && !b.focada {
            match sobre.and_then(|i| b.previa_de(i)) {
                Some(p) if p.janelas.is_empty() => {
                    let _ = KillTimer(h, RELOGIO_DA_PREVIA);
                    crate::barra_previa::fechar();
                }
                Some(p) if crate::barra_previa::aberta() => crate::barra_previa::mostrar(p),
                Some(_) => {
                    SetTimer(h, RELOGIO_DA_PREVIA, crate::barra_previa::ABRIR.as_millis() as u32, None);
                }
                None => {
                    let _ = KillTimer(h, RELOGIO_DA_PREVIA);
                    crate::barra_previa::largar();
                }
            }
        }
        (b.cursor.sobre, b.cursor.apertado) = (sobre, apertado);
        b.cursor.luz.resize(b.itens.len(), 0.);
        if b.vidro.is_some() || crate::motion::system_prefers_reduced() || !IsWindowVisible(h).as_bool() {
            b.cursor.passo(1.);
        } else if b.cursor.andou.is_none() {
            b.cursor.andou = Some(Instant::now());
            SetTimer(h, RELOGIO_DO_CURSOR, 10, None);
        }
        b.repintar();
    });
}

/// O ícone de perto do relógio debaixo deste `x` da barra, e o ponto na tela.
fn miudo_em(h: HWND, lp: LPARAM) -> Option<(u32, (i32, i32))> {
    let (x, y) = ((lp.0 & 0xffff) as i16 as i32, (lp.0 >> 16 & 0xffff) as i16 as i32);
    BARRAS.with(|b| {
        let b = b.try_borrow().ok()?;
        let b = b.iter().find(|b| b.hwnd == h)?;
        let i = b.vidro.as_ref()?.miudo_em(x)?;
        Some((b.bandeja.get(i)?.id, (b.faixa.left + x, b.faixa.top + y)))
    })
}

/// O cursor andou (ou saiu): o dono do ícone debaixo dele fica sabendo, e o nome espera ele parar.
unsafe fn passou_na_bandeja(h: HWND, lp: Option<LPARAM>) {
    let em = lp.and_then(|l| miudo_em(h, l));
    thread_local!(static ERA: Cell<Option<u32>> = const { Cell::new(None) });
    let id = em.map(|e| e.0);
    if ERA.replace(id) != id {
        crate::avisos_vidro::largar_dica();
        let _ = if id.is_some() { SetTimer(h, RELOGIO_DA_DICA, bandeja_barra::PARADO.as_millis() as u32, None) != 0 } else { KillTimer(h, RELOGIO_DA_DICA).is_ok() };
    }
    if em.is_some() || id.is_none() {
        bandeja_barra::passou(id, em.map_or((0, 0), |e| e.1));
    }
}

/// Refaz o desenho da barra desta janela, se ninguém está no meio de mexer nela.
fn repintar_a(h: HWND, f: impl FnOnce(&mut Barra)) {
    BARRAS.with(|b| {
        if let Ok(mut b) = b.try_borrow_mut() {
            if let Some(b) = b.iter_mut().find(|b| b.hwnd == h) {
                f(b);
                b.repintar();
            }
        }
    });
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_HOTKEY if wp.0 == ATALHO_FOCO as usize => {
            atalho_da_frente(h, wp.0);
            LRESULT(0)
        }
        // Num ícone de perto do relógio, quem decide é o dono dele.
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP if miudo_em(h, lp).is_some() => {
            let _ = KillTimer(h, RELOGIO_DA_DICA);
            crate::avisos_vidro::largar_dica();
            crate::barra_previa::fechar();
            let onde = ((lp.0 & 0xffff) as i16 as i32, (lp.0 >> 16 & 0xffff) as i16 as i32);
            cursor(h, Some(onde), |b| (icone_em(b, onde.0), matches!(m, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN)));
            if let Some((id, onde)) = miudo_em(h, lp) {
                if bandeja_barra::botao(m, id, onde) {
                    repintar_a(h, |_| ());
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
            let (x, y) = ((lp.0 & 0xffff) as i16 as i32, (lp.0 >> 16 & 0xffff) as i16 as i32);
            cursor(h, Some((x, y)), |b| (icone_em(b, x), false));
            let _ = KillTimer(h, RELOGIO_DA_PREVIA);
            crate::barra_previa::fechar();
            if m == WM_RBUTTONUP {
                let menu = BARRAS.with(|b| {
                    let b = b.try_borrow().ok()?;
                    let b = b.iter().find(|b| b.hwnd == h)?;
                    let item = b.itens.get(icone_em(b, x)?)?;
                    let telas = if b.varias_telas { 2 } else { 1 };
                    Some((crate::barra_menu::linhas(item, b.frente, b.tela, telas), b.faixa.left + x, b.faixa.top))
                });
                if let Some((linhas, x, y)) = menu {
                    crate::barra_menu::abrir(linhas, x, y);
                }
            }
            let acao = BARRAS.with(|b| {
                let b = b.try_borrow().ok()?;
                let b = b.iter().find(|b| b.hwnd == h)?;
                match icone_em(b, x)? {
                    CARTAO => (m == WM_LBUTTONUP).then_some(Acao::Perfil),
                    RELOGIO if m == WM_LBUTTONUP || m == WM_RBUTTONUP => acao_da_hora(b.tela, crate::avisos_de_fora::ligadas(), m == WM_RBUTTONUP),
                    RELOGIO => None,
                    i => acao_do_mouse(b.itens.get(i)?, b.frente, b.tela, m),
                }
            });
            if let Some(a) = acao {
                // Quem abre ou vem para a frente dá um pulo; quem vai embora, não.
                if matches!(a, Acao::Trazer(_) | Acao::Abrir { .. } | Acao::Iniciar(_) | Acao::Jogar(_)) {
                    BARRAS.with(|b| {
                        let Ok(mut b) = b.try_borrow_mut() else { return };
                        let Some(b) = b.iter_mut().find(|b| b.hwnd == h) else { return };
                        if let (Some(i), Some(v)) = (icone_em(b, x), &mut b.vidro) {
                            v.soltar(i, true);
                        }
                    });
                }
                pedir_acao(a);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN => {
            passou_na_bandeja(h, Some(lp));
            let (x, y) = ((lp.0 & 0xffff) as i16 as i32, (lp.0 >> 16 & 0xffff) as i16 as i32);
            // O botão que desceu fora da barra (um arrasto que passa por ela) não aperta nada.
            cursor(h, Some((x, y)), |b| {
                let i = icone_em(b, x);
                (i, i.is_some() && (m == WM_LBUTTONDOWN || (b.cursor.apertado && wp.0 & 1 != 0 && b.cursor.sobre == i)))
            });
            LRESULT(0)
        }
        SAIU_O_CURSOR => {
            passou_na_bandeja(h, None);
            cursor(h, None, |_| (None, false));
            LRESULT(0)
        }
        WM_TIMER if wp.0 == RELOGIO_DO_CURSOR => {
            BARRAS.with(|b| {
                let Ok(mut b) = b.try_borrow_mut() else { return };
                let Some(b) = b.iter_mut().find(|b| b.hwnd == h) else { return };
                let agora = Instant::now();
                let dt = b.cursor.andou.map_or(1., |t| (agora - t).as_secs_f32());
                b.cursor.andou = b.cursor.passo(dt).then_some(agora);
                if b.cursor.andou.is_none() {
                    let _ = KillTimer(h, RELOGIO_DO_CURSOR);
                }
                let _ = InvalidateRect(h, None, false);
            });
            LRESULT(0)
        }
        WM_TIMER if wp.0 == RELOGIO_DA_DICA => {
            let _ = KillTimer(h, RELOGIO_DA_DICA);
            BARRAS.with(|b| {
                let Ok(b) = b.try_borrow() else { return };
                if let Some((b, i)) = b.iter().find(|b| b.hwnd == h).and_then(|b| Some((b, b.cursor.sobre?))) {
                    b.dizer_dica(i, false);
                }
            });
            LRESULT(0)
        }
        WM_TIMER if wp.0 == RELOGIO_DA_PREVIA => {
            let _ = KillTimer(h, RELOGIO_DA_PREVIA);
            BARRAS.with(|b| {
                let Ok(b) = b.try_borrow() else { return };
                if let Some(p) = b.iter().find(|b| b.hwnd == h).and_then(|b| b.previa_de(b.cursor.sobre?)) {
                    crate::barra_previa::mostrar(p);
                }
            });
            LRESULT(0)
        }
        TECLA_WINDOWS => {
            // O menu abre na tela em que a pessoa está; sem barra nela, na do console.
            let aqui = crate::monitors::of_window(GetForegroundWindow()).0 as isize;
            let tela = BARRAS.with(|b| {
                let b = b.try_borrow().ok()?;
                let vistas = || b.iter().filter(|b| b.passiva || b.focada);
                vistas().find(|b| b.tela == aqui).or_else(|| vistas().find(|b| b.principal)).or_else(|| vistas().next()).map(|b| b.tela)
            });
            if let (Some(t), Some(n)) = (tela, wp.0.checked_sub(101)) {
                let a = BARRAS.with(|b| {
                    let b = b.try_borrow().ok()?;
                    let b = b.iter().find(|b| b.tela == t)?;
                    let i = b.itens.iter().filter(|i| !i.botao() && i.jogo.is_none()).nth(n)?;
                    acao_de(i, b.frente, t)
                });
                if let Some(a) = a {
                    pedir_acao(a);
                }
                return LRESULT(0);
            }
            if let Some(t) = tela {
                pedir_acao(match wp.0 {
                    1 => Acao::Arquivos(t),
                    2 => Acao::Rapido(t),
                    _ => Acao::Iniciar(t),
                });
            }
            LRESULT(0)
        }
        CHEGOU_ICONE => {
            repintar_a(h, |_| ());
            crate::barra_previa::repintar();
            LRESULT(0)
        }
        // O tema, a transparência ou as animações do Windows mudaram.
        WM_SETTINGCHANGE => {
            repintar_a(h, |b| b.fechado = crate::barra_vidro::sem_transparencia());
            DefWindowProcW(h, m, wp, lp)
        }
        _ if m == aviso_de_shell() => {
            match wp.0 as u32 & 0xffff {
                f if f == HSHELL_REDRAW | HSHELL_HIGHBIT => {
                    CHAMANDO.with(|c| {
                        if let Ok(mut c) = c.try_borrow_mut() {
                            c.insert(lp.0 as usize);
                        }
                    });
                    crate::janelas_vivas::avisar();
                }
                // Um título novo, ou uma janela que nasceu ou morreu.
                HSHELL_REDRAW | HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED => crate::janelas_vivas::reler(),
                _ => {}
            }
            LRESULT(0)
        }
        _ if m == aviso_de_barra_nova() => {
            // O Explorer novo não sabe das faixas reservadas: a próxima volta pede de novo, já.
            BARRAS.with(|b| {
                if let Ok(mut b) = b.try_borrow_mut() {
                    for b in b.iter_mut() {
                        b.insistiu = 0;
                        if let Some(r) = &mut b.reservada {
                            r.1 = Instant::now().checked_sub(Duration::from_secs(60)).unwrap_or(r.1);
                        }
                    }
                }
            });
            crate::janelas_vivas::avisar();
            crate::janelas_vivas::reler();
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            BARRAS.with(|b| {
                if let Ok(mut b) = b.try_borrow_mut() {
                    if let Some(b) = b.iter_mut().find(|b| b.hwnd == h && b.vidro.is_none()) {
                        pintar(dc, b);
                    }
                }
            });
            let _ = EndPaint(h, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

pub fn cor(r: u8, g: u8, b: u8) -> COLORREF {
    let [r, g, b] = crate::matrix::da_janela([r, g, b]);
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

fn tinta(c: COLORREF) -> crate::smooth::cores::Color {
    crate::smooth::cores::rgb((c.0 & 0xff) << 16 | c.0 & 0xff00 | c.0 >> 16 & 0xff)
}

/// As cores do tema em uso, para o vidro.
pub fn cores_do_vidro(xbox: bool) -> Cores {
    use crate::smooth::cores::Color;
    let tom = |casa: COLORREF, console: COLORREF| tinta(if xbox { console } else { casa });
    let (cima, baixo) = (tom(cor(31, 28, 26), cor(32, 32, 32)), tom(cor(17, 15, 14), cor(18, 18, 18)));
    Cores {
        texto: tom(cor(246, 243, 238), cor(255, 255, 255)),
        fraco: Color::WHITE.alpha(0.5),
        acento: tom(cor(255, 160, 46), cor(90, 209, 104)),
        vidro: crate::smooth::vidro::Palette { dark: true, tint: (cima.alpha(0.36), baixo.alpha(0.54)), solid: cima, rim: Color::WHITE.alpha(0.55) },
    }
}

fn inicial(nome: &str) -> String {
    nome.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default()
}

/// Entre uma cor e outra: 0 é a primeira.
fn entre(a: COLORREF, b: COLORREF, t: f32) -> COLORREF {
    let canal = |d: u32| {
        let (a, b) = ((a.0 >> d & 0xff) as f32, (b.0 >> d & 0xff) as f32);
        ((a + (b - a) * t).round() as u32) << d
    };
    COLORREF(canal(0) | canal(8) | canal(16))
}

/// O lado do ícone com esta luz: cresce até um oitavo, sempre em pares, para continuar no meio.
fn lado_com_luz(lado: i32, luz: f32) -> i32 {
    lado + (lado as f32 * 0.125 * luz * (2. - luz) / 2.).round() as i32 * 2
}

pub unsafe fn caixa(dc: HDC, r: RECT, raio: i32, c: COLORREF) {
    let pincel = CreateSolidBrush(c);
    let antes = SelectObject(dc, pincel);
    let _ = RoundRect(dc, r.left, r.top, r.right + 1, r.bottom + 1, raio, raio);
    SelectObject(dc, antes);
    let _ = DeleteObject(pincel);
}

pub unsafe fn texto(dc: HDC, s: &str, mut r: RECT, c: COLORREF, formato: DRAW_TEXT_FORMAT) {
    if s.is_empty() || r.right <= r.left {
        return;
    }
    SetTextColor(dc, c);
    let mut largo: Vec<u16> = s.encode_utf16().collect();
    DrawTextW(dc, &mut largo, &mut r, formato | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
}

unsafe fn medir(dc: HDC, s: &str) -> i32 {
    if s.is_empty() {
        return 0;
    }
    let mut t = SIZE::default();
    let largo: Vec<u16> = s.encode_utf16().collect();
    let _ = GetTextExtentPoint32W(dc, &largo, &mut t);
    t.cx
}

/// O ícone neste lugar, do tamanho que houver. Diz se havia algum.
pub unsafe fn desenhar_icone(dc: HDC, chave: &str, x: i32, y: i32, lado: i32) -> bool {
    let Some(bitmap) = crate::barra_icones::pegar(chave, lado) else { return false };
    let fonte = CreateCompatibleDC(dc);
    let velho = SelectObject(fonte, bitmap);
    let mut info = BITMAP::default();
    GetObjectW(bitmap, std::mem::size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut _));
    let mistura = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
    let _ = GdiAlphaBlend(dc, x, y, lado, lado, fonte, 0, 0, info.bmWidth, info.bmHeight.abs(), mistura);
    SelectObject(fonte, velho);
    let _ = DeleteDC(fonte);
    true
}

unsafe fn pintar(dc: HDC, b: &mut Barra) {
    let (w, h) = (b.faixa.right - b.faixa.left, b.faixa.bottom - b.faixa.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let mem = CreateCompatibleDC(dc);
    let bmp = CreateCompatibleBitmap(dc, w, h);
    let antes = SelectObject(mem, bmp);
    // No tema Xbox: os cinzas neutros, o verde e os anéis finos do console.
    let xbox = crate::temas::no_xbox();
    let tom = |casa: COLORREF, console: COLORREF| if xbox { console } else { casa };
    let cor_do_fundo = tom(cor(18, 17, 16), cor(24, 24, 24));
    let fundo = CreateSolidBrush(cor_do_fundo);
    FillRect(mem, &RECT { left: 0, top: 0, right: w, bottom: h }, fundo);
    let _ = DeleteObject(fundo);
    let linha = CreateSolidBrush(tom(cor(52, 49, 46), cor(58, 58, 58)));
    FillRect(mem, &RECT { left: 0, top: 0, right: w, bottom: 1.max(h / 48) }, linha);
    let _ = DeleteObject(linha);
    SetBkMode(mem, TRANSPARENT);
    let caneta = SelectObject(mem, GetStockObject(NULL_PEN));
    let claro = tom(cor(246, 243, 238), cor(255, 255, 255));
    let laranja = tom(cor(255, 160, 46), cor(90, 209, 104));
    let raio = |lado: i32| if xbox { lado / 14 } else { lado / 4 };
    let lado_parado = lado_parado(h);

    /* ---- os ícones ---- */
    let pos = b.posicoes();
    for (i, item) in b.itens.iter().enumerate() {
        let (x, lado) = pos[i];
        let em_foco = b.focada && i == b.foco;
        let na_frente = item.janelas.iter().any(|(j, _)| *j == b.frente);
        let margem = (lado as f32 * 0.08) as i32;
        let quadro = RECT { left: x + margem, top: margem, right: x + lado - margem, bottom: h - margem };
        // O cursor em cima clareia o que houver: o fundo, o cinza do da frente ou o aviso.
        let luz = b.cursor.luz.get(i).copied().unwrap_or(0.);
        let aceso = |c: COLORREF| entre(c, tom(cor(84, 79, 73), cor(92, 92, 92)), luz * 0.75);
        let lado_icone = lado_com_luz(lado_parado, luz);
        if em_foco && xbox {
            crate::teclado_flutuante::foco_do_xbox(mem, quadro, raio(lado), (h / 28).max(2));
        } else if em_foco {
            caixa(mem, quadro, lado / 4, laranja);
        } else if item.chama {
            caixa(mem, quadro, raio(lado), aceso(tom(cor(92, 56, 12), cor(16, 74, 16))));
        } else if na_frente {
            caixa(mem, quadro, raio(lado), aceso(tom(cor(46, 43, 40), cor(52, 52, 52))));
        } else if luz > 0. {
            caixa(mem, quadro, raio(lado), aceso(cor_do_fundo));
        }
        let chave = item.chave_icone();
        let (ix, iy) = (x + (lado - lado_icone) / 2, (h - lado_icone) / 2 - h / 20);
        if item.iniciar {
            // A marca do Windows: quatro ladrilhos.
            let (vao, l) = ((lado_icone / 14).max(2), lado_icone * 3 / 7);
            for (dx, dy) in [(0, 0), (l + vao, 0), (0, l + vao), (l + vao, l + vao)] {
                caixa(mem, RECT { left: ix + dx, top: iy + dy, right: ix + dx + l, bottom: iy + dy + l }, l / 6, cor(71, 189, 251));
            }
        } else if !desenhar_icone(mem, &chave, ix, iy, lado_icone) {
            // Sem ícone (ou antes de ele chegar): a inicial do nome num quadrado.
            let r = RECT { left: ix, top: iy, right: ix + lado_icone, bottom: iy + lado_icone };
            caixa(mem, r, raio(lado_icone), tom(cor(70, 66, 62), cor(76, 76, 76)));
            SelectObject(mem, b.fonte);
            texto(mem, &inicial(&item.nome), r, claro, DT_CENTER);
        }
        // O traço de aberto: laranja (ou escuro, no foco) para o da frente.
        if !item.janelas.is_empty() {
            let largura = if na_frente || item.chama { lado / 3 } else { lado / 7 };
            let alto = (h / 16).max(2);
            let y = h - margem - alto - h / 24;
            let c = if em_foco && !xbox { cor(40, 20, 4) } else if na_frente || item.chama { laranja } else { tom(cor(160, 154, 146), cor(150, 150, 150)) };
            caixa(mem, RECT { left: x + (lado - largura) / 2, top: y, right: x + (lado + largura) / 2, bottom: y + alto }, alto, c);
        }
    }
    /* ---- o quick resume: a seta que volta, no canto do jogo ---- */
    SelectObject(mem, b.fonte_peq);
    for (i, _) in b.itens.iter().enumerate().filter(|(_, i)| i.jogo.as_ref().is_some_and(|j| j.guardado)) {
        let (x, lado) = pos[i];
        let d = (h as f32 * 0.36) as i32;
        let r = RECT { left: x + lado - d - h / 16, top: h / 16, right: x + lado - h / 16, bottom: h / 16 + d };
        caixa(mem, r, d, laranja);
        texto(mem, "\u{21BB}", r, cor(26, 18, 8), DT_CENTER);
    }
    /* ---- o número da tela, no canto de quem está em outra ---- */
    for (i, item) in b.itens.iter().enumerate().filter(|(_, i)| b.varias_telas && i.tela > 0) {
        let (x, lado) = pos[i];
        let d = (h as f32 * 0.36) as i32;
        let r = RECT { left: x + lado - d - h / 16, top: h / 16, right: x + lado - h / 16, bottom: h / 16 + d };
        caixa(mem, r, d, tom(cor(70, 66, 62), cor(76, 76, 76)));
        texto(mem, &item.tela.to_string(), r, claro, DT_CENTER);
    }
    let fim_icones = pos.last().map_or(w / 2, |p| p.0 + p.1);

    /* ---- à direita: os botões (em foco) e o relógio ---- */
    SelectObject(mem, b.fonte);
    let t = windows::Win32::System::SystemInformation::GetLocalTime();
    let hora = format!("{:02}:{:02}", t.wHour, t.wMinute);
    let mut x = w - h / 2 - medir(mem, &hora);
    texto(mem, &hora, RECT { left: x, top: 0, right: w, bottom: h }, claro, DT_LEFT);
    if b.focada {
        SelectObject(mem, b.fonte_peq);
        let bola = (h as f32 * 0.42) as i32;
        // Da direita para a esquerda; numa tela estreita, as últimas não cabem e saem.
        x -= h / 2;
        for (botao, c, rotulo) in b.dicas() {
            let lw = medir(mem, rotulo);
            if x - lw - bola - h / 3 < fim_icones + h / 3 {
                break;
            }
            x -= lw;
            texto(mem, rotulo, RECT { left: x, top: 0, right: x + lw + 2, bottom: h }, tom(cor(193, 187, 179), claro), DT_LEFT);
            x -= bola + h / 8;
            let r = RECT { left: x, top: (h - bola) / 2, right: x + bola, bottom: (h + bola) / 2 };
            if xbox {
                crate::teclado_flutuante::anel(mem, r, c, (h / 40).max(1));
            } else {
                let pincel = CreateSolidBrush(c);
                let velho = SelectObject(mem, pincel);
                let _ = Ellipse(mem, r.left, r.top, r.right, r.bottom);
                SelectObject(mem, velho);
                let _ = DeleteObject(pincel);
            }
            texto(mem, botao, r, tom(claro, c), DT_CENTER);
            x -= h / 3;
        }
    }

    SelectObject(mem, caneta);
    let _ = BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
    SelectObject(mem, antes);
    let _ = DeleteObject(bmp);
    let _ = DeleteDC(mem);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alternar::Janela;

    fn janela(h: usize, exe: &str, titulo: &str) -> Janela {
        Janela { hwnd: h, titulo: titulo.into(), icone: if exe.is_empty() { String::new() } else { format!("app-icone:{exe}") }, slot: -1, ..Default::default() }
    }
    fn fixo(lnk: &str, exe: &str, nome: &str) -> Fixado {
        Fixado { atalho: lnk.into(), exe: exe.into(), nome: nome.into(), aumid: String::new() }
    }

    /// Uma janela do tamanho da tela, mas escondida, não tira a barra da área de trabalho.
    #[test]
    fn janela_escondida_nao_cobre_a_tela() {
        unsafe {
            let t = crate::encaixe::telas()[0].tudo;
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), windows::core::w!("STATIC"), windows::core::w!(""), WS_POPUP, t.left, t.top, t.right - t.left, t.bottom - t.top, None, None, None, None).unwrap();
            let cobre = cobre_a_tela(h, t);
            let _ = DestroyWindow(h);
            assert!(!cobre);
        }
    }

    #[test]
    fn janelas_vao_para_o_fixado_do_mesmo_programa() {
        let fixados = vec![fixo("firefox.lnk", r"c:\ff\firefox.exe", "Firefox"), fixo("ex.lnk", r"c:\windows\explorer.exe", "Explorador")];
        let janelas = [janela(1, r"c:\ff\firefox.exe", "Gmail"), janela(2, r"c:\d\discord.exe", "Discord"), janela(3, r"c:\ff\firefox.exe", "YouTube"), janela(4, "", "Sem exe")];
        let itens = juntar(&fixados, &janelas);
        assert_eq!(itens.len(), 4);
        assert_eq!(itens[0].janelas, vec![(1, "Gmail".into()), (3, "YouTube".into())]);
        assert!(itens[1].janelas.is_empty(), "fixado fechado continua na barra");
        assert_eq!(itens[2].nome, "Discord");
        assert_eq!(itens[3].janelas[0].0, 4, "janela sem executável conhecido não se junta a nada");
    }

    #[test]
    fn o_app_da_loja_se_junta_pelo_nome() {
        let loja = |h: usize, exe: &str, aumid: &str| Janela { aumid: aumid.into(), ..janela(h, exe, "J") };
        let fixados = [Fixado { aumid: "Fab.Calc_1!App".into(), ..fixo("calc.lnk", "", "Calculadora") }];
        // O mesmo executável por baixo, dois apps.
        let host = r"c:\windows\system32\wwahost.exe";
        let itens = juntar(&fixados, &[loja(1, r"c:\program files\windowsapps\calc\calc.exe", "Fab.Calc_1!App"), loja(2, host, "Um_1!App"), loja(3, host, "Dois_1!App"), loja(4, host, "Um_1!App")]);
        assert_eq!(itens.iter().map(|i| i.janelas.len()).collect::<Vec<_>>(), [1, 2, 1]);
        assert_eq!(itens[0].chave_icone(), "calc.lnk");
        assert_eq!(juntar(&[], &[loja(1, r"c:\program files\windowsapps\calc\calc.exe", "Fab.Calc_1!App")])[0].chave_icone(), r"shell:AppsFolder\Fab.Calc_1!App");
        // O programa comum que diz um nome continua junto pelo executável.
        let itens = juntar(&[fixo("ff.lnk", "ff.exe", "F")], &[loja(1, "ff.exe", "308046B0"), loja(2, "ff.exe", "")]);
        assert_eq!((itens.len(), itens[0].janelas.len()), (1, 2));
        assert_eq!(juntar(&[], &[janela(77, "", "Sem dono")])[0].chave_icone(), "janela:77");
    }

    #[test]
    fn o_das_telas_abre_o_painel_e_segue_sendo_ele() {
        let t = Item::botao_telas();
        assert_eq!(acao_de(&t, 0, 7), Some(Acao::Telas(7)));
        assert_eq!(acao_do_mouse(&t, 0, 7, WM_LBUTTONUP), Some(Acao::Telas(7)));
        assert_eq!(acao_do_mouse(&t, 0, 7, WM_MBUTTONUP), None);
        assert_eq!(mesmo_item(&t, &[Item::botao_iniciar(), Item::default(), Item::botao_telas()]), Some(2));
        let a = Item::botao_arquivos();
        assert_eq!(acao_de(&a, 0, 7), Some(Acao::Arquivos(7)));
        assert_eq!(mesmo_item(&a, &[Item::botao_telas(), Item::botao_arquivos()]), Some(1));
        assert_eq!(primeiro_app(&[Item::botao_iniciar(), Item::botao_telas()]), 0, "sem app, o foco começa no Iniciar");
    }

    #[test]
    fn a_hora_abre_os_avisos_ou_o_calendario() {
        assert_eq!([acao_da_hora(7, false, false), acao_da_hora(7, false, true)], [Some(Acao::Calendario(7)), None]);
        assert_eq!([acao_da_hora(7, true, false), acao_da_hora(7, true, true)], [Some(Acao::Avisos(7)), Some(Acao::Calendario(7))]);
    }

    #[test]
    fn o_do_painel_rapido_tambem() {
        let t = Item::botao_rapido();
        assert_eq!(acao_de(&t, 0, 7), Some(Acao::Rapido(7)));
        assert_eq!(acao_do_mouse(&t, 0, 7, WM_LBUTTONUP), Some(Acao::Rapido(7)));
        assert_eq!(acao_do_mouse(&t, 0, 7, WM_MBUTTONUP), None);
        assert_eq!(mesmo_item(&t, &[Item::botao_iniciar(), Item::botao_telas(), Item::botao_rapido()]), Some(2));
    }

    #[test]
    fn o_clique_na_barra_do_outro_monitor_nao_tira_o_controle_da_tv() {
        use std::sync::atomic::Ordering::Release;
        PELO_CONTROLE.set(false);
        FORA.store(false, Release);
        assert!(sai_do_matrix(None, 1) && sai_do_matrix(Some(2), 1), "no modo livre é como sempre");
        FORA.store(true, Release);
        let (app, outra, console) = (sai_do_matrix(None, 1), sai_do_matrix(Some(2), 1), sai_do_matrix(Some(1), 1));
        PELO_CONTROLE.set(true);
        let controle = sai_do_matrix(Some(2), 1);
        PELO_CONTROLE.set(false);
        FORA.store(false, Release);
        assert_eq!((app, outra, console, controle), (false, false, true, true));
    }

    #[test]
    fn o_das_tarefas_tambem() {
        let t = Item::botao_tarefas();
        assert_eq!(acao_de(&t, 0, 7), Some(Acao::Tarefas(7)));
        assert_eq!(acao_do_mouse(&t, 0, 7, WM_LBUTTONUP), Some(Acao::Tarefas(7)));
        assert_eq!(acao_do_mouse(&t, 0, 7, WM_MBUTTONUP), None);
        assert_eq!(mesmo_item(&t, &[Item::botao_iniciar(), Item::botao_telas(), Item::botao_tarefas()]), Some(2));
    }

    #[test]
    fn o_iniciar_nao_e_um_programa() {
        let i = Item::botao_iniciar();
        assert_eq!(acao_de(&i, 0, 7), Some(Acao::Iniciar(7)));
        assert_eq!([WM_LBUTTONUP, WM_RBUTTONUP, WM_MBUTTONUP].map(|b| acao_do_mouse(&i, 0, 7, b)), [Some(Acao::Iniciar(7)), Some(Acao::MenuDoIniciar), None]);
        assert_eq!(janela_a_arrumar(&i, 5), None);
    }

    #[test]
    fn os_jogos_ficam_ao_lado_e_uma_vez_so() {
        let j = |alvo: &str, janela: usize, guardado: bool| Jogo { alvo: alvo.into(), nome: alvo.to_uppercase(), capa: format!("{alvo}.jpg"), janela, guardado };
        let alvos = |v: &[Jogo]| v.iter().map(|j| j.alvo.clone()).collect::<Vec<_>>();
        let recentes = || ["b", "a", "c", "d", "e"].into_iter().map(|a| j(a, 0, false));
        assert_eq!(alvos(&escolher_jogos(None, vec![], recentes())), ["b", "a", "c"]);
        let v = escolher_jogos(Some(j("a", 9, false)), vec![j("B", 0, true)], recentes());
        assert_eq!(alvos(&v), ["a", "B", "c"], "o guardado vence o recente");
        let muitos = (0..9).map(|n| j(&format!("g{n}"), 0, true)).collect();
        assert_eq!(escolher_jogos(None, muitos, recentes()).len(), JOGOS);
        // O aberto traz a janela; o guardado volta; o resto abre.
        let w = janela(9, r"c:\a\a.exe", "A - DX12");
        let itens: Vec<Item> = v.into_iter().map(|g| { let w = (g.janela == 9).then_some(&w); Item::do_jogo(g, w) }).chain([Item::botao_iniciar(), Item::default()]).collect();
        assert_eq!(acao_de(&itens[0], 1, 7), Some(Acao::Trazer(9)));
        assert_eq!((acao_de(&itens[1], 1, 7), itens[1].nome.as_str()), (Some(Acao::Jogar("B".into())), "B · Quick resume"));
        assert_eq!(acao_de(&itens[2], 1, 7), Some(Acao::Jogar("c".into())));
        assert_eq!((quantos_jogos(&itens), primeiro_app(&itens), itens[1].chave_icone()), (3, 4, "capa:B.jpg".into()));
        assert_eq!((mesmo_item(&itens[1], &itens[1..]), mesmo_item(&itens[3], &itens)), (Some(0), Some(3)), "o foco segue o jogo e o Iniciar");
        // Sem capa, o ícone do executável.
        assert_eq!(Item::do_jogo(Jogo { janela: 9, ..Default::default() }, Some(&w)).chave_icone(), r"c:\a\a.exe");
    }

    #[test]
    fn o_uso_sai_da_diferenca_entre_duas_leituras() {
        let g = 1u64 << 30;
        let mut m = Medidor::default();
        assert!(!m.anotar((100, 1000), (8 * g, 32 * g)) && m.uso().is_none(), "uma leitura só não diz nada");
        assert!(m.anotar((175, 1100), (8 * g + g / 2, 32 * g)));
        let u = m.uso().unwrap();
        assert_eq!((u.processador.len(), u.processador[LEITURAS - 1], u.usada.as_str(), u.total.as_str()), (LEITURAS, 0.25, "8,5 GB", "32,0 GB"));
        assert!(!m.anotar((175, 1100), (0, 0)), "o relógio não andou");
        for i in 0..100 {
            m.anotar((175, 1200 + i), (g, 32 * g));
        }
        assert_eq!(m.uso().unwrap().processador, vec![1.; LEITURAS]);
        // De verdade: a segunda leitura já traz o número, e antes da hora não lê.
        let (mut m, t) = (Medidor::default(), Instant::now());
        assert!(!m.ler(t) && !m.ler(t + Duration::from_millis(100)));
        std::thread::sleep(Duration::from_millis(60));
        assert!(m.ler(t + Duration::from_millis(250)) && !m.ler(t + Duration::from_millis(2000)));
        assert!(m.uso().is_some_and(|u| u.memoria > 0. && u.memoria < 1.));
    }

    #[test]
    fn ninguem_troca_de_lugar_ao_ser_usado() {
        let fixados = [fixo("f.lnk", "f.exe", "F")];
        let refazer = |antes: &[Item], js: &[Janela]| { let mut v = juntar(&fixados, js); assentar(&mut v, antes); v };
        let (a, a2, b, c) = (janela(1, "a.exe", "A"), janela(4, "a.exe", "A2"), janela(2, "b.exe", "B"), janela(3, "c.exe", "C"));
        let nomes = |v: &[Item]| v.iter().map(|i| i.exe.clone()).collect::<Vec<_>>();
        let um = refazer(&[], &[a.clone(), b.clone()]);
        // O B foi usado, e o C nasceu na frente de todos.
        let dois = refazer(&um, &[c.clone(), b.clone(), a.clone()]);
        assert_eq!(nomes(&dois), ["f.exe", "a.exe", "b.exe", "c.exe"]);
        // Outra janela do A, agora a mais recente: a ordem delas fica, e é ela que o clique traz.
        let tres = refazer(&dois, &[a2.clone(), c.clone(), b.clone(), a.clone()]);
        assert_eq!(nomes(&tres), nomes(&dois));
        assert_eq!(tres[1].janelas.iter().map(|j| j.0).collect::<Vec<_>>(), [1, 4]);
        assert_eq!(acao_de(&tres[1], 2, 7), Some(Acao::Trazer(4)));
        // Três janelas: o clique passa por todas, e não só pelas duas últimas.
        let a3 = janela(5, "a.exe", "A3");
        let mut v = refazer(&tres, &[a3.clone(), a2.clone(), a.clone()]);
        let mut vistas = vec![5];
        for _ in 0..2 {
            let Some(Acao::Trazer(h)) = acao_de(&v[1], *vistas.last().unwrap(), 7) else { panic!() };
            vistas.push(h);
            let mut js = vec![a.clone(), a2.clone(), a3.clone()];
            js.sort_by_key(|j| j.hwnd != h);
            v = refazer(&v, &js);
        }
        vistas.sort();
        assert_eq!(vistas, [1, 4, 5]);
        // O B fechou: os outros não se mexem.
        assert_eq!(nomes(&refazer(&tres, &[c, a2, a])), ["f.exe", "a.exe", "c.exe"]);
    }

    #[test]
    fn cima_e_baixo_escolhem_a_janela_que_o_a_traz() {
        let i = Item { janelas: vec![(10, "a".into()), (11, "b".into()), (12, "c".into())], ..Item::default() };
        assert_eq!(vizinha_na_previa(&i, Some(10), true), Some(11));
        assert_eq!(vizinha_na_previa(&i, Some(10), false), Some(12));
        assert_eq!(vizinha_na_previa(&i, Some(12), true), Some(10));
        assert_eq!(vizinha_na_previa(&Item::default(), None, true), None);
        let mut b = Barra { itens: vec![i], anterior: HWND(10 as *mut _), ..Barra::nova(HWND::default(), 0, None) };
        assert_eq!(b.alvo_do_foco(), Some(11), "o da frente já está à vista: a próxima");
        b.escolha = Some(12);
        assert_eq!(b.alvo_do_foco(), Some(12));
        b.escolha = Some(99);
        assert_eq!(b.alvo_do_foco(), Some(11), "a escolhida fechou");
    }

    #[test]
    fn o_a_traz_abre_ou_passa_para_a_proxima_janela() {
        let fechado = Item { nome: "Firefox".into(), exe: "ff.exe".into(), atalho: Some("ff.lnk".into()), janelas: vec![], ..Default::default() };
        assert_eq!(acao_de(&fechado, 0, 7), Some(Acao::Abrir { atalho: "ff.lnk".into(), exe: "ff.exe".into(), tela: 7 }));
        let duas = Item { janelas: vec![(10, "a".into()), (11, "b".into())], ..fechado.clone() };
        assert_eq!(acao_de(&duas, 99, 7), Some(Acao::Trazer(10)), "de fora, a mais recente");
        assert_eq!(acao_de(&duas, 10, 7), Some(Acao::Trazer(11)), "já na frente, a próxima");
        assert_eq!(acao_de(&duas, 11, 7), Some(Acao::Trazer(10)), "e dá a volta");
        let uma = Item { janelas: vec![(10, "a".into())], ..fechado };
        assert_eq!(acao_de(&uma, 10, 7), Some(Acao::Trazer(10)));
        assert_eq!(acao_de(&Item::default(), 0, 7), None);
    }

    #[test]
    fn o_mouse_minimiza_o_da_frente_e_o_do_meio_fecha() {
        let uma = Item { exe: "a.exe".into(), janelas: vec![(10, "a".into())], ..Item::default() };
        assert_eq!(acao_do_mouse(&uma, 10, 7, WM_LBUTTONUP), Some(Acao::Minimizar(10)));
        assert_eq!(acao_do_mouse(&uma, 99, 7, WM_LBUTTONUP), Some(Acao::Trazer(10)));
        assert_eq!(acao_do_mouse(&uma, 99, 7, WM_MBUTTONUP), Some(Acao::Fechar(10)));
        assert_eq!(acao_do_mouse(&Item::default(), 99, 7, WM_MBUTTONUP), None);
    }

    #[test]
    fn o_segundo_x_mata_mas_o_toque_duplo_nao() {
        let t = Instant::now();
        assert_eq!(fechar_ou_forcar(5, t), Acao::Fechar(5));
        assert_eq!(fechar_ou_forcar(5, t + Duration::from_millis(200)), Acao::Fechar(5), "sem querer");
        assert_eq!(fechar_ou_forcar(6, t + Duration::from_secs(2)), Acao::Fechar(6), "outra janela");
        assert_eq!(fechar_ou_forcar(6, t + Duration::from_secs(4)), Acao::Forcar(6));
        assert_eq!(fechar_ou_forcar(6, t + Duration::from_secs(6)), Acao::Fechar(6), "recomeça");
        assert_eq!(fechar_ou_forcar(6, t + Duration::from_secs(60)), Acao::Fechar(6), "passou tempo demais");
    }

    #[test]
    fn so_a_janela_que_nasce_e_assumida() {
        assert!(novas([1, 2].into_iter()).is_empty(), "as de antes são da pessoa");
        assert_eq!(novas([1, 2, 3].into_iter()), [3]);
        assert!(novas([2].into_iter()).is_empty());
        assert!(novas([1, 2, 3].into_iter()).is_empty(), "a que sumiu e voltou não é nova");
    }

    #[test]
    fn fixados_na_ordem_do_registro() {
        let mut v: Vec<PathBuf> = ["Edge.lnk", "Câmera.lnk", "Microsoft Edge.lnk", "Novo.lnk"].map(PathBuf::from).into();
        let mut bloco = br"lixo\taskbar\MICROSOFT EDGE.lnk".to_vec();
        bloco.extend(r"\taskbar\Câmera.lnk".encode_utf16().flat_map(u16::to_le_bytes));
        bloco.extend(br"x\Edge.lnk");
        ordenar_fixados(&mut v, &bloco);
        assert_eq!(v, ["Microsoft Edge.lnk", "Câmera.lnk", "Edge.lnk", "Novo.lnk"].map(PathBuf::from));
        ordenar_fixados(&mut v, &[]);
        assert_eq!(v[3], PathBuf::from("Novo.lnk"), "sem o registro, a ordem fica");
    }

    /// A barra de verdade com janelas de verdade de outros processos, numa área de trabalho
    /// separada, que ninguém vê (`scripts/area-separada.py` a abre): do aviso do Windows à barra
    /// refeita, e do clique ao pedido.
    #[test]
    #[ignore = "só na área de trabalho separada"]
    fn a_barra_acompanha_as_janelas() {
        use crate::teste_duas_telas::Filho;
        assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
        fn resumo(nome: &str, mut t: Vec<f64>) {
            t.sort_by(f64::total_cmp);
            eprintln!("{nome:<44} mediana {:>8.3} ms | p99 {:>8.3} | pior {:>8.3}", t[t.len() / 2], t[t.len() * 99 / 100], t[t.len() - 1]);
        }
        let bombear = || unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() { DispatchMessageW(&m); }
        };
        let itens = || BARRAS.with(|b| b.borrow()[0].itens.iter().map(|i| i.janelas.iter().map(|j| j.0).collect::<Vec<_>>()).filter(|v| !v.is_empty()).collect::<Vec<_>>());
        unsafe {
            let tela = MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY);
            let filhos: Vec<Filho> = (0..3).map(|i| Filho::nascer(&format!("ajudante da barra {i}"))).collect();
            let dela = |i: usize| filhos[i].1 .0 as usize;
            let t = Instant::now();
            atualizar(tela, true, false);
            eprintln!("a barra nasce em {:.2} ms", t.elapsed().as_secs_f64() * 1e3);
            // Os três são o mesmo programa: um ícone só.
            assert_eq!(itens().iter().map(Vec::len).collect::<Vec<_>>(), [3]);

            /* ---- do aviso à barra refeita ---- */
            let mut avisos = Vec::new();
            for vez in 0..200 {
                let some = vez % 2 == 0;
                let h = filhos[1].1;
                let _ = ShowWindowAsync(h, if some { SW_HIDE } else { SW_SHOWNOACTIVATE });
                while IsWindowVisible(h).as_bool() == some { std::hint::spin_loop(); }
                let t = Instant::now();
                loop {
                    bombear();
                    if mudou() { atualizar(tela, true, false); }
                    if itens().iter().flatten().any(|j| *j == dela(1)) != some { break; }
                    assert!(t.elapsed() < Duration::from_secs(3), "a barra não viu a janela");
                    std::thread::yield_now();
                }
                avisos.push(t.elapsed().as_secs_f64() * 1e3);
            }
            resumo("a janela some ou aparece -> barra refeita", avisos);

            /* ---- sem novidade ---- */
            resumo("a volta da barra, sem novidade", (0..400).map(|_| { let t = Instant::now(); atualizar(tela, true, false); t.elapsed().as_secs_f64() * 1e3 }).collect());

            /* ---- o clique ---- */
            let (h, r, x) = BARRAS.with(|b| {
                let b = b.borrow();
                let b = &b[0];
                let i = b.itens.iter().position(|i| !i.janelas.is_empty()).unwrap();
                let (x, lado) = b.posicoes()[i];
                (b.hwnd, b.faixa, x + lado / 2)
            });
            assert!(IsWindowVisible(h).as_bool() && r.right > r.left);
            let ponto = LPARAM((x | (r.bottom - r.top) / 2 << 16) as isize);
            let mut cliques_ms = Vec::new();
            for _ in 0..200 {
                let t = Instant::now();
                let _ = PostMessageW(h, WM_LBUTTONUP, WPARAM(0), ponto);
                bombear();
                let v = cliques();
                cliques_ms.push(t.elapsed().as_secs_f64() * 1e3);
                assert!(matches!(v[..], [Acao::Trazer(_)]), "{v:?}");
            }
            resumo("o clique no ícone -> o pedido na mão do laço", cliques_ms);

            /* ---- a prévia ---- */
            let mut abrir = Vec::new();
            for _ in 0..50 {
                // Sem atender a fila no meio: o cursor de verdade não está ali, e o Windows avisa que saiu.
                SendMessageW(h, WM_MOUSEMOVE, WPARAM(0), ponto);
                let t = Instant::now();
                SendMessageW(h, WM_TIMER, WPARAM(RELOGIO_DA_PREVIA), LPARAM(0));
                abrir.push(t.elapsed().as_secs_f64() * 1e3);
                assert!(crate::barra_previa::da_barra(h.0 as usize), "a prévia abre");
                SendMessageW(h, SAIU_O_CURSOR, WPARAM(0), LPARAM(0));
                crate::barra_previa::fechar();
            }
            resumo("abrir a prévia com três janelas", abrir);

            /* ---- a que fecha sai da prévia aberta e da barra ---- */
            SendMessageW(h, WM_MOUSEMOVE, WPARAM(0), ponto);
            SendMessageW(h, WM_TIMER, WPARAM(RELOGIO_DA_PREVIA), LPARAM(0));
            crate::alternar::fechar(dela(2));
            let ate = Instant::now() + Duration::from_secs(3);
            while itens().iter().flatten().any(|j| *j == dela(2)) && Instant::now() < ate { bombear(); SendMessageW(h, WM_MOUSEMOVE, WPARAM(0), ponto); if mudou() { atualizar(tela, true, false); } std::thread::sleep(Duration::from_millis(1)); }
            assert_eq!(itens().iter().map(Vec::len).collect::<Vec<_>>(), [2]);
            assert!(crate::barra_previa::da_barra(h.0 as usize));

            // Sem a barra: nada fica ligado, e nada à vista.
            atualizar(tela, false, false);
            assert!(!IsWindowVisible(h).as_bool() && !crate::barra_previa::aberta());
            destruir();
        }
    }

    /// Quanto custa refazer a barra, com as janelas de verdade desta máquina. Só lê.
    /// `-- --ignored custo_da_barra --nocapture`.
    #[test]
    #[ignore = "mede, não confere"]
    fn custo_da_barra() {
        fn medir(nome: &str, n: usize, mut f: impl FnMut()) {
            let mut t: Vec<f64> = (0..n).map(|_| { let i = Instant::now(); f(); i.elapsed().as_secs_f64() * 1e6 }).collect();
            let primeira = t[0];
            t.sort_by(f64::total_cmp);
            eprintln!("{nome:<34} primeira {primeira:>9.1} us | mediana {:>8.1} | p99 {:>8.1}", t[n / 2], t[(n * 99 / 100).min(n - 1)]);
        }
        unsafe {
            eprintln!("janelas na lista: {}", crate::alternar::listar(HWND::default()).len());
            medir("listar as janelas (troca)", 400, || { std::hint::black_box(crate::alternar::listar(HWND::default())); });
            eprintln!("janelas na barra: {}", crate::alternar::listar_barra().len());
            medir("listar as janelas (barra)", 400, || { std::hint::black_box(crate::alternar::listar_barra()); });
            crate::janelas_vivas::ligar(crate::janelas_vivas::Dono::Barra, true);
            medir("o retrato pronto", 400, || { std::hint::black_box(crate::janelas_vivas::retrato()); });
            medir("a volta do laço, sem novidade", 400, || {
                let (r, t) = (crate::janelas_vivas::retrato(), crate::encaixe::telas());
                std::hint::black_box((juntar(&r.fixados, &r.janelas), crate::barra_tarefas::tem_barra(t[0].monitor()), crate::barra_tarefas::barras()));
            });
            crate::janelas_vivas::ligar(crate::janelas_vivas::Dono::Barra, false);
            medir("telas", 400, || { std::hint::black_box(crate::encaixe::telas()); });
            medir("barras do Windows", 400, || { std::hint::black_box(crate::barra_tarefas::barras()); });
            medir("reler os fixados", 20, || { std::hint::black_box(ler_fixados()); });
            let itens = juntar(&ler_fixados(), &crate::alternar::listar(HWND::default()));
            let mut custo: Vec<f64> = Vec::new();
            for i in &itens {
                let t = Instant::now();
                if let Some(b) = crate::barra_icones::do_shell(&i.chave_icone(), 30) { let _ = DeleteObject(b); }
                custo.push(t.elapsed().as_secs_f64() * 1e3);
            }
            eprintln!("icones ({}): soma {:.1} ms, o pior {:.1} ms", itens.len(), custo.iter().sum::<f64>(), custo.iter().cloned().fold(0., f64::max));
        }
    }

    /// A ordem desta máquina. `-- --ignored fixados_daqui --nocapture`.
    #[test]
    #[ignore]
    fn fixados_daqui() {
        eprintln!("{:?}", ler_fixados().into_iter().map(|f| (f.nome, f.exe, f.aumid)).collect::<Vec<_>>());
    }

    #[test]
    fn o_numero_da_tela_so_em_quem_esta_toda_em_outra() {
        let janelas = [janela(1, "a.exe", "A"), janela(2, "a.exe", "A2"), janela(3, "b.exe", "B")];
        let mut itens = juntar(&[fixo("c.lnk", "c.exe", "C")], &janelas);
        marcar_telas(&mut itens, 1, &HashMap::from([(1, 2), (2, 1), (3, 2)]));
        assert_eq!(itens.iter().map(|i| i.tela).collect::<Vec<_>>(), [0, 0, 2], "fixado fechado, uma aqui e outra lá, só lá");
    }

    #[test]
    fn o_foco_segue_o_programa_quando_a_lista_muda() {
        let antes = juntar(&[], &[janela(1, "a.exe", "A"), janela(2, "b.exe", "B")]);
        let depois = juntar(&[], &[janela(9, "n.exe", "Novo"), janela(1, "a.exe", "A"), janela(2, "b.exe", "B outro título")]);
        assert_eq!(mesmo_item(&antes[1], &depois), Some(2));
        assert_eq!(mesmo_item(&antes[1], &depois[..2]), None);
    }

    #[test]
    fn a_faixa_passa_da_do_windows_e_nao_cresce_sozinha() {
        let tudo = RECT { left: 2560, top: 0, right: 4480, bottom: 1080 };
        let t = |pe: i32| crate::encaixe::Tela { alca: 1, tudo, livre: RECT { bottom: pe, ..tudo } };
        let rodape = Some(RECT { top: 1032, ..tudo });
        // A do Windows ali: um quarto mais alta, e só a sobra (1020 a 1032) é reservada.
        assert_eq!((do_windows(&t(1032), rodape, None), faixa(&t(1032), 48).top), (48, 1020));
        let sobra = Some(RECT { top: 1020, bottom: 1032, ..tudo });
        assert_eq!(do_windows(&t(1020), rodape, sobra), 48, "a nossa sobra não conta como do Windows");
        // Sem barra do Windows, ou com ela se ocultando: a faixa é toda nossa, e fica como está.
        for r in [None, Some(RECT { top: 1078, ..tudo }), rodape] {
            assert_eq!(do_windows(&t(1080), r, None), 0);
            let nossa = faixa(&t(1080), 0);
            assert_eq!(nossa.top, 1020, "a mesma altura de quando ela está ali");
            assert_eq!(do_windows(&t(1020), r, Some(nossa)), 0, "depois de reservada não muda");
        }
        // Em pé, no lado da tela, ela não é rodapé.
        assert_eq!(do_windows(&t(1080), Some(RECT { right: 2610, ..tudo }), None), 0);
    }

    #[test]
    fn o_icone_acende_com_o_cursor_e_apaga_sem_ele() {
        let mut c = Cursor::default();
        c.refazer(3, None);
        assert!(!c.passo(1.), "sem cursor, nada anda");
        c.sobre = Some(1);
        assert!(c.passo(ACENDER / 2.));
        assert!((c.luz[1] - 0.5).abs() < 1e-3 && c.luz[0] == 0.);
        c.sobre = Some(2);
        assert!(!c.passo(ACENDER), "um apaga enquanto o outro acende");
        assert_eq!(c.luz, [0., 0., 1.]);
        c.apertado = true;
        assert!(!c.passo(1.));
        assert_eq!(c.luz[2], 0.4, "apertado, afunda");
        c.refazer(2, Some(2));
        assert_eq!((c.sobre, c.luz.as_slice()), (None, &[0., 0.][..]), "o ícone saiu da lista");
        // Cresce no meio, e cabe no quadrado dele.
        for lado in [24, 29, 30, 59, 60] {
            assert_eq!(lado_com_luz(lado, 0.), lado);
            for l in [0.1, 0.5, 1.] {
                let maior = lado_com_luz(lado, l);
                assert!((maior - lado) % 2 == 0 && maior >= lado && maior as f32 <= lado as f32 * 1.3);
            }
        }
    }

    #[test]
    fn o_controle_da_a_volta_pelo_cartao() {
        let anda = |cartao, direita| { let (mut f, mut v) = (0, vec![]); for _ in 0..4 { f = vizinho(f, 3, cartao, &[], direita); v.push(f); } v };
        assert_eq!((vizinho(2, 3, true, &[PRIMEIRO, RELOGIO], true), vizinho(PRIMEIRO, 3, true, &[PRIMEIRO, RELOGIO], true), vizinho(RELOGIO, 3, true, &[PRIMEIRO, RELOGIO], true), vizinho(0, 3, false, &[PRIMEIRO], false)), (PRIMEIRO, RELOGIO, CARTAO, PRIMEIRO));
        assert_eq!(anda(false, true), [1, 2, 0, 1]);
        assert_eq!(anda(false, false), [2, 1, 0, 2]);
        assert_eq!(anda(true, true), [1, 2, CARTAO, 0]);
        assert_eq!(anda(true, false), [CARTAO, 2, 1, 0]);
        // E pelo relógio, na outra ponta.
        let anda = |direita| { let (mut f, mut v) = (1, vec![]); for _ in 0..5 { f = vizinho(f, 3, true, &[RELOGIO], direita); v.push(f); } v };
        assert_eq!(anda(true), [2, RELOGIO, CARTAO, 0, 1]);
        assert_eq!([vizinho(CARTAO, 3, true, &[RELOGIO], false), vizinho(RELOGIO, 3, true, &[RELOGIO], false), vizinho(0, 3, false, &[RELOGIO], false), vizinho(RELOGIO, 3, false, &[RELOGIO], true)], [RELOGIO, 2, RELOGIO, 0]);
    }

    #[test]
    fn o_icone_do_matrix_volta_para_ele() {
        let fixo = |exe: &str| Item { nome: "Matrix".into(), exe: exe.into(), atalho: Some("Tungsten.lnk".into()), ..Default::default() };
        for exe in [r"c:\program files\vitrine\vitrine_shell.exe", r"c:\program files\vitrine\vitrine.exe"] {
            assert_eq!(acao_de(&fixo(exe), 0, 7), Some(Acao::Painel));
            assert_eq!(acao_do_mouse(&fixo(exe), 0, 7, WM_LBUTTONUP), Some(Acao::Painel));
        }
        assert!(matches!(acao_de(&fixo(r"c:\outro\minha_vitrine.exe"), 0, 7), Some(Acao::Abrir { .. })));
    }

    /// As mensagens do cursor na janela de verdade (escondida: nada aparece na tela).
    #[test]
    fn a_janela_ouve_o_cursor() {
        unsafe {
            let (h, vidro) = criar().expect("janela");
            assert!(vidro.is_some(), "o compositor do Windows");
            let itens = juntar(&[], &[janela(1, "a.exe", "A"), janela(2, "b.exe", "B")]);
            BARRAS.with(|b| b.borrow_mut().push(Barra { itens, principal: true, faixa: RECT { left: 0, top: 0, right: 800, bottom: 40 }, ..Barra::nova(h, 0, vidro) }));
            let luz = || BARRAS.with(|b| b.borrow()[0].cursor.luz.clone());
            let mandar = |m: u32, w: usize, x: isize| SendMessageW(h, m, WPARAM(w), LPARAM(x));
            mandar(WM_MOUSEMOVE, 0, 370);
            assert_eq!(luz(), [1., 0.]);
            mandar(WM_MOUSEMOVE, 0, 410);
            assert_eq!(luz(), [0., 1.]);
            mandar(WM_LBUTTONDOWN, 1, 410);
            assert_eq!(luz(), [0., 0.4]);
            mandar(WM_LBUTTONUP, 0, 410);
            assert_eq!(luz(), [0., 1.]);
            assert_eq!(cliques(), [Acao::Trazer(2)], "o clique continua valendo");
            assert!(cliques().is_empty(), "uma vez só");
            mandar(WM_MOUSEMOVE, 0, 20);
            assert_eq!(luz(), [0., 0.], "fora dos ícones");
            mandar(WM_MOUSEMOVE, 0, 370);
            mandar(SAIU_O_CURSOR, 0, 0);
            assert_eq!(luz(), [0., 0.]);

            /* ---- o cartão do perfil ---- */
            mandar(WM_LBUTTONUP, 0, 20);
            assert!(cliques().is_empty(), "sem conta do Xbox não há cartão");
            perfil(Some(Perfil { nome: "Alguém".into(), pontos: "12.345".into(), foto: String::new() }));
            repintar_a(h, |_| ());
            let sobre = || BARRAS.with(|b| b.borrow()[0].cursor.sobre);
            mandar(WM_MOUSEMOVE, 0, 20);
            assert_eq!((sobre(), luz()), (Some(CARTAO), vec![0., 0.]));
            mandar(WM_LBUTTONDOWN, 1, 20);
            mandar(WM_LBUTTONUP, 0, 20);
            assert_eq!(cliques(), [Acao::Perfil]);
            mandar(WM_RBUTTONUP, 0, 20);
            assert!(cliques().is_empty());
            mandar(WM_MOUSEMOVE, 0, 370);
            assert_eq!((sobre(), luz()), (Some(0), vec![1., 0.]), "os ícones continuam no lugar");
            // O controle chega nele à esquerda do primeiro ícone; a conta sai, e o foco não se perde.
            BARRAS.with(|b| { let b = &mut b.borrow_mut()[0]; (b.focada, b.foco) = (true, 0); });
            use crate::input::{Direction, Kind};
            assert_eq!(entrada(Kind::Move(Direction::Left)), None);
            assert_eq!(entrada(Kind::Accept), Some(Acao::Perfil));
            assert_eq!((entrada(Kind::Alternate), entrada(Kind::Search)), (None, None));
            perfil(None);
            repintar_a(h, |_| ());
            assert_eq!(entrada(Kind::Accept), Some(Acao::Trazer(1)));
            for b in BARRAS.with(|b| std::mem::take(&mut *b.borrow_mut())) { b.desfazer(); }
        }
    }

    #[test]
    fn o_fixado_antigo_ja_diz_matrix() {
        let nome = |n: &str, exe: &str| nome_do_fixado(n.into(), exe);
        assert_eq!(nome("Tungsten", r"c:\program files\vitrine\vitrine_shell.exe"), "Matrix");
        assert_eq!(nome("Meu console", r"c:\program files\vitrine\vitrine_shell.exe"), "Meu console");
        assert_eq!(nome("Tungsten", r"c:\outro\tungsten.exe"), "Tungsten");
    }

    /// A barra de verdade na tela principal, sem foco, por dois segundos. `-- --ignored barra_console_na_tela --nocapture`.
    #[test]
    #[ignore]
    fn barra_console_na_tela() {
        unsafe {
            let tela = windows::Win32::Graphics::Gdi::MonitorFromWindow(GetDesktopWindow(), windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY);
            atualizar(tela, true, true);
            let fim = Instant::now() + Duration::from_secs(4);
            while Instant::now() < fim {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(16));
            }
            let itens = BARRAS.with(|b| b.borrow().first().map(|b| (b.itens.len(), b.faixa, IsWindowVisible(b.hwnd).as_bool())));
            eprintln!("barra: {itens:?}");
            assert!(itens.is_some_and(|(_, _, v)| v));
            destruir();
        }
    }

    /// A barra desenhada num arquivo, com os apps de verdade desta máquina, em foco no
    /// segundo item. `-- --ignored foto_da_barra --nocapture` (E:\vtmp\barra-console.bmp).
    #[test]
    #[ignore]
    fn foto_da_barra() {
        if std::env::var_os("VITRINE_FOTO_XBOX").is_some() { crate::temas::usar(crate::temas::Tema::Xbox); }
        unsafe {
            let (w, h) = if std::env::var_os("VITRINE_FOTO_CURSOR").is_some() { (2400, 96) } else { (1600, 48) };
            let fixados = ler_fixados();
            let janelas = crate::alternar::listar_barra();
            let itens = juntar(&fixados, &janelas);
            let frente = itens.iter().find_map(|i| i.janelas.first()).map_or(0, |j| j.0);
            let sobre = std::env::var("VITRINE_FOTO_CURSOR").ok().and_then(|v| v.parse().ok());
            let n = itens.len();
            let mut cursor = Cursor::default();
            cursor.refazer(n, sobre);
            let mut b = Barra {
                cursor, itens, foco: 1, focada: sobre.is_none(), frente, passiva: true, varias_telas: true,
                faixa: RECT { left: 0, top: 0, right: w, bottom: h }, fonte: criar_fonte((h as f32 * 0.32) as i32, 500),
                fonte_peq: criar_fonte((h as f32 * 0.26) as i32, 500), altura_fonte: h, ..Barra::nova(HWND::default(), 0, None)
            };
            let tela = GetDC(None);
            let mem = CreateCompatibleDC(tela);
            let bmp = CreateCompatibleBitmap(tela, w, h);
            let velho = SelectObject(mem, bmp);
            b.pedir_icones();
            let ate = Instant::now() + Duration::from_secs(10);
            while crate::barra_icones::faltam() > 0 && Instant::now() < ate { std::thread::sleep(Duration::from_millis(20)); }
            pintar(mem, &mut b);
            let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
            let mut px = vec![0u8; (w * h * 4) as usize];
            GetDIBits(mem, bmp, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
            SelectObject(mem, velho);
            let mut arq = Vec::new();
            arq.extend_from_slice(b"BM");
            arq.extend_from_slice(&(54 + px.len() as u32).to_le_bytes());
            arq.extend_from_slice(&[0; 4]);
            arq.extend_from_slice(&54u32.to_le_bytes());
            arq.extend_from_slice(&40u32.to_le_bytes());
            arq.extend_from_slice(&w.to_le_bytes());
            arq.extend_from_slice(&h.to_le_bytes());
            arq.extend_from_slice(&1u16.to_le_bytes());
            arq.extend_from_slice(&32u16.to_le_bytes());
            arq.extend_from_slice(&[0; 24]);
            arq.extend_from_slice(&px);
            std::fs::write(r"E:\vtmp\barra-console.bmp", arq).unwrap();
            eprintln!("itens: {:?}", b.itens.iter().map(|i| (&i.nome, i.janelas.len())).collect::<Vec<_>>());
        }
    }
}

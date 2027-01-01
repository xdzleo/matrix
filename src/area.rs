//! A ÁREA DE TRABALHO DO MATRIX: uma janela no fundo de cada monitor, acima da do Explorer e abaixo de todas as
//! outras, com o papel de parede e os ícones. Desligada de fábrica (Configurações > Tela).
//!
//! NUM PROCESSO COMUM (`--area`), e não no Matrix, que é administrador: o que se abre, copia e renomeia daqui
//! já nasce com os direitos da pessoa, e a biblioteca que lê uma miniatura quebrada não leva o Matrix junto.
//!
//! O EXPLORER CONTINUA EMBAIXO, inteiro. Este processo dura o que durar o Matrix: se um dos dois cair, as
//! janelas somem e a área de trabalho do Windows está ali.
//!
//! PARADA NÃO FAZ NADA. Quem acorda a área é o Windows: a pasta mudou, o papel de parede mudou, a frente mudou
//! de dono. Com um programa em tela cheia, o que mudou espera ele sair da frente.
use crate::area_desenho::{Folha, Letras};
use crate::area_motor::{self as motor, Arrumar, Casa, Coisa, Escolhas, Grade, Guardado, LIXEIRA};
use crate::area_papel::{self as papel, Papel, Pintura};
use crate::arquivos_acoes::{self as acoes, Fazer, Fim};
use crate::arquivos_icones::{self as icones, Como, Icones};
use crate::arquivos_motor::{Aviso, Vigia};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const ARG: &str = "--area";
/// A janela de propriedades de um arquivo, num processo só dela.
pub const ARG_PROPRIEDADES: &str = "--area-propriedades";
/// O resto do Matrix conhece as janelas daqui por este nome (`monitors::is_shell`, `smooth::janelas`, `aviso`).
pub const CLASSE: &str = "matrix-area";
const MESTRE: PCWSTR = w!("matrix-area-mestre");

const CHEGOU: u32 = WM_APP + 0x61;
const PASTA: u32 = WM_APP + 0x62;
const ESCOLHAS: u32 = WM_APP + 0x63;
const ICONE: u32 = WM_APP + 0x64;
const FEZ: u32 = WM_APP + 0x65;
const SAIR: u32 = WM_APP + 0x66;
const DO_SHELL: u32 = WM_APP + 0x67;
const ANIMADO: u32 = WM_APP + 0x68;
/// A pasta de uma caixa mudou.
const DA_CAIXA: u32 = WM_APP + 0x69;

/// Vários avisos seguidos da mesma pasta viram uma leitura.
const RELOGIO_LISTA: usize = 1;
const RELOGIO_PAPEL: usize = 2;
const RELOGIO_LIXEIRA: usize = 3;
/// A pasta não abriu, ou deixou de avisar: outra tentativa.
const RELOGIO_DE_NOVO: usize = 4;
const RELOGIO_TELAS: usize = 5;
const RELOGIO_PROGRAMAS: usize = 6;
const RELOGIO_CAIXAS: usize = 7;

static MESTRA: AtomicUsize = AtomicUsize::new(0);
static ICONES_NOVOS: AtomicBool = AtomicBool::new(false);
static VOLTAS: Mutex<Vec<Volta>> = Mutex::new(Vec::new());

fn avisar(m: u32, w: usize) {
    let h = MESTRA.load(Ordering::Acquire);
    if h != 0 {
        let _ = unsafe { PostMessageW(HWND(h as *mut _), m, WPARAM(w), LPARAM(0)) };
    }
}

/* ---------------- quem lê ---------------- */

enum Trabalho {
    Lista,
    /// As telas, e o que cada uma já mostra.
    Papel(Vec<RECT>, Vec<Option<Papel>>),
    Gravar(Guardado),
    Caixas(caixas::Caixas),
}

enum Volta {
    Lista(Option<Vec<Coisa>>, Escolhas, bool),
    /// `None` na pintura: a que está lá serve.
    Papel(Vec<RECT>, Vec<(Papel, Option<Option<Pintura>>)>),
    Fez(Fim),
    /// O que veio de outro programa, que espera saber que acabou.
    Soltou(u32, Fim),
    /// O que há na pasta de uma caixa. `None`: não abriu.
    Caixa(String, Option<Vec<Coisa>>),
    /// As opções dos outros programas (`area_soltar`).
    Programas(u32, Option<crate::arquivos_ajudante::Recado>),
}

fn entregar(v: Volta) {
    VOLTAS.lock().unwrap_or_else(|e| e.into_inner()).push(v);
    avisar(CHEGOU, 0);
}

fn ligar_leitura(pastas: Option<Vec<PathBuf>>, arquivo: PathBuf) -> mpsc::Sender<Trabalho> {
    let (tx, rx) = mpsc::channel::<Trabalho>();
    let _ = std::thread::Builder::new().name("matrix-area-le".into()).spawn(move || {
        crate::covers::init_com();
        crate::arquivos_motor::sem_perguntas();
        while let Ok(primeiro) = rx.recv() {
            let (mut lista, mut papeis, mut gravar, mut das_caixas) = (false, None, None, None);
            // Dez pedidos iguais à espera são um só.
            for t in std::iter::once(primeiro).chain(rx.try_iter()) {
                match t {
                    Trabalho::Lista => lista = true,
                    Trabalho::Papel(t, a) => papeis = Some((t, a)),
                    Trabalho::Gravar(g) => gravar = Some(g),
                    Trabalho::Caixas(c) => das_caixas = Some(c),
                }
            }
            if let Some(c) = das_caixas {
                if let Err(e) = c.gravar(&caixas::Caixas::arquivo(&arquivo)) {
                    eprintln!("area: as caixas não foram guardadas ({e})");
                }
            }
            if let Some(g) = gravar {
                if let Err(e) = g.gravar(&arquivo) {
                    eprintln!("area: as posições não foram guardadas ({e})");
                }
            }
            if lista {
                let e = Escolhas::ler();
                let v = motor::ler_em(&e, pastas.clone().unwrap_or_else(motor::pastas));
                entregar(Volta::Lista(v, e, motor::lixeira_cheia()));
            }
            if let Some((telas, antes)) = papeis {
                let v = papel::quais(&telas).into_iter().zip(antes).map(|(p, a)| {
                    let nova = (a.as_ref() != Some(&p)).then(|| papel::ler(&p));
                    (p, nova)
                });
                let v = v.collect();
                entregar(Volta::Papel(telas, v));
            }
        }
    });
    tx
}

/* ---------------- o que há na tela ---------------- */

struct Tela {
    hwnd: HWND,
    id: String,
    principal: bool,
    r: RECT,
    util: RECT,
    k: f32,
    papel: Option<Papel>,
    pintura: Option<Pintura>,
    letras: Letras,
    /// Outro programa põe um papel de parede animado aqui: esta janela fica escondida.
    animada: bool,
}

impl Tela {
    fn w(&self) -> i32 {
        self.r.right - self.r.left
    }
    fn h(&self) -> i32 {
        self.r.bottom - self.r.top
    }
}

/// O retângulo de seleção, em pontos da janela.
struct Laco {
    tela: usize,
    de: (i32, i32),
    ate: (i32, i32),
    /// Os que já estavam escolhidos (Ctrl).
    antes: HashSet<String>,
    /// Começou nesta caixa, e só pega os dela.
    caixa: Option<u32>,
}

struct Arrasto {
    chave: String,
    /// Onde o botão desceu e onde o cursor está, na área toda.
    de: POINT,
    ate: POINT,
    andou: bool,
    /// Soltar sem arrastar deixa só este escolhido.
    so_este: bool,
}

struct Edicao {
    h: HWND,
    chave: String,
    antes: String,
    /// A extensão que não se vê, e que volta no fim.
    escondida: String,
}

pub struct Area {
    telas: Vec<Tela>,
    grades: Vec<Grade>,
    coisas: Vec<Coisa>,
    onde: HashMap<String, Casa>,
    guardado: Guardado,
    escolhas: Escolhas,
    pastas: Option<Vec<PathBuf>>,
    vigias: Vec<(PathBuf, Vigia)>,
    icones: Icones,
    /// O ícone e a miniatura de cada coisa.
    pedidos: HashMap<String, (icones::Pedido, Option<icones::Pedido>)>,
    esperando: HashSet<String>,
    seta: Option<(i32, Vec<u8>)>,
    cheia: bool,
    escolhidos: HashSet<String>,
    foco: Option<String>,
    /// De onde o Shift conta.
    ancora: Option<String>,
    /// O foco só aparece para quem usa o teclado ou o controle.
    pelo_teclado: bool,
    sobre: Option<String>,
    laco: Option<Laco>,
    arrasto: Option<Arrasto>,
    edicao: Option<Edicao>,
    recortados: (HashSet<String>, u32),
    /// Onde põe o que chegar por um pedido daqui, e até quando.
    perto: Option<(Casa, Instant)>,
    /// A pasta criada agora entra direto na mudança de nome.
    batizar: Option<Instant>,
    digitado: (String, Instant),
    trabalho: mpsc::Sender<Trabalho>,
    lista_lida: bool,
    a_vista: bool,
    /// O que mudou com um programa em tela cheia na frente.
    deve_lista: bool,
    deve_papel: bool,
    deve_telas: bool,
    deve_caixas: bool,
    um_clique: bool,
    cx: caixas::DasCaixas,
}

thread_local! {
    static AREA: RefCell<Option<Area>> = const { RefCell::new(None) };
    static ERGUIDA: Cell<bool> = const { Cell::new(false) };
    static ERGUENDO: Cell<bool> = const { Cell::new(false) };
    /// Quantas vezes seguidas a pasta falhou, e quando foi a última.
    static TENTATIVAS: Cell<(u32, Option<Instant>)> = const { Cell::new((0, None)) };
    static BARRA_DE_NOVO: Cell<u32> = const { Cell::new(0) };
}

fn com<T>(f: impl FnOnce(&mut Area) -> T) -> Option<T> {
    AREA.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

/// `None`: a janela toda. Sem janela não: para o Windows isso seria a tela inteira da pessoa.
fn invalidar(h: HWND, r: Option<&RECT>) {
    if !h.0.is_null() {
        let _ = unsafe { InvalidateRect(h, r.map(|r| r as *const RECT), false) };
    }
}

fn uniao(a: &RECT, b: &RECT) -> RECT {
    RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) }
}

fn cruza(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

fn faixa(a: (i32, i32), b: (i32, i32)) -> RECT {
    RECT { left: a.0.min(b.0), top: a.1.min(b.1), right: a.0.max(b.0) + 1, bottom: a.1.max(b.1) + 1 }
}

impl Area {
    pub fn nova(pastas: Option<Vec<PathBuf>>, arquivo: PathBuf) -> Area {
        let guardado = Guardado::ler(&arquivo);
        Area {
            cx: caixas::DasCaixas::novas(&arquivo),
            telas: Vec::new(),
            grades: Vec::new(),
            coisas: Vec::new(),
            onde: HashMap::new(),
            guardado,
            escolhas: Escolhas::ler(),
            trabalho: ligar_leitura(pastas.clone(), arquivo),
            pastas,
            vigias: Vec::new(),
            icones: novos_icones(),
            pedidos: HashMap::new(),
            esperando: HashSet::new(),
            seta: None,
            cheia: false,
            escolhidos: HashSet::new(),
            foco: None,
            ancora: None,
            pelo_teclado: false,
            sobre: None,
            laco: None,
            arrasto: None,
            edicao: None,
            recortados: Default::default(),
            perto: None,
            batizar: None,
            digitado: (String::new(), Instant::now()),
            lista_lida: false,
            a_vista: false,
            deve_lista: false,
            deve_papel: false,
            deve_telas: false,
            deve_caixas: false,
            um_clique: um_clique(),
        }
    }

    fn mandar(&self, t: Trabalho) {
        let _ = self.trabalho.send(t);
    }
    fn pedir_papel(&self) {
        self.mandar(Trabalho::Papel(self.telas.iter().map(|t| t.r).collect(), self.telas.iter().map(|t| t.papel.clone()).collect()));
    }
    fn guardar(&self) {
        self.mandar(Trabalho::Gravar(self.guardado.clone()));
    }

    fn coisa(&self, chave: &str) -> Option<&Coisa> {
        self.coisas.iter().find(|c| c.chave == chave)
    }

    /* ---- os lugares ---- */

    /// As grades destas telas, e a casa de cada um.
    fn assentar(&mut self) {
        self.seguir_as_telas();
        self.separar();
        let e = &self.escolhas;
        let chaves: Vec<&str> = self.coisas.iter().map(|c| c.chave.as_str()).filter(|c| self.na_grade(c)).collect();
        // Quem escondeu os ícones no Windows não quer as caixas deles.
        let lugares = |g: &[Grade]| if e.sem_icones { Vec::new() } else { caixas::lugares(&self.cx.guardadas, g) };
        let grades = motor::que_cabem(chaves.len(), |aperto| {
            let da = |t: &Tela| {
                let util = ((t.util.left - t.r.left) as f32, (t.util.top - t.r.top) as f32, (t.util.right - t.util.left) as f32, (t.util.bottom - t.util.top) as f32);
                Grade::nova(t.id.clone(), t.principal, util, t.k, e.icone, aperto)
            };
            let mut v: Vec<Grade> = self.telas.iter().map(da).collect();
            for l in lugares(&v) {
                v[l.tela].tapadas.extend(l.casas());
            }
            v
        });
        let lugares = lugares(&grades);
        let perto = self.perto.filter(|p| p.1 > Instant::now()).map(|p| p.0);
        let (onde, mudou) = motor::arranjar(&chaves, &grades, &mut self.guardado, perto);
        (self.grades, self.onde, self.cx.lugares) = (grades, onde, lugares);
        self.encher_caixas();
        if mudou {
            self.guardar();
        }
        self.pedir_icones();
    }

    fn pedir_icones(&mut self) {
        let mut novos = HashMap::with_capacity(self.coisas.len());
        for c in &self.coisas {
            // O que está rolado para fora da caixa é pedido quando aparecer.
            let Some((tela, ..)) = self.canto(&c.chave) else { continue };
            let lado = self.grades[tela].icone as i32;
            let mut p = match c.especial {
                Some(i) => icones::Pedido { chave: format!("especial:{lado}:{i}:{}", i == LIXEIRA && self.cheia), caminho: format!("::{}", motor::ESPECIAIS[i].clsid).into(), como: Como::Proprio, lado },
                None => icones::do_item(&c.caminho, c.pasta, &c.ext, lado),
            };
            if p.como == Como::Proprio && c.especial.is_none() {
                // O atalho que mudou de ícone aparece com o novo.
                p.chave = format!("{}:{}", p.chave, c.data);
            }
            let mini = (!c.pasta && !c.na_nuvem && icones::tem_miniatura(&c.ext)).then(|| icones::da_miniatura(&c.caminho, c.data, lado));
            novos.insert(c.chave.clone(), (p, mini));
        }
        self.pedidos = novos;
        let falta = |p: &icones::Pedido| self.icones.vem(&p.chave);
        self.esperando = self.pedidos.iter().filter(|(_, (p, m))| falta(p) || m.as_ref().is_some_and(falta)).map(|p| p.0.clone()).collect();
        // Os ícones antes das miniaturas: a área aparece inteira primeiro.
        let todos = self.pedidos.values().map(|p| p.0.clone()).chain(self.pedidos.values().filter_map(|p| p.1.clone()));
        self.icones.querer(todos.collect());
    }

    /// O canto da casa desta coisa, na janela da tela dela.
    fn canto(&self, chave: &str) -> Option<(usize, i32, i32)> {
        let Some(c) = self.onde.get(chave) else { return self.canto_na_caixa(chave) };
        let (x, y) = self.grades.get(c.tela)?.canto(c.c, c.l);
        Some((c.tela, x as i32, y as i32))
    }

    fn folga(&self, t: usize) -> i32 {
        (3. * self.telas[t].k).round() as i32
    }

    /// O nome inteiro à vista: só o que está em foco sozinho.
    fn inteiro(&self, chave: &str) -> bool {
        self.escolhidos.len() == 1 && self.escolhidos.contains(chave)
    }

    /// Onde fica o nome, contando do canto da casa.
    fn lugar_do_nome(&self, t: usize, c: &Coisa) -> RECT {
        let (g, tela, f) = (&self.grades[t], &self.telas[t], self.folga(t));
        let topo = f * 2 + g.icone as i32 + f;
        let w = g.celula.0 as i32 - f * 2;
        let mut h = tela.letras.linha * 2;
        if self.inteiro(&c.chave) {
            h = tela.letras.altura(&c.nome, w).max(h).min(tela.letras.linha * 8);
        }
        RECT { left: f, top: topo, right: f + w, bottom: topo + h }
    }

    /// Tudo o que a coisa pinta, na janela.
    fn quadro(&self, chave: &str) -> Option<(usize, RECT)> {
        self.quadro_de(self.coisa(chave)?)
    }
    fn quadro_de(&self, c: &Coisa) -> Option<(usize, RECT)> {
        let (t, x, y) = self.canto(&c.chave)?;
        let n = self.lugar_do_nome(t, c);
        let (g, f) = (&self.grades[t], self.folga(t));
        Some((t, RECT { left: x, top: y, right: x + g.celula.0 as i32, bottom: y + (n.bottom + f).max(g.celula.1 as i32) }))
    }

    fn repintar(&self, chave: &str) {
        if let Some((t, r)) = self.quadro(chave) {
            invalidar(self.telas[t].hwnd, Some(&r));
        }
    }
    fn repintar_estes<'a>(&self, v: impl IntoIterator<Item = &'a String>) {
        v.into_iter().for_each(|c| self.repintar(c));
    }
    fn repintar_tudo(&self) {
        for t in &self.telas {
            invalidar(t.hwnd, None);
        }
    }

    /// Quem está neste ponto: o ícone ou o nome, e não o vão em volta.
    fn em(&self, t: usize, p: (i32, i32)) -> Option<String> {
        self.coisas.iter().rev().find(|c| self.toca(c, t, &RECT { left: p.0, top: p.1, right: p.0 + 1, bottom: p.1 + 1 })).map(|c| c.chave.clone())
    }

    fn toca(&self, c: &Coisa, t: usize, r: &RECT) -> bool {
        let Some((tela, x, y)) = self.canto(&c.chave).filter(|c| c.0 == t) else { return false };
        // Numa caixa, só o pedaço que ela mostra.
        let r = &match self.recorte(&c.chave) {
            Some(q) => RECT { left: r.left.max(q.left), top: r.top.max(q.top), right: r.right.min(q.right), bottom: r.bottom.min(q.bottom) },
            None => *r,
        };
        if r.left >= r.right || r.top >= r.bottom {
            return false;
        }
        let g = &self.grades[tela];
        // Longe, nem se mede o nome.
        if r.left > x + g.celula.0 as i32 || r.right < x || r.bottom < y || r.top > y + g.celula.1 as i32 * 4 {
            return false;
        }
        let (f, lado) = (self.folga(tela), g.icone as i32);
        let ix = x + (g.celula.0 as i32 - lado) / 2;
        let n = self.lugar_do_nome(tela, c);
        cruza(r, &RECT { left: ix, top: y + f, right: ix + lado, bottom: y + f * 3 + lado }) || cruza(r, &RECT { left: x + n.left, top: y + n.top, right: x + n.right, bottom: y + n.bottom })
    }

    /* ---- a pintura ---- */

    /// Pinta um pedaço da tela, em faixas: a tela inteira de uma vez seriam 33 MB só para isso.
    pub fn pintar(&self, t: usize, r: RECT, mut saida: impl FnMut(&mut Folha, i32, i32, i32)) {
        const ALTA: i32 = 256;
        let w = r.right - r.left;
        let mut y = r.top;
        let mut f: Option<Folha> = None;
        while y < r.bottom && w > 0 {
            let h = ALTA.min(r.bottom - y);
            if f.is_none() {
                f = Folha::nova(w, h);
            }
            let Some(f) = f.as_mut() else { return };
            self.faixa(t, f, r.left, y);
            saida(f, r.left, y, h);
            y += h;
        }
    }

    fn faixa(&self, t: usize, f: &mut Folha, x0: i32, y0: i32) {
        let tela = &self.telas[t];
        let toda = RECT { left: 0, top: 0, right: f.w, bottom: f.h };
        let nesta = RECT { left: x0, top: y0, right: x0 + f.w, bottom: y0 + f.h };
        let p = tela.pintura.as_ref();
        if p.is_none_or(|p| p.x > 0 || p.y > 0 || (p.w as i32) < tela.w() || (p.h as i32) < tela.h()) {
            f.encher(toda, tela.papel.as_ref().map_or([0; 3], |p| p.cor));
        }
        if let Some(p) = p {
            f.papel(p, -x0, -y0);
        }
        if self.grades.len() != self.telas.len() {
            return;
        }
        self.pintar_caixas(t, f, x0, y0);
        // O que mostra o nome inteiro passa por cima dos de baixo.
        let (altos, baixos): (Vec<&Coisa>, Vec<&Coisa>) = self.coisas.iter().partition(|c| self.inteiro(&c.chave));
        for c in baixos.into_iter().chain(altos) {
            let Some((tq, q)) = self.quadro_de(c) else { continue };
            if tq == t && cruza(&q, &nesta) {
                if let Some(r) = self.recorte(&c.chave) {
                    f.corte = RECT { left: r.left - x0, top: r.top - y0, right: r.right - x0, bottom: r.bottom - y0 };
                }
                self.pintar_coisa(f, t, c, q.left - x0, q.top - y0, false);
                f.corte = toda;
            }
        }
        self.pintar_alvo_da_caixa(t, f, x0, y0);
        if let Some(a) = self.arrasto.as_ref().filter(|a| a.andou) {
            let (dx, dy) = (a.ate.x - a.de.x, a.ate.y - a.de.y);
            for c in self.coisas.iter().filter(|c| self.escolhidos.contains(&c.chave)) {
                let Some((tq, q)) = self.quadro_de(c) else { continue };
                let (x, y) = (self.telas[tq].r.left + q.left + dx - tela.r.left, self.telas[tq].r.top + q.top + dy - tela.r.top);
                if cruza(&RECT { left: x, top: y, right: x + q.right - q.left, bottom: y + q.bottom - q.top }, &nesta) {
                    self.pintar_coisa(f, tq, c, x - x0, y - y0, true);
                }
            }
        }
        if let Some(l) = self.laco.as_ref().filter(|l| l.tela == t) {
            let r = faixa(l.de, l.ate);
            let r = RECT { left: r.left - x0, top: r.top - y0, right: r.right - x0, bottom: r.bottom - y0 };
            f.cobrir(r, 0xffffff, 40);
            f.moldura(r, tela.k.round() as i32, 0xffffff, 150);
        }
    }

    fn pintar_coisa(&self, f: &mut Folha, t: usize, c: &Coisa, x: i32, y: i32, fantasma: bool) {
        let (g, tela, folga) = (&self.grades[t], &self.telas[t], self.folga(t));
        let n = self.lugar_do_nome(t, c);
        let fundo = RECT { left: x, top: y, right: x + g.celula.0 as i32, bottom: y + (n.bottom + folga).max(g.celula.1 as i32 - folga) };
        let (escolhida, sobre) = (self.escolhidos.contains(&c.chave), self.sobre.as_deref() == Some(&c.chave));
        if !fantasma {
            if escolhida || sobre {
                f.cobrir(fundo, 0xffffff, if escolhida { if sobre { 76 } else { 58 } } else { 32 });
            }
            if self.pelo_teclado && self.foco.as_deref() == Some(&c.chave) {
                f.moldura(fundo, (tela.k * 1.5).round() as i32, 0xffffff, 200);
            }
        }
        let lado = g.icone as i32;
        let forca = if fantasma { 150 } else if self.recortados.0.contains(&c.chave) { 110 } else if c.fraco { 150 } else { 256 };
        let (ix, iy) = (x + (g.celula.0 as i32 - lado) / 2, y + folga * 2);
        if let Some((p, m)) = self.pedidos.get(&c.chave) {
            if let Some(foto) = m.as_ref().and_then(|m| self.icones.pegar(&m.chave)).or_else(|| self.icones.pegar(&p.chave)) {
                f.imagem(foto.pontos(), ix + (lado - foto.w as i32) / 2, iy + (lado - foto.h as i32), forca);
            }
        }
        if let Some((l, px)) = self.seta.as_ref().filter(|s| matches!(c.ext.as_str(), "lnk" | "url") && s.0 == lado) {
            f.imagem((*l as u32, *l as u32, px), ix, iy, forca);
        }
        if self.edicao.as_ref().is_none_or(|e| e.chave != c.chave) {
            tela.letras.escrever(f, &c.nome, RECT { left: x + n.left, top: y + n.top, right: x + n.right, bottom: y + n.bottom });
        }
    }

    /* ---- escolher ---- */

    fn trocar_escolha(&mut self, nova: HashSet<String>) {
        if nova == self.escolhidos {
            return;
        }
        // Antes e depois: o nome inteiro de um pinta mais do que a casa dele.
        let mexidos: Vec<String> = nova.symmetric_difference(&self.escolhidos).chain(nova.iter().filter(|_| nova.len() == 1 || self.escolhidos.len() == 1)).cloned().collect();
        self.repintar_estes(&mexidos);
        if self.escolhidos.len() == 1 {
            self.repintar_estes(&self.escolhidos);
        }
        self.escolhidos = nova;
        self.repintar_estes(&mexidos);
    }

    fn focar(&mut self, chave: Option<String>, teclado: bool) {
        let antes = std::mem::replace(&mut self.foco, chave);
        self.pelo_teclado = teclado;
        self.repintar_estes(antes.iter().chain(&self.foco));
    }

    /// Todos dentro do retângulo entre os dois, como no Explorer.
    fn entre_estes(&self, a: &str, b: &str) -> HashSet<String> {
        let (Some((ta, ra)), Some((tb, rb))) = (self.quadro(a), self.quadro(b)) else { return HashSet::from([b.to_string()]) };
        if ta != tb {
            return HashSet::from([a.to_string(), b.to_string()]);
        }
        let u = uniao(&ra, &rb);
        let u = RECT { left: u.left + 2, top: u.top + 2, right: u.right - 2, bottom: u.bottom - 2 };
        let caixa = self.caixa_de(b);
        self.coisas.iter().filter(|c| self.caixa_de(&c.chave) == caixa && self.toca(c, ta, &u)).map(|c| c.chave.clone()).collect()
    }

    fn escolher(&mut self, chave: &str, ctrl: bool, shift: bool) {
        let nova = match (ctrl, shift) {
            (_, true) => {
                let de = self.ancora.clone().or_else(|| self.foco.clone()).unwrap_or_else(|| chave.into());
                let mut v = self.entre_estes(&de, chave);
                if ctrl {
                    v.extend(self.escolhidos.iter().cloned());
                }
                self.ancora = Some(de);
                v
            }
            (true, _) => {
                let mut v = self.escolhidos.clone();
                if !v.remove(chave) {
                    v.insert(chave.into());
                }
                self.ancora = Some(chave.into());
                v
            }
            _ => {
                self.ancora = Some(chave.into());
                HashSet::from([chave.to_string()])
            }
        };
        self.trocar_escolha(nova);
    }

    /// Os escolhidos que são arquivos, na ordem da tela.
    fn arquivos_escolhidos(&self) -> Vec<PathBuf> {
        self.escolhidas().into_iter().filter(|c| c.especial.is_none()).map(|c| c.caminho.clone()).collect()
    }
    fn escolhidas(&self) -> Vec<&Coisa> {
        self.coisas.iter().filter(|c| self.escolhidos.contains(&c.chave)).collect()
    }

    /// Os meios de cada um, na área toda.
    fn meios(&self) -> Vec<(usize, (f32, f32))> {
        let no = |(i, c): (usize, &Coisa)| {
            let (t, x, y) = self.canto(&c.chave)?;
            Some((i, ((self.telas[t].r.left + x) as f32, (self.telas[t].r.top + y) as f32)))
        };
        self.coisas.iter().enumerate().filter_map(no).collect()
    }

    fn andar(&mut self, dx: i32, dy: i32, ctrl: bool, shift: bool) {
        // Dentro de uma caixa, até a beira dela: ela rola junto.
        if let Some(c) = self.vizinho_na_caixa(dx, dy) {
            return self.ir_a(c, ctrl, shift);
        }
        let v = self.meios();
        let de = self.foco.as_ref().and_then(|f| v.iter().find(|(i, _)| self.coisas[*i].chave == *f)).map(|x| x.1);
        let para = match de {
            Some(de) => motor::vizinho(&v, de, dx, dy),
            // O primeiro toque acende o primeiro da tela.
            None => self.primeiro(),
        };
        if let Some(c) = para.map(|i| self.coisas[i].chave.clone()) {
            self.ir_a(c, ctrl, shift);
        }
    }

    fn primeiro(&self) -> Option<usize> {
        let ordem = |i: usize| self.canto(&self.coisas[i].chave).map(|(t, x, y)| (!self.grades[t].principal, t, x, y));
        (0..self.coisas.len()).filter(|i| ordem(*i).is_some()).min_by_key(|i| ordem(*i))
    }
    fn ultimo(&self) -> Option<usize> {
        let ordem = |i: usize| self.canto(&self.coisas[i].chave).map(|(t, x, y)| (self.grades[t].principal, x, y));
        (0..self.coisas.len()).filter(|i| ordem(*i).is_some()).max_by_key(|i| ordem(*i))
    }

    fn ir_a(&mut self, chave: String, ctrl: bool, shift: bool) {
        self.mostrar(&chave);
        if !ctrl || shift {
            self.escolher(&chave, ctrl, shift);
        }
        self.focar(Some(chave), true);
    }

    /// As letras digitadas levam ao que começa com elas.
    fn procurar(&mut self, c: char) {
        let agora = Instant::now();
        if agora - self.digitado.1 > Duration::from_millis(900) {
            self.digitado.0.clear();
        }
        self.digitado.1 = agora;
        self.digitado.0.extend(c.to_lowercase());
        let busca = self.digitado.0.clone();
        // A mesma letra de novo passa ao próximo dela.
        let primeira = busca.chars().next().unwrap_or(' ');
        let repetida = busca.chars().all(|c| c == primeira);
        let atual = self.foco.as_ref().and_then(|f| self.coisas.iter().position(|c| c.chave == *f)).unwrap_or(0);
        let n = self.coisas.len();
        let (busca, de) = if repetida { (primeira.to_string(), atual + usize::from(self.foco.is_some())) } else { (busca, atual) };
        if let Some(i) = (0..n).map(|i| (de + i) % n).find(|i| self.alcanca(&self.coisas[*i].chave) && self.coisas[*i].nome.to_lowercase().starts_with(&busca)) {
            self.ir_a(self.coisas[i].chave.clone(), false, false);
        }
    }

    /* ---- o que chega ---- */

    fn chegou_lista(&mut self, lista: Option<Vec<Coisa>>, e: Escolhas, cheia: bool) {
        let Some(lista) = lista else {
            de_novo();
            // Na primeira vez, sem a pasta não há o que mostrar: fica a do Explorer.
            return;
        };
        let primeira = !std::mem::replace(&mut self.lista_lida, true);
        let lista = self.com_as_pastas(lista);
        if !primeira && lista == self.coisas && e == self.escolhas && cheia == self.cheia {
            // Igual, mas quem a vigiava pode ter caído.
            self.vigiar_pastas();
            return;
        }
        let tinha: HashSet<String> = self.coisas.iter().map(|c| c.chave.clone()).collect();
        // O que saiu ou mudou de lugar é apagado no lugar em que estava.
        let quadros: HashMap<String, (usize, RECT)> = self.coisas.iter().filter_map(|c| Some((c.chave.clone(), self.quadro_de(c)?))).collect();
        let grades = std::mem::take(&mut self.grades);
        let antes: HashMap<String, Coisa> = std::mem::replace(&mut self.coisas, lista).into_iter().map(|c| (c.chave.clone(), c)).collect();
        let lixeira_mudou = cheia != self.cheia;
        // Os ocultos e as extensões valem também para as pastas das caixas.
        let outras = primeira || e != self.escolhas;
        (self.escolhas, self.cheia) = (e, cheia);
        if outras {
            self.ler_caixas(None);
        }
        if !primeira {
            self.guardar_novos(&tinha);
        }
        self.assentar();
        let ha: HashSet<String> = self.coisas.iter().map(|c| c.chave.clone()).collect();
        self.escolhidos.retain(|c| ha.contains(c));
        self.foco = self.foco.take().filter(|c| ha.contains(c));
        self.ancora = self.ancora.take().filter(|c| ha.contains(c));
        if grades != self.grades {
            self.acertar_seta();
            self.repintar_tudo();
        } else {
            for (c, (t, r)) in &quadros {
                if self.quadro(c) != Some((*t, *r)) {
                    invalidar(self.telas[*t].hwnd, Some(r));
                }
            }
            for c in &self.coisas {
                let igual = antes.get(&c.chave) == Some(c) && quadros.get(&c.chave).copied() == self.quadro_de(c);
                if !igual || c.especial == Some(LIXEIRA) && lixeira_mudou {
                    self.repintar(&c.chave);
                }
            }
        }
        for l in &self.cx.lugares {
            self.repintar_caixa(l.id);
        }
        // O que se colou ou criou daqui aparece escolhido.
        if !primeira && self.perto.is_some_and(|p| p.1 > Instant::now()) {
            let novos: HashSet<String> = ha.difference(&tinha).cloned().collect();
            if !novos.is_empty() {
                self.foco = novos.iter().next().cloned();
                self.trocar_escolha(novos);
            }
        }
        self.vigiar_pastas();
    }

    fn acertar_seta(&mut self) {
        let lado = self.grades.iter().find(|g| g.principal).or(self.grades.first()).map_or(0, |g| g.icone as i32);
        if lado > 0 && self.seta.as_ref().is_none_or(|s| s.0 != lado) {
            self.seta = unsafe { seta_do_atalho(lado) }.map(|p| (lado, p));
        }
    }

    fn vigiar_pastas(&mut self) {
        let pastas = self.pastas.clone().unwrap_or_else(motor::pastas);
        if pastas.iter().eq(self.vigias.iter().map(|v| &v.0)) {
            return;
        }
        self.vigias.clear();
        for p in pastas {
            let dizer = |a: Aviso| avisar(PASTA, usize::from(a == Aviso::Perdeu));
            // O que mudou entre a leitura e o primeiro aviso.
            if let Some(v) = Vigia::novo(p.clone(), dizer, |_, _| avisar(PASTA, 0)) {
                self.vigias.push((p, v));
            }
        }
    }

    fn chegou_papel(&mut self, telas: Vec<RECT>, v: Vec<(Papel, Option<Option<Pintura>>)>) {
        // As telas mudaram enquanto se lia: vem outra leitura.
        if !telas.iter().eq(self.telas.iter().map(|t| &t.r)) {
            return;
        }
        for (t, (p, nova)) in self.telas.iter_mut().zip(v) {
            t.papel = Some(p);
            if let Some(n) = nova {
                t.pintura = n;
                invalidar(t.hwnd, None);
            }
        }
    }

    fn chegaram_icones(&mut self) {
        let falta = |a: &Area, p: &icones::Pedido| a.icones.vem(&p.chave);
        let prontos: Vec<String> = self.esperando.iter().filter(|c| self.pedidos.get(*c).is_none_or(|(p, m)| !falta(self, p) && !m.as_ref().is_some_and(|m| falta(self, m)))).cloned().collect();
        for c in prontos {
            self.esperando.remove(&c);
            self.repintar(&c);
        }
    }
}

fn novos_icones() -> Icones {
    Icones::novo(|| {
        // Duzentos ícones chegando são poucos recados.
        if !ICONES_NOVOS.swap(true, Ordering::AcqRel) {
            avisar(ICONE, 0);
        }
    })
}

/// Tenta a pasta de novo mais tarde. Cada vez espera o dobro, até um minuto: uma pasta que nunca volta (a rede
/// desligada) não gasta o processador para sempre.
fn de_novo() {
    let h = MESTRA.load(Ordering::Acquire);
    if h != 0 {
        let (n, quando) = TENTATIVAS.get();
        let n = if quando.is_some_and(|q: Instant| q.elapsed() < Duration::from_secs(180)) { n + 1 } else { 0 };
        TENTATIVAS.set((n, Some(Instant::now())));
        unsafe { SetTimer(HWND(h as *mut _), RELOGIO_DE_NOVO, espera_de_novo(n), None) };
    }
}

fn espera_de_novo(n: u32) -> u32 {
    (5000 << n.min(4)).min(60_000)
}

/// A pessoa escolheu abrir com um clique só?
fn um_clique() -> bool {
    let mut s = SHELLSTATEA::default();
    unsafe { SHGetSetSettings(Some(&mut s), SSF_DOUBLECLICKINWEBVIEW, false) };
    // O sexto bit das escolhas é o "dois cliques".
    s._bitfield1 & 0x20 == 0
}

unsafe fn seta_do_atalho(lado: i32) -> Option<Vec<u8>> {
    let mut i = SHSTOCKICONINFO { cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
    SHGetStockIconInfo(SIID_LINK, SHGSI_ICONLOCATION, &mut i).ok()?;
    let mut icone = HICON::default();
    SHDefExtractIconW(PCWSTR(i.szPath.as_ptr()), i.iIcon, 0, Some(&mut icone), None, lado as u32).ok().ok()?;
    let b = crate::barra_icones::do_hicon(icone, lado);
    let _ = DestroyIcon(icone);
    let b = b?;
    let mut px = vec![0u8; (lado * lado * 4) as usize];
    let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: lado, biHeight: -lado, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
    let dc = CreateCompatibleDC(None);
    let n = GetDIBits(dc, b, 0, lado as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
    let _ = DeleteDC(dc);
    let _ = DeleteObject(b);
    if px.chunks_exact(4).any(|p| p[0].max(p[1]).max(p[2]) > p[3]) {
        px.chunks_exact_mut(4).for_each(|p| (0..3).for_each(|i| p[i] = (p[i] as u32 * p[3] as u32 / 255) as u8));
    }
    (n == lado).then_some(px)
}

#[path = "area_janela.rs"]
pub(crate) mod janela;
pub use janela::{processo, propriedades};

#[path = "area_caixas.rs"]
mod caixas;

#[path = "area_espiar.rs"]
mod espiar;

#[path = "area_ligar.rs"]
mod ligar;
pub use ligar::{encerrar, manter};

#[cfg(test)]
#[path = "area_testes.rs"]
mod testes;

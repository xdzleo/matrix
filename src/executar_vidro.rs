//! O CAMPO DO EXECUTAR, em vidro (Win+R). Quem entende e abre é `executar`; aqui se escreve e se escolhe.
//!
//! O CAMPO SÓ SOME QUANDO ABRIU: o que o Windows não achou fica ali para consertar. Procurar, completar e abrir
//! são de outras threads, e a tela não espera por um disco parado.
use crate::campo_texto::Campo;
use crate::executar::{self, Alvo, Lugares};
use crate::smooth::cores::Color;
use crate::smooth::{rect, Rect};
use crate::vidro_solto::{atalho, dentro, devolver_frente, largura, letra, ponto, tomar_frente, Feitio, Solto, FOLGA_DA_FRENTE, SAIU};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const RELOGIO_DO_FIM: usize = 0x5682;
const CHEGOU: u32 = WM_APP + 0x55;
/// As medidas, nas unidades da barra.
const LARGURA: f32 = 560.;
const TITULO: f32 = 46.;
const CAMPO: f32 = 44.;
const LINHA: f32 = 36.;
const RODAPE: f32 = 40.;
const LINHAS: usize = 6;
/// Quanto do alto da tela, a partir do meio, o campo sobe.
const ALTO: f32 = 0.12;

static ABERTO: AtomicUsize = AtomicUsize::new(0);
/// O teclado da área de trabalho, para o controle: 0 fechado, 1 pedido, 2 aberto.
static TECLADO: AtomicU8 = AtomicU8::new(0);

/// O número da última pergunta, de todas as vezes em que o campo abriu.
static VEZ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

enum Volta {
    Sugestoes(Vec<String>),
    Entendeu(Option<Alvo>, bool),
    Abriu(Result<(), &'static str>),
}
/// O que as threads responderam, com o número da pergunta.
static CHEGARAM: Mutex<Vec<(u64, Volta)>> = Mutex::new(Vec::new());

fn responder(vez: u64, v: Volta) {
    CHEGARAM.lock().unwrap_or_else(|e| e.into_inner()).push((vez, v));
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), CHEGOU, WPARAM(0), LPARAM(0));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Onde {
    Campo,
    Linha(usize),
}

struct Painel {
    s: Solto,
    tela: isize,
    campo: Campo,
    /// O que a pessoa escreveu, antes de as setas porem uma sugestão no lugar.
    escrito: String,
    /// A primeira letra à vista, quando o texto não cabe.
    inicio: usize,
    linhas: Vec<String>,
    foco: Option<usize>,
    sobre: Option<Onde>,
    apertou: Option<Onde>,
    recado: String,
    vez: u64,
    abrindo: bool,
    pedidos: Option<Sender<(u64, String)>>,
    /// A primeira metade de uma letra que o Windows manda em duas.
    metade: u16,
    controle: bool,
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
pub fn e_ele(h: usize) -> bool {
    h != 0 && ABERTO.load(Ordering::Acquire) == h
}
/// O controle está digitando no campo (ou vai já)?
pub fn digitando() -> bool {
    TECLADO.load(Ordering::Acquire) != 0
}
/// O campo pediu o teclado da área de trabalho? Uma vez por pedido.
pub fn teclado_pedido() -> bool {
    TECLADO.compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire).is_ok()
}
pub fn teclado_esta(aberto: bool) {
    if !aberto {
        let _ = TECLADO.compare_exchange(2, 0, Ordering::AcqRel, Ordering::Acquire);
    }
}

/// Lê os programas e o histórico, e responde a cada letra. Acaba quando o painel fecha.
fn ligar_sugestoes() -> Option<Sender<(u64, String)>> {
    let (tx, rx) = channel::<(u64, String)>();
    std::thread::Builder::new()
        .name("matrix-executar".into())
        .spawn(move || {
            let historico = executar::historico();
            let mut programas = None;
            while let Ok(mut p) = rx.recv() {
                // Digitando depressa, só a última letra interessa.
                while let Ok(novo) = rx.try_recv() {
                    p = novo;
                }
                let nada = p.1.trim().is_empty();
                // O histórico aparece já; os programas, só quando fazem falta.
                let lista: &[String] = if nada { &[] } else { programas.get_or_insert_with(|| executar::programas(&Lugares::do_windows())) };
                responder(p.0, Volta::Sugestoes(executar::sugerir(&p.1, &historico, lista, LINHAS)));
            }
        })
        .ok()?;
    Some(tx)
}

/// O Win+R: abre na tela em que se está; aberto, fecha.
pub fn abrir() {
    if aberto() {
        return fechar();
    }
    encerrar();
    let t = Instant::now();
    CHEGARAM.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let volta = unsafe { GetForegroundWindow() }.0 as usize;
    let p = match unsafe { Painel::novo(crate::teclas::onde().0 as isize, volta) } {
        Ok(p) => p,
        Err(e) => {
            eprintln!("executar: o campo não montou ({e})");
            return crate::teclas::devolver_atalho(crate::teclas::WIN_R);
        }
    };
    let h = p.s.hwnd;
    PAINEL.with(|c| *c.borrow_mut() = Some(p));
    ABERTO.store(h.0 as usize, Ordering::Release);
    TECLADO.store(0, Ordering::Release);
    com(|p| {
        p.pedidos = ligar_sugestoes();
        p.pedir();
    });
    // Fora do empréstimo: o Windows responde a estes chamando a janela.
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        com(|p| p.s.entrar());
        tomar_frente(h);
    }
    if crate::teclas::diag() {
        eprintln!("diag executar: aberto em {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    }
}

pub fn fechar() {
    if let Some((h, volta)) = sumir() {
        unsafe { devolver_frente(h, volta) };
    }
}

fn sumir() -> Option<(HWND, usize)> {
    let era = ABERTO.swap(0, Ordering::AcqRel);
    if era == 0 {
        return None;
    }
    TECLADO.store(0, Ordering::Release);
    let r = com(|p| {
        // Sem a ponta, a thread das sugestões acaba.
        p.pedidos = None;
        p.s.sair(RELOGIO_DO_FIM);
        (p.s.hwnd, p.volta)
    });
    if r.is_none() {
        // No meio de outra coisa: `vigiar` fecha na próxima volta.
        ABERTO.store(era, Ordering::Release);
    }
    r
}

fn encerrar() {
    if let Some(p) = PAINEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take())) {
        let h = p.s.hwnd;
        drop(p);
        unsafe {
            let _ = DestroyWindow(h);
        }
        crate::vidro_solto::devolver_memoria();
    }
}

/// Algumas vezes por segundo: a frente foi para outro lugar sem a janela ser avisada?
pub fn vigiar() {
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 && unsafe { GetForegroundWindow() }.0 as usize != h && com(|p| p.aberto_em.elapsed() > FOLGA_DA_FRENTE && !p.abrindo).unwrap_or(false) {
        fechar();
    }
}

pub fn destruir() {
    ABERTO.store(0, Ordering::Release);
    encerrar();
}

/// Os botões do controle. Com o teclado da área de trabalho aberto, eles são dele.
pub fn entrada(kind: crate::input::Kind) {
    use crate::input::{Direction, Kind};
    if digitando() {
        return;
    }
    com(|p| p.controle = true);
    match kind {
        Kind::Move(Direction::Up) => drop(com(|p| p.andar(-1))),
        Kind::Move(Direction::Down) => drop(com(|p| p.andar(1))),
        Kind::Accept if com(|p| p.campo.vazio()) == Some(true) => TECLADO.store(1, Ordering::Release),
        Kind::Accept => executar_ja(false),
        Kind::Search => TECLADO.store(1, Ordering::Release),
        Kind::Back => fechar(),
        _ => {}
    }
}

/// O Enter: primeiro entender, noutra thread. O que ele abre vem em `chegaram`.
fn executar_ja(admin: bool) {
    com(|p| {
        let texto = p.campo.texto();
        if p.abrindo || texto.trim().is_empty() {
            return;
        }
        p.abrindo = true;
        p.vez = VEZ.fetch_add(1, Ordering::AcqRel) + 1;
        let vez = p.vez;
        let foi = std::thread::Builder::new().name("matrix-executar-ler".into()).spawn(move || responder(vez, Volta::Entendeu(executar::entender(&texto, &Lugares::do_windows()), admin)));
        if foi.is_err() {
            p.abrindo = false;
        }
        p.recado.clear();
        p.repintar();
    });
}

fn chegaram() {
    for (vez, v) in std::mem::take(&mut *CHEGARAM.lock().unwrap_or_else(|e| e.into_inner())) {
        let Some((atual, texto, tela)) = com(|p| (p.vez, p.campo.texto(), p.tela)) else { return };
        // O que abriu, abriu, mesmo que se tenha escrito outra coisa depois.
        if vez != atual && !matches!(v, Volta::Abriu(_)) {
            continue;
        }
        match v {
            Volta::Sugestoes(l) => {
                com(|p| {
                    (p.linhas, p.foco) = (l, None);
                    p.repintar();
                });
            }
            Volta::Entendeu(None, _) => dizer(format!("O Windows não achou “{}”", texto.trim())),
            Volta::Entendeu(Some(a), admin) => levar(a, admin, texto, tela, vez),
            // Se o programa ainda não veio, a frente é de quem a tinha: some a janela, e o Windows a daria ao Matrix.
            Volta::Abriu(Ok(())) => fechar(),
            Volta::Abriu(Err(e)) => dizer(e.into()),
        }
    }
}

fn dizer(s: String) {
    com(|p| {
        p.abrindo = false;
        p.recado = s;
        p.repintar();
    });
}

fn levar(a: Alvo, admin: bool, texto: String, tela: isize, vez: u64) {
    if let Alvo::Pasta(p) = &a {
        // Nos arquivos do Matrix; sem a barra à vista, quem abre é o Explorer.
        if let Some(ancora) = crate::barra_console::ancora_dos_arquivos(tela) {
            let volta = com(|p| p.volta).unwrap_or(0);
            sumir();
            if crate::arquivos::abrir_em(crate::barra_console::Ancora { volta, ..ancora }, p) {
                let _ = std::thread::Builder::new().name("matrix-executar-anotar".into()).spawn(move || executar::anotar(&texto));
                return;
            }
        }
    }
    if !cfg!(test) {
        preparar_a_vinda(&a, tela);
    }
    let foi = std::thread::Builder::new().name("matrix-executar-abrir".into()).spawn(move || {
        let r = executar::abrir(&a, admin, tela, &Lugares::do_windows().casa);
        if r.is_ok() {
            executar::anotar(&texto);
        }
        responder(vez, Volta::Abriu(r));
    });
    if foi.is_err() {
        dizer("Não deu para abrir agora".into());
    }
}

/// O que se abre vem para a frente, e o Matrix não a toma de volta: foi a pessoa quem pediu.
fn preparar_a_vinda(a: &Alvo, tela: isize) {
    crate::saida_da_pessoa::gesto();
    crate::mouse_controle::abrindo();
    if !crate::mouse_controle::LIVRE.load(Ordering::Acquire) {
        crate::saida_da_pessoa::sair();
    }
    if let Alvo::Programa { caminho, .. } = a {
        let exe = caminho.to_string_lossy().to_lowercase();
        let nome = caminho.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        crate::encaixe::nascer_em(exe.clone(), tela, false);
        crate::alternar::garantir(crate::alternar::Esperado::App { exe, nome }, crate::teclas::painel());
    }
}

impl Painel {
    unsafe fn novo(tela: isize, volta: usize) -> windows::core::Result<Painel> {
        let k = crate::vidro_solto::regua(tela);
        let tamanho = (LARGURA * k, (TITULO + CAMPO + 8. + LINHA * LINHAS as f32 + RODAPE) * k);
        let s = Solto::novo(&Feitio { classe: w!("matrix-executar"), titulo: w!("Executar"), procedimento: Some(procedimento), sem_frente: false }, tela, tamanho, ALTO)?;
        let mut p = Painel {
            s,
            tela,
            campo: Campo::default(),
            escrito: String::new(),
            inicio: 0,
            linhas: Vec::new(),
            foco: None,
            sobre: None,
            apertou: None,
            recado: String::new(),
            vez: VEZ.load(Ordering::Acquire),
            abrindo: false,
            pedidos: None,
            metade: 0,
            controle: crate::mouse_controle::controle_em_uso(),
            volta,
            aberto_em: Instant::now(),
        };
        p.repintar();
        Ok(p)
    }

    fn k(&self) -> f32 {
        self.s.k
    }
    fn quadro_do_campo(&self) -> Rect {
        let k = self.k();
        rect(16. * k, TITULO * k, self.s.lugar().w - 32. * k, CAMPO * k)
    }
    /// Onde as letras ficam, dentro do campo.
    fn letras(&self) -> Rect {
        self.quadro_do_campo().inset(12. * self.k(), 0.)
    }
    fn linha(&self, i: usize) -> Rect {
        let k = self.k();
        rect(16. * k, (TITULO + CAMPO + 8. + LINHA * i as f32) * k, self.s.lugar().w - 32. * k, LINHA * k)
    }

    /// Pede as sugestões para o que está escrito.
    fn pedir(&mut self) {
        self.vez = VEZ.fetch_add(1, Ordering::AcqRel) + 1;
        self.abrindo = false;
        if let Some(t) = &self.pedidos {
            let _ = t.send((self.vez, self.escrito.clone()));
        }
    }

    /// O texto mudou pela mão da pessoa.
    fn mudou(&mut self) {
        self.escrito = self.campo.texto();
        self.foco = None;
        self.recado.clear();
        self.pedir();
        self.repintar();
    }

    fn escrever(&mut self, c: u16) {
        // Uma letra fora do plano básico vem em duas metades.
        if (0xD800..0xDC00).contains(&c) {
            self.metade = c;
            return;
        }
        let par = [std::mem::take(&mut self.metade), c];
        let Some(Ok(c)) = char::decode_utf16(par.into_iter().filter(|c| *c != 0)).last() else { return };
        match c {
            '\u{8}' => self.campo.apagar(-1, false),
            '\u{7f}' => self.campo.apagar(-1, true),
            c if c.is_control() => return,
            c => self.campo.por(c.encode_utf8(&mut [0; 4])),
        }
        self.mudou();
    }

    /// As setas põem a sugestão no campo; de volta acima da primeira, o que se tinha escrito.
    fn andar(&mut self, dy: i32) {
        let n = self.linhas.len() as i32;
        let i = (self.foco.map_or(-1, |f| f as i32) + dy).rem_euclid(n + 1);
        // -1 e n são o campo.
        self.foco = (n > 0 && i < n).then_some(i as usize);
        self.por_a_escolhida();
    }

    fn por_a_escolhida(&mut self) {
        let s = self.foco.map_or(&self.escrito, |i| &self.linhas[i]);
        self.campo = Campo::com(s);
        self.campo.ir(usize::MAX, false);
        self.recado.clear();
        self.repintar();
    }

    /// A letra debaixo deste ponto da folha.
    fn letra_em(&self, x: f32) -> usize {
        let x = x - self.letras().x;
        let t = self.campo.texto();
        let resto: Vec<char> = t.chars().skip(self.inicio).collect();
        let (mut a, mut b) = (0, resto.len());
        while a < b {
            let m = (a + b) / 2;
            // Passou do meio da letra, o cursor vai para depois dela.
            let ate = |n: usize| largura(self.s.fontes.normal, &resto[..n].iter().collect::<String>());
            if (ate(m) + ate(m + 1)) / 2. < x {
                a = m + 1;
            } else {
                b = m;
            }
        }
        self.inicio + a
    }

    /// O cursor está sempre à vista.
    fn acertar_inicio(&mut self) {
        let (cabe, c) = (self.letras().w - 2. * self.k(), self.campo.cursor());
        self.inicio = self.inicio.min(c);
        let letras: Vec<char> = self.campo.ate(c).chars().collect();
        let sobra = |de: usize| largura(self.s.fontes.normal, &letras[de..].iter().collect::<String>()) > cabe;
        if sobra(self.inicio) {
            let (mut a, mut b) = (self.inicio, c);
            while a < b {
                let m = (a + b) / 2;
                if sobra(m) {
                    a = m + 1;
                } else {
                    b = m;
                }
            }
            self.inicio = a;
        }
        if largura(self.s.fontes.normal, &self.campo.texto()) <= cabe {
            self.inicio = 0;
        }
    }

    fn em(&self, p: (f32, f32)) -> Option<Onde> {
        let p = self.s.na_folha(p);
        if dentro(&self.quadro_do_campo(), p) {
            return Some(Onde::Campo);
        }
        (0..self.linhas.len()).find(|i| dentro(&self.linha(*i), p)).map(Onde::Linha)
    }

    fn repintar(&mut self) {
        self.acertar_inicio();
        let (s, k) = (&self.s, self.k());
        let (w, h) = (s.lugar().w, s.lugar().h);
        let (texto, fraco) = (s.cores.texto, s.cores.fraco);
        let (quadro, letras) = (self.quadro_do_campo(), self.letras());
        let f = s.fontes.normal;
        let vista: String = self.campo.texto().chars().skip(self.inicio).take(600).collect();
        let x_de = |n: usize| {
            let t: String = vista.chars().take(n.saturating_sub(self.inicio)).collect();
            (letras.x + largura(f, &t)).min(letras.right())
        };
        let (a, b) = self.campo.escolha();
        let feito = s.pintar(|p| {
            letra(p, f, "Executar", rect(20. * k, 2. * k, w - 40. * k, TITULO * k), texto);
            p.fill(quadro, 10. * k, Color::BLACK.alpha(0.28));
            p.stroke(quadro, 10. * k, (1.2 * k).max(1.), s.cores.acento.alpha(0.7));
            if a != b {
                let (xa, xb) = (x_de(a), x_de(b));
                p.fill(rect(xa, quadro.y + 9. * k, xb - xa, quadro.h - 18. * k), 3. * k, s.cores.acento.alpha(0.4));
            }
            if vista.is_empty() {
                letra(p, f, "Um programa, uma pasta ou um endereço", letras, fraco);
            }
            letra(p, f, &vista, letras, texto);
            let xc = x_de(self.campo.cursor());
            p.fill(rect(xc.round(), quadro.y + 10. * k, (1.6 * k).round().max(1.), quadro.h - 20. * k), 0., texto);
            for (i, l) in self.linhas.iter().enumerate() {
                letra(p, f, l, self.linha(i).inset(12. * k, 0.), if self.foco == Some(i) { texto } else { texto.alpha(0.78) });
            }
            let pe = match self.recado.as_str() {
                "" if self.abrindo => "Abrindo…",
                "" if self.controle => "A: abrir   Y: teclado   B: voltar",
                "" => "Enter: abrir   Ctrl+Shift+Enter: como administrador   Esc: voltar",
                r => r,
            };
            letra(p, s.fontes.pequena, pe, rect(20. * k, h - RODAPE * k, w - 40. * k, (RODAPE - 6.) * k), if self.recado.is_empty() { fraco } else { texto });
        });
        if let Err(e) = feito {
            eprintln!("executar: não pintou ({e})");
        }
        let foco = self.foco.map(|i| self.linha(i).inset(0., 1. * k));
        let sobre = match self.sobre {
            Some(Onde::Linha(i)) if i < self.linhas.len() && self.foco != Some(i) => Some(self.linha(i).inset(0., 1. * k)),
            _ => None,
        };
        self.s.acender(sobre, foco);
    }

    fn tecla(&mut self, vk: VIRTUAL_KEY, ctrl: bool, shift: bool) {
        self.controle = false;
        match vk {
            VK_LEFT => self.campo.andar(-1, shift, ctrl),
            VK_RIGHT => self.campo.andar(1, shift, ctrl),
            VK_HOME => self.campo.ir(0, shift),
            VK_END => self.campo.ir(usize::MAX, shift),
            VK_UP => return self.andar(-1),
            VK_DOWN => return self.andar(1),
            // Tab completa com a primeira, e uma pasta já mostra o que há dentro.
            VK_TAB if !self.linhas.is_empty() => {
                self.foco = self.foco.or(Some(0));
                self.por_a_escolhida();
                return self.mudou();
            }
            // Shift+Delete numa sugestão a tira do histórico.
            VK_DELETE if shift && self.foco.is_some() => {
                let s = self.linhas.remove(self.foco.take().unwrap_or(0));
                self.por_a_escolhida();
                let _ = std::thread::Builder::new().name("matrix-executar-anotar".into()).spawn(move || executar::esquecer(&s));
                return;
            }
            VK_DELETE => {
                self.campo.apagar(1, ctrl);
                return self.mudou();
            }
            VK_A if ctrl => self.campo.tudo(),
            _ => return,
        }
        self.repintar();
    }
}

/// Ctrl+C, X e V. Fora do empréstimo do painel: a área de transferência pode mandar mensagens.
unsafe fn copiar_e_colar(h: HWND, vk: VIRTUAL_KEY) {
    if vk == VK_V {
        if let Some(t) = crate::copiados::texto_da_area(h) {
            com(|p| {
                p.campo.por(&t);
                p.mudou();
            });
        }
        return;
    }
    let s = com(|p| p.campo.escolhido()).unwrap_or_default();
    if !s.is_empty() && crate::copiados::por_texto(h, &s) && vk == VK_X {
        com(|p| {
            p.campo.por("");
            p.mudou();
        });
    }
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_HOTKEY if atalho(h, wp.0) => {}
        // Enquanto abre, a frente já é do que se abriu.
        WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => {
            if com(|p| p.abrindo) != Some(true) {
                sumir();
            }
            return DefWindowProcW(h, m, wp, lp);
        }
        WM_CLOSE => fechar(),
        _ if !aberto() && matches!(m, WM_KEYDOWN | WM_CHAR | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | CHEGOU) => {}
        WM_CHAR => {
            com(|p| p.escrever(wp.0 as u16));
        }
        WM_KEYDOWN => {
            let baixa = |k: VIRTUAL_KEY| GetKeyState(k.0 as i32) < 0;
            let (ctrl, shift) = (baixa(VK_CONTROL), baixa(VK_SHIFT));
            match VIRTUAL_KEY(wp.0 as u16) {
                VK_ESCAPE => fechar(),
                // Presa desde antes, não abre de novo.
                VK_RETURN if lp.0 >> 30 & 1 == 0 => executar_ja(ctrl && shift),
                vk @ (VK_C | VK_X | VK_V) if ctrl => copiar_e_colar(h, vk),
                vk => {
                    com(|p| p.tecla(vk, ctrl, shift));
                }
            }
        }
        WM_MOUSEMOVE => {
            com(|p| {
                let onde = ponto(lp);
                if p.apertou == Some(Onde::Campo) && wp.0 & 1 != 0 {
                    let i = p.letra_em(p.s.na_folha(onde).0);
                    p.campo.ir(i, true);
                    return p.repintar();
                }
                let sobre = p.em(onde);
                if sobre != p.sobre {
                    p.sobre = sobre;
                    p.repintar();
                    p.s.avisar_saida();
                }
            });
        }
        SAIU => {
            com(|p| {
                p.sobre = None;
                p.repintar();
            });
        }
        WM_LBUTTONDOWN => {
            com(|p| {
                p.apertou = p.em(ponto(lp));
                if p.apertou == Some(Onde::Campo) {
                    let i = p.letra_em(p.s.na_folha(ponto(lp)).0);
                    p.campo.ir(i, wp.0 & 4 != 0);
                    p.repintar();
                }
            });
        }
        WM_LBUTTONUP => {
            let foi = com(|p| {
                let Some(Onde::Linha(i)) = p.apertou.take().filter(|a| p.em(ponto(lp)) == Some(*a)) else { return false };
                p.foco = Some(i);
                p.por_a_escolhida();
                true
            });
            if foi == Some(true) {
                executar_ja(false);
            }
        }
        CHEGOU => chegaram(),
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

#[cfg(test)]
#[path = "executar_vidro_testes.rs"]
mod testes;

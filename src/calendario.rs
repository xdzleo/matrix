//! O CALENDÁRIO, que abre no relógio da barra: um mês em vidro, com o dia de hoje marcado. Só mostra: não há
//! conta, compromisso nem nada lido fora daqui.
//!
//! A SEMANA COMEÇA no dia da configuração regional do Windows, com o que a pessoa mudou nela. Aberto, ele
//! dorme até a meia-noite, quando o hoje muda de lugar. Perdeu a frente, fechou.
use crate::barra_console::Ancora;
use crate::painel_vidro::{avisar_ao_sair, dentro, desfazer, devolver, ponto, tomar, Casca, Planta};
use crate::smooth::cores::Color;
use crate::smooth::{rect, Rect};
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SAIU: u32 = 0x02A3;
const RELOGIO_DO_FIM: usize = 0x5673;
const RELOGIO_DO_DIA: usize = 0x5674;
const FOLGA_DA_FRENTE: Duration = Duration::from_millis(900);

/// As medidas, nas unidades da barra.
const LARGURA: f32 = 364.;
const MARGEM: f32 = 14.;
const TOPO: f32 = 46.;
const SEMANA: f32 = 26.;
const DIA: f32 = 42.;
const RODAPE: f32 = 38.;
const ALTO: f32 = TOPO + SEMANA + DIA * 6. + RODAPE;

/// Os anos que o calendário do Windows tem.
const ANOS: std::ops::RangeInclusive<i32> = 1601..=9999;
const MESES: [&str; 12] = ["Janeiro", "Fevereiro", "Março", "Abril", "Maio", "Junho", "Julho", "Agosto", "Setembro", "Outubro", "Novembro", "Dezembro"];
/// De segunda a domingo, a ordem em que o Windows conta.
const DIAS: [&str; 7] = ["Segunda-feira", "Terça-feira", "Quarta-feira", "Quinta-feira", "Sexta-feira", "Sábado", "Domingo"];

static ABERTO: AtomicUsize = AtomicUsize::new(0);

/* ---------------- os dias ---------------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Data {
    pub ano: i32,
    /// De 1 a 12.
    pub mes: i32,
    pub dia: i32,
}

impl Data {
    pub fn hoje() -> Data {
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        Data { ano: t.wYear as i32, mes: t.wMonth as i32, dia: t.wDay as i32 }
    }
    /// Quantos dias há desde 1/1/1970, pela conta de Howard Hinnant (`days_from_civil`, domínio público).
    fn numero(self) -> i32 {
        let a = if self.mes <= 2 { self.ano - 1 } else { self.ano };
        let era = a.div_euclid(400);
        let no_era = a - era * 400;
        let no_ano = (153 * (self.mes + if self.mes > 2 { -3 } else { 9 }) + 2) / 5 + self.dia - 1;
        era * 146_097 + no_era * 365 + no_era / 4 - no_era / 100 + no_ano - 719_468
    }
    fn do_numero(n: i32) -> Data {
        let z = n + 719_468;
        let era = z.div_euclid(146_097);
        let d = z - era * 146_097;
        let a = (d - d / 1460 + d / 36_524 - d / 146_096) / 365;
        let no_ano = d - (365 * a + a / 4 - a / 100);
        let m = (5 * no_ano + 2) / 153;
        let mes = if m < 10 { m + 3 } else { m - 9 };
        Data { ano: a + era * 400 + i32::from(mes <= 2), mes, dia: no_ano - (153 * m + 2) / 5 + 1 }
    }
    /// 0 é segunda.
    fn na_semana(self) -> i32 {
        (self.numero() + 3).rem_euclid(7)
    }
    /// Outro mês, com o dia que couber nele. Fora dos anos do Windows, fica onde está.
    fn meses(self, passo: i32) -> Data {
        let n = self.ano * 12 + self.mes - 1 + passo;
        let (ano, mes) = (n.div_euclid(12), n.rem_euclid(12) + 1);
        if !ANOS.contains(&ano) {
            return self;
        }
        Data { ano, mes, dia: self.dia.min(dias_no_mes(ano, mes)) }
    }
    fn dias(self, passo: i32) -> Data {
        let d = Data::do_numero(self.numero() + passo);
        if ANOS.contains(&d.ano) { d } else { self }
    }
    /// "Segunda-feira, 28 de dezembro de 2026".
    pub fn por_extenso(self) -> String {
        format!("{}, {} de {} de {}", DIAS[self.na_semana() as usize], self.dia, MESES[self.mes as usize - 1].to_lowercase(), self.ano)
    }
}

fn dias_no_mes(ano: i32, mes: i32) -> i32 {
    match mes {
        2 if ano % 4 == 0 && (ano % 100 != 0 || ano % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// O primeiro dia da grade de seis semanas do mês de `d`.
fn comeco(d: Data, primeiro: i32) -> Data {
    let um = Data { dia: 1, ..d };
    Data::do_numero(um.numero() - (um.na_semana() - primeiro).rem_euclid(7))
}

/// O dia em que a semana começa para esta pessoa: 0 é segunda, 6 é domingo.
fn primeiro_da_semana() -> i32 {
    const LOCALE_IFIRSTDAYOFWEEK: u32 = 0x100C;
    const LOCALE_RETURN_NUMBER: u32 = 0x2000_0000;
    let mut v = [0u16; 2];
    // Sem nome de região: a da pessoa, com o que ela mudou nas Configurações.
    let n = unsafe { windows::Win32::Globalization::GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK | LOCALE_RETURN_NUMBER, Some(&mut v)) };
    if n == 0 || v[0] > 6 { 6 } else { v[0] as i32 }
}

/* ---------------- o painel ---------------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Onde {
    /// As setas: quantos meses cada uma anda.
    Anda(i32),
    /// O lugar na grade.
    Dia(usize),
    Hoje,
}

/// Tudo o que se vê.
#[derive(Clone, Debug, PartialEq)]
struct Cena {
    visto: Data,
    hoje: Data,
    controle: bool,
}

struct Painel {
    c: Casca,
    /// O mês à vista, e o dia em que o controle está.
    visto: Data,
    hoje: Data,
    primeiro: i32,
    sobre: Option<Onde>,
    apertou: Option<Onde>,
    controle: bool,
    pintada: Option<Cena>,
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

/// Esta janela é a do calendário aberto? De qualquer thread.
pub fn e_ele(h: usize) -> bool {
    h != 0 && ABERTO.load(Ordering::Acquire) == h
}

/// Abre acima do relógio; se estava aberto, fecha. `false`: sem o compositor não há painel.
pub fn abrir(ancora: Ancora) -> bool {
    if aberto() {
        fechar();
        return true;
    }
    encerrar();
    let p = match unsafe { Painel::novo(ancora) } {
        Ok(p) => p,
        Err(e) => {
            eprintln!("calendário: não montou ({e})");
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
        esperar_a_meia_noite(h);
    }
    true
}

unsafe fn esperar_a_meia_noite(h: HWND) {
    let t = windows::Win32::System::SystemInformation::GetLocalTime();
    let passou = (t.wHour as u32 * 60 + t.wMinute as u32) * 60 + t.wSecond as u32;
    SetTimer(h, RELOGIO_DO_DIA, (86_400 - passou) * 1000 + 500, None);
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
        p.c.sair(RELOGIO_DO_FIM);
        (p.c.hwnd, p.volta)
    });
    if r.is_none() {
        // No meio de outra coisa: `vigiar` fecha na próxima volta.
        ABERTO.store(era, Ordering::Release);
    }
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

impl Painel {
    unsafe fn novo(ancora: Ancora) -> Result<Painel> {
        let volta = ancora.volta;
        let planta = Planta { largura: LARGURA, altura: ALTO, classe: w!("matrix-calendario"), titulo: w!("Calendário do Matrix"), ouvir: Some(procedimento) };
        let hoje = Data::hoje();
        let mut p = Painel {
            c: Casca::nova(ancora, &planta)?,
            visto: hoje,
            hoje,
            primeiro: primeiro_da_semana(),
            sobre: None,
            apertou: None,
            controle: crate::mouse_controle::controle_em_uso(),
            pintada: None,
            volta,
            aberto_em: Instant::now(),
        };
        p.repintar();
        Ok(p)
    }

    fn lugar(&self) -> Rect {
        self.c.lugar(ALTO)
    }

    /// Onde fica cada coisa, na folha.
    fn quadro(&self, o: Onde) -> Rect {
        let k = self.c.k;
        let r = match o {
            Onde::Anda(-1) => rect(MARGEM, 8., 30., 30.),
            Onde::Anda(1) => rect(MARGEM + 158., 8., 30., 30.),
            Onde::Anda(-12) => rect(LARGURA - MARGEM - 122., 8., 30., 30.),
            Onde::Anda(_) => rect(LARGURA - MARGEM - 30., 8., 30., 30.),
            Onde::Dia(i) => rect(MARGEM + Self::COLUNA * (i % 7) as f32, TOPO + SEMANA + DIA * (i / 7) as f32, Self::COLUNA, DIA).inset(2., 2.),
            Onde::Hoje => rect(MARGEM - 4., ALTO - RODAPE + 3., LARGURA - 2. * MARGEM + 8., RODAPE - 9.),
        };
        rect(r.x * k, r.y * k, r.w * k, r.h * k)
    }
    const COLUNA: f32 = (LARGURA - 2. * MARGEM) / 7.;

    fn em(&self, p: (f32, f32)) -> Option<Onde> {
        let l = self.lugar();
        let p = (p.0 - l.x, p.1 - l.y);
        [-1, 1, -12, 12].map(Onde::Anda).into_iter().chain([Onde::Hoje]).chain((0..42).map(Onde::Dia)).find(|o| dentro(&self.quadro(*o), p))
    }

    fn acender(&mut self) {
        let l = self.lugar();
        let na_janela = |r: Rect| rect(r.x + l.x, r.y + l.y, r.w, r.h);
        let sobre = self.sobre.filter(|_| !self.controle).map(|o| na_janela(self.quadro(o)));
        let foco = self.controle.then(|| {
            let i = self.visto.numero() - comeco(self.visto, self.primeiro).numero();
            na_janela(self.quadro(Onde::Dia(i as usize)))
        });
        self.c.acender(sobre, foco);
    }

    fn repintar(&mut self) {
        let cena = Cena { visto: if self.controle { self.visto } else { Data { dia: 1, ..self.visto } }, hoje: self.hoje, controle: self.controle };
        if self.pintada.as_ref() != Some(&cena) || self.c.folha.stale() {
            match self.pintar() {
                Ok(()) => self.pintada = Some(cena),
                Err(e) => eprintln!("calendário: não pintou ({e})"),
            }
        }
        self.acender();
    }

    fn pintar(&self) -> Result<()> {
        let (c, k, l) = (&self.c, self.c.k, self.lugar());
        let (cores, f) = (c.ancora.cores, &c.fontes);
        let (seta_e, seta_d) = ("\u{E76B}", "\u{E76C}");
        c.pintar(l, |p| {
            for (n, s) in [(-1, seta_e), (1, seta_d), (-12, seta_e), (12, seta_d)] {
                c.letra(p, f.sinal, s, self.quadro(Onde::Anda(n)), cores.fraco, true);
            }
            let entre = |a: i32, b: i32| {
                let (a, b) = (self.quadro(Onde::Anda(a)), self.quadro(Onde::Anda(b)));
                rect(a.right(), a.y, b.x - a.right(), a.h)
            };
            c.letra(p, f.normal, MESES[self.visto.mes as usize - 1], entre(-1, 1), cores.texto, true);
            c.letra(p, f.normal, &self.visto.ano.to_string(), entre(-12, 12), cores.texto, true);
            for i in 0..7 {
                let d = DIAS[(self.primeiro as usize + i) % 7];
                let q = self.quadro(Onde::Dia(i));
                c.letra(p, f.pequena, &d.chars().take(3).collect::<String>(), rect(q.x, TOPO * k, q.w, SEMANA * k), cores.fraco, true);
            }
            let de = comeco(self.visto, self.primeiro).numero();
            for i in 0..42 {
                let d = Data::do_numero(de + i as i32);
                let q = self.quadro(Onde::Dia(i));
                let hoje = d == self.hoje;
                if hoje {
                    let lado = q.h.min(q.w) - 4. * k;
                    p.fill(q.center(lado, lado), lado / 2., cores.acento);
                }
                let cor = match () {
                    _ if hoje => Color::BLACK.alpha(0.9),
                    _ if d.mes != self.visto.mes => cores.texto.alpha(0.34),
                    _ => cores.texto,
                };
                c.letra(p, f.normal, &d.dia.to_string(), q, cor, true);
            }
            let q = self.quadro(Onde::Hoje);
            let pe = if self.controle { "LB/RB: mês   LT/RT: ano   A: hoje   B: voltar".to_string() } else { self.hoje.por_extenso() };
            c.letra(p, f.pequena, &pe, q, cores.texto.alpha(0.75), true);
        })
    }

    fn ir(&mut self, d: Data) {
        self.visto = d;
        self.repintar();
    }

    fn usar(&mut self, o: Onde) {
        match o {
            Onde::Anda(n) => self.ir(self.visto.meses(n)),
            // Um dia do mês vizinho leva para ele.
            Onde::Dia(i) => self.ir(Data::do_numero(comeco(self.visto, self.primeiro).numero() + i as i32)),
            Onde::Hoje => self.ir(self.hoje),
        }
    }
}

/* ---------------- o controle, o mouse e o teclado ---------------- */

/// Um botão do controle com o calendário aberto.
pub fn entrada(kind: crate::input::Kind) {
    use crate::input::{Direction, Kind};
    crate::mouse_controle::anotar_uso();
    crate::barra_console::marcar_controle();
    let fecha = com(|p| {
        p.controle = true;
        let v = p.visto;
        match kind {
            Kind::Move(Direction::Left) => p.ir(v.dias(-1)),
            Kind::Move(Direction::Right) => p.ir(v.dias(1)),
            Kind::Move(Direction::Up) => p.ir(v.dias(-7)),
            Kind::Move(Direction::Down) => p.ir(v.dias(7)),
            Kind::TabPrev => p.ir(v.meses(-1)),
            Kind::TabNext => p.ir(v.meses(1)),
            Kind::FilterPrev | Kind::Pagina(false) => p.ir(v.meses(-12)),
            Kind::FilterNext | Kind::Pagina(true) => p.ir(v.meses(12)),
            Kind::Accept => p.usar(Onde::Hoje),
            Kind::Back => return true,
            _ => {}
        }
        false
    });
    if fecha == Some(true) {
        fechar();
    }
}

fn tecla(p: &mut Painel, k: VIRTUAL_KEY, ctrl: bool) -> bool {
    let v = p.visto;
    p.controle = true;
    match k {
        VK_LEFT => p.ir(v.dias(-1)),
        VK_RIGHT => p.ir(v.dias(1)),
        VK_UP => p.ir(v.dias(-7)),
        VK_DOWN => p.ir(v.dias(7)),
        VK_PRIOR => p.ir(v.meses(if ctrl { -12 } else { -1 })),
        VK_NEXT => p.ir(v.meses(if ctrl { 12 } else { 1 })),
        VK_HOME | VK_RETURN | VK_SPACE => p.usar(Onde::Hoje),
        VK_ESCAPE => return true,
        _ => {}
    }
    false
}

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
            let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
            if com(|p| tecla(p, VIRTUAL_KEY(wp.0 as u16), ctrl)) == Some(true) {
                fechar();
            }
        }
        WM_MOUSEMOVE => {
            com(|p| {
                let sobre = p.em(ponto(lp));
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
            com(|p| p.apertou = p.em(ponto(lp)));
        }
        WM_LBUTTONUP => {
            let fora = com(|p| {
                let (onde, apertou) = (ponto(lp), p.apertou.take());
                p.controle = false;
                // Só vale o que desceu e subiu no mesmo lugar. A sombra também é da janela, e conta como fora.
                match p.em(onde).filter(|o| Some(*o) == apertou) {
                    Some(o) => p.usar(o),
                    None => return apertou.is_none() && !dentro(&p.lugar(), onde),
                }
                false
            });
            if fora == Some(true) {
                fechar();
            }
        }
        WM_MOUSEWHEEL => {
            let passo = -((wp.0 >> 16) as u16 as i16 as i32).signum();
            com(|p| {
                p.controle = false;
                p.ir(p.visto.meses(passo));
            });
        }
        // A meia-noite, ou o relógio do Windows acertado: o hoje é outro.
        WM_TIMECHANGE => {
            com(|p| {
                p.hoje = Data::hoje();
                p.repintar();
            });
            esperar_a_meia_noite(h);
        }
        WM_TIMER if wp.0 == RELOGIO_DO_DIA => {
            com(|p| {
                p.hoje = Data::hoje();
                p.repintar();
            });
            esperar_a_meia_noite(h);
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

#[cfg(test)]
#[path = "calendario_testes.rs"]
mod tests;

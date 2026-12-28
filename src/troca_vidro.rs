//! O ALT+TAB EM VIDRO: cada janela aberta num cartão, com a imagem dela ao vivo. Aqui só se desenha e se ouve o
//! mouse; a lista, a escolhida e a troca são de `teclas`, que nem espera por este vidro.
//!
//! A IMAGEM É DO WINDOWS (`smooth::miniaturas`): nenhum ponto dela passa por aqui. A minimizada não tem imagem:
//! fica o ícone.
use crate::smooth::miniaturas::Thumbs;
use crate::smooth::{rect, Rect};
use crate::teclas::{self, Sessao};
use crate::vidro_solto::{dentro, icone, letra, ponto, Feitio, Solto, SAIU};
use crate::smooth::cores::{rgb, Color};
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const RELOGIO_DO_FIM: usize = 0x5680;
const CHEGOU_ICONE: u32 = WM_APP + 0x53;
/// As medidas, nas unidades da barra.
const MARGEM: f32 = 18.;
const ENTRE: f32 = 12.;
const TITULO: f32 = 36.;
const BEIRA: f32 = 8.;
const ICONE: f32 = 22.;
const FOTO: f32 = 190.;
/// Quanto da tela o vidro pode ocupar.
const LARGO: f32 = 0.88;
const ALTO: f32 = 0.84;

static ABERTO: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Cartao {
    tudo: Rect,
    foto: Rect,
    x: Rect,
}

/// Os cartões em fileiras, cada um com a forma da janela dele, e o tamanho do vidro. Muitas janelas: a foto
/// encolhe até caberem todas.
fn arrumar(formas: &[f32], tela: (f32, f32), k: f32) -> ((f32, f32), Vec<Cartao>) {
    let (cabe_w, cabe_h) = (tela.0 * LARGO - 2. * MARGEM * k, tela.1 * ALTO - 2. * MARGEM * k);
    let (vao, titulo, beira) = (ENTRE * k, TITULO * k, BEIRA * k);
    let mut foto = FOTO * k;
    loop {
        let largura = |f: f32| (foto * f.clamp(0.6, 2.2)).max(110. * k).min(cabe_w - 2. * beira) + 2. * beira;
        let mut fileiras: Vec<(usize, usize, f32)> = Vec::new();
        for (i, f) in formas.iter().enumerate() {
            let w = largura(*f);
            match fileiras.last_mut() {
                Some(u) if u.2 + vao + w <= cabe_w => (u.1, u.2) = (i + 1, u.2 + vao + w),
                _ => fileiras.push((i, i + 1, w)),
            }
        }
        let alto = titulo + foto + beira;
        let h = alto * fileiras.len() as f32 + vao * fileiras.len().saturating_sub(1) as f32;
        if h > cabe_h && foto > 24. * k {
            foto *= 0.92;
            continue;
        }
        let w = fileiras.iter().map(|f| f.2).fold(0., f32::max);
        let mut v = Vec::with_capacity(formas.len());
        for (n, (de, ate, fw)) in fileiras.into_iter().enumerate() {
            let mut x = MARGEM * k + (w - fw) / 2.;
            let y = MARGEM * k + (alto + vao) * n as f32;
            for f in &formas[de..ate] {
                let cw = largura(*f);
                let tudo = rect(x.round(), y.round(), cw.round(), alto.round());
                v.push(Cartao { tudo, foto: rect(tudo.x + beira, tudo.y + titulo, tudo.w - 2. * beira, tudo.h - titulo - beira), x: rect(tudo.right() - titulo, tudo.y, titulo, titulo) });
                x += cw + vao;
            }
        }
        return ((w + 2. * MARGEM * k, h + 2. * MARGEM * k), v);
    }
}

/// O cartão de cima ou de baixo mais perto; na ponta, dá a volta.
fn vizinho(v: &[Cartao], i: usize, dy: i32) -> usize {
    let Some(de) = v.get(i).map(|c| c.tudo) else { return i };
    let mut ys: Vec<f32> = v.iter().map(|c| c.tudo.y).collect();
    ys.dedup();
    let f = ys.iter().position(|y| *y == de.y).unwrap_or(0) as i32;
    let y = ys[(f + dy).rem_euclid(ys.len() as i32) as usize];
    let longe = |c: &Cartao| (c.tudo.cx() - de.cx()).abs();
    v.iter().enumerate().filter(|(_, c)| c.tudo.y == y).min_by(|a, b| longe(a.1).total_cmp(&longe(b.1))).map_or(i, |(n, _)| n)
}

/// A largura pela altura da janela; a minimizada não diz a dela.
unsafe fn forma(h: usize) -> f32 {
    let h = HWND(h as *mut _);
    let mut r = RECT::default();
    if IsIconic(h).as_bool() || GetWindowRect(h, &mut r).is_err() || r.bottom <= r.top {
        return 1.3;
    }
    (r.right - r.left) as f32 / (r.bottom - r.top) as f32
}

struct Vidro {
    s: Solto,
    minis: Thumbs,
    sessao: Sessao,
    cartoes: Vec<Cartao>,
    /// O cartão com o cursor, e se é no X.
    sobre: Option<(usize, bool)>,
    apertou: Option<(usize, bool)>,
    /// O que está pintado: cada título e cada ícone, e o cartão com o X à vista.
    pintado: Option<(Vec<(usize, String, isize)>, Option<(usize, bool)>)>,
}

thread_local! {
    static VIDRO: RefCell<Option<Vidro>> = const { RefCell::new(None) };
}

fn com<T>(f: impl FnOnce(&mut Vidro) -> T) -> Option<T> {
    VIDRO.with(|p| p.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn aberto() -> bool {
    ABERTO.load(Ordering::Acquire) != 0
}

/// Um ícone lido chegou (de outra thread).
pub fn chegou_icone() {
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), CHEGOU_ICONE, WPARAM(0), LPARAM(0));
        }
    }
}

/// A thread das teclas pediu o vidro.
pub fn abrir() {
    // O Alt pode ter sido solto enquanto o laço estava ocupado.
    let Some(s) = teclas::sessao() else { return };
    encerrar();
    let vez = s.vez;
    match unsafe { Vidro::novo(s) } {
        Ok(v) => {
            let h = v.s.hwnd;
            VIDRO.with(|c| *c.borrow_mut() = Some(v));
            ABERTO.store(h.0 as usize, Ordering::Release);
            teclas::abriu(vez);
            unsafe {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            com(|v| {
                v.fotos();
                v.s.entrar();
            });
            if teclas::diag() {
                eprintln!("diag teclas: vidro na tela {:.1} ms depois do aperto", teclas::desde_o_aperto());
            }
        }
        Err(e) => {
            eprintln!("Alt+Tab: o vidro não montou ({e})");
            teclas::falhou(vez);
        }
    }
}

/// A escolhida ou a lista mudou.
pub fn mudou() {
    let Some(s) = teclas::sessao() else { return };
    com(|v| unsafe {
        if s.vez != v.sessao.vez {
            return;
        }
        let outra_lista = s.lista.len() != v.sessao.lista.len();
        v.sessao = s;
        if outra_lista {
            (v.sobre, v.apertou) = (None, None);
            let tamanho = v.arrumar();
            v.s.medir(tamanho, 0.);
            v.fotos();
            v.repintar();
        }
        v.acender();
    });
}

/// As setas para cima e para baixo.
pub fn subir(dy: i32) {
    if let Some(i) = com(|v| vizinho(&v.cartoes, v.sessao.i, dy)) {
        teclas::vai(i);
    }
}

pub fn fechar() {
    if ABERTO.swap(0, Ordering::AcqRel) != 0 {
        com(|v| {
            // As imagens não sabem sumir aos poucos junto com o vidro: saem já.
            v.minis.release();
            v.s.sair(RELOGIO_DO_FIM);
        });
    }
}

/// Solta tudo. A janela sai fora do empréstimo: o Windows a chama ao destruí-la.
fn encerrar() {
    ABERTO.store(0, Ordering::Release);
    if let Some(mut v) = VIDRO.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take())) {
        let h = v.s.hwnd;
        v.minis.release();
        drop(v);
        unsafe {
            let _ = DestroyWindow(h);
        }
        crate::vidro_solto::devolver_memoria();
    }
}

pub fn destruir() {
    encerrar();
}

/// Os botões do controle, para quem abriu pelo teclado e pegou o controle.
pub fn entrada(kind: crate::input::Kind) {
    use crate::input::{Direction, Kind};
    match kind {
        Kind::Move(Direction::Left) | Kind::TabPrev => teclas::anda(-1),
        Kind::Move(Direction::Right) | Kind::TabNext => teclas::anda(1),
        Kind::Move(Direction::Up) => subir(-1),
        Kind::Move(Direction::Down) => subir(1),
        Kind::Accept => {
            if let Some(i) = com(|v| v.sessao.i) {
                teclas::clicou(i);
            }
        }
        Kind::Back => teclas::desiste(),
        _ => {}
    }
}

impl Vidro {
    unsafe fn novo(sessao: Sessao) -> windows::core::Result<Vidro> {
        let tela = crate::monitors::rect_of_id(sessao.tela).ok_or(windows::core::Error::from(E_INVALIDARG))?;
        let k = crate::vidro_solto::regua(sessao.tela);
        let formas: Vec<f32> = sessao.lista.iter().map(|j| forma(j.hwnd)).collect();
        let (tamanho, cartoes) = arrumar(&formas, ((tela.right - tela.left) as f32, (tela.bottom - tela.top) as f32), k);
        let s = Solto::novo(&Feitio { classe: w!("matrix-troca"), titulo: w!("Troca de janela do Matrix"), procedimento: Some(procedimento), sem_frente: true }, sessao.tela, tamanho, 0.)?;
        let mut v = Vidro { minis: Thumbs::new(s.hwnd.0 as isize), s, sessao, cartoes, sobre: None, apertou: None, pintado: None };
        v.repintar();
        v.acender();
        Ok(v)
    }

    unsafe fn arrumar(&mut self) -> (f32, f32) {
        let formas: Vec<f32> = self.sessao.lista.iter().map(|j| forma(j.hwnd)).collect();
        let t = self.s.tela;
        let (tamanho, cartoes) = arrumar(&formas, ((t.right - t.left) as f32, (t.bottom - t.top) as f32), self.s.k);
        self.cartoes = cartoes;
        tamanho
    }

    /// As imagens nos lugares delas.
    fn fotos(&mut self) {
        let lista: Vec<(isize, Rect)> = self
            .cartoes
            .iter()
            .zip(&self.sessao.lista)
            .filter(|(_, j)| !unsafe { IsIconic(HWND(j.hwnd as *mut _)) }.as_bool())
            .map(|(c, j)| (j.hwnd as isize, self.s.na_janela(c.foto)))
            .collect();
        self.minis.show(&lista, 7. * self.s.k);
    }

    fn acender(&mut self) {
        let sobre = self.sobre.and_then(|(i, _)| self.cartoes.get(i)).map(|c| c.tudo);
        let foco = self.cartoes.get(self.sessao.i).map(|c| c.tudo);
        self.s.acender(sobre.filter(|s| Some(*s) != foco), foco);
    }

    fn repintar(&mut self) {
        let k = self.s.k;
        let lado = (ICONE * k).round() as i32;
        let grande = (56. * k).round() as i32;
        let cena: Vec<(usize, String, isize)> = self
            .sessao
            .lista
            .iter()
            .map(|j| {
                crate::barra_icones::pedir(&j.icone, &[lado, grande]);
                (j.hwnd, j.titulo.clone(), crate::barra_icones::pegar(&j.icone, lado).map_or(0, |b| b.0 as isize))
            })
            .collect();
        if self.pintado.as_ref().is_some_and(|p| p.0 == cena && p.1 == self.sobre) && !self.s.folha.stale() {
            return;
        }
        let (cartoes, s, sobre) = (&self.cartoes, &self.s, self.sobre);
        let feito = s.pintar(|p| {
            for (n, (c, (h, titulo, bitmap))) in cartoes.iter().zip(&cena).enumerate() {
                let i = lado as f32;
                let ic = rect((c.tudo.x + BEIRA * k).round(), (c.tudo.y + (TITULO * k - i) / 2.).round(), i, i);
                icone(p, s.fontes.normal, *bitmap, titulo, ic, s.cores.texto);
                let com_x = sobre.is_some_and(|s| s.0 == n);
                let fim = if com_x { c.x.x } else { c.tudo.right() - BEIRA * k };
                let x = ic.right() + 8. * k;
                letra(p, s.fontes.normal, titulo, rect(x, c.tudo.y, fim - x, TITULO * k), s.cores.texto);
                if com_x {
                    if sobre == Some((n, true)) {
                        p.fill(c.x.inset(5. * k, 5. * k), 8. * k, rgb(0xc42b1c));
                    }
                    // O sinal de fechar da fonte do Windows.
                    if let Some(b) = crate::barra_vidro::escrever(s.fontes.sinal, "\u{E8BB}", c.x.w as i32, c.x.h as i32, Color::WHITE, true) {
                        p.image_at(&b, c.x.x, c.x.y);
                    }
                }
                if unsafe { IsIconic(HWND(*h as *mut _)) }.as_bool() {
                    p.fill(c.foto, 7. * k, Color::WHITE.alpha(0.05));
                    let g = (grande as f32).min(c.foto.h);
                    let maior = crate::barra_icones::pegar(&self.sessao.lista[n].icone, grande).map_or(0, |b| b.0 as isize);
                    icone(p, s.fontes.normal, maior, titulo, c.foto.center(g, g), s.cores.texto);
                }
            }
        });
        match feito {
            Ok(()) => self.pintado = Some((cena, sobre)),
            Err(e) => eprintln!("Alt+Tab: não pintou ({e})"),
        }
    }

    /// O cartão neste ponto da janela, e se é no X dele.
    fn em(&self, p: (f32, f32)) -> Option<(usize, bool)> {
        let p = self.s.na_folha(p);
        self.cartoes.iter().position(|c| dentro(&c.tudo, p)).map(|i| (i, dentro(&self.cartoes[i].x, p)))
    }
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            com(|v| {
                let sobre = v.em(ponto(lp));
                if sobre != v.sobre {
                    v.sobre = sobre;
                    v.acender();
                    v.repintar();
                    v.s.avisar_saida();
                }
            });
        }
        SAIU => {
            com(|v| {
                v.sobre = None;
                v.acender();
                v.repintar();
            });
        }
        WM_LBUTTONDOWN => {
            com(|v| v.apertou = v.em(ponto(lp)));
        }
        // Só vale o que desceu e subiu no mesmo lugar.
        WM_LBUTTONUP if aberto() => match com(|v| v.apertou.take().filter(|a| v.em(ponto(lp)) == Some(*a))).flatten() {
            Some((i, true)) => teclas::fecha(i),
            Some((i, false)) => teclas::clicou(i),
            None => {}
        },
        WM_MBUTTONUP if aberto() => {
            if let Some((i, _)) = com(|v| v.em(ponto(lp))).flatten() {
                teclas::fecha(i);
            }
        }
        WM_MOUSEWHEEL => teclas::anda(-((wp.0 >> 16) as u16 as i16 as i32).signum()),
        CHEGOU_ICONE => {
            com(Vidro::repintar);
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
#[path = "troca_vidro_testes.rs"]
mod testes;

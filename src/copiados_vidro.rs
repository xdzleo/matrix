//! A LISTA DO QUE FOI COPIADO, em vidro (Win+V). Quem guarda e quem cola é `copiados`; aqui se escolhe.
//!
//! A frente vem para cá enquanto se escolhe, porque as teclas são daqui, e volta à janela de onde se veio antes
//! de colar. Fechada, a janela e os desenhos somem da memória.
use crate::copiados::{self, Copiado};
use crate::smooth::cores::{rgb, Color};
use crate::smooth::{rect, Rect};
use crate::vidro_solto::{atalho, dentro, devolver_frente, letra, letra_assim, ponto, tomar_frente, Feitio, Solto, FOLGA_DA_FRENTE, SAIU};
use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{ScreenToClient, DT_EDITCONTROL, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const RELOGIO_DO_FIM: usize = 0x5681;
const CHEGOU: u32 = WM_APP + 0x54;
/// As medidas, nas unidades da barra.
const LARGURA: f32 = 460.;
const TITULO: f32 = 50.;
const LINHA: f32 = 78.;
const RODAPE: f32 = 38.;
const LINHAS: usize = 6;
const BOTAO: f32 = 34.;
const FIXAR: &str = "\u{E718}";
const FIXADO: &str = "\u{E841}";
const FECHAR: &str = "\u{E8BB}";

static ABERTO: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Onde {
    Item(usize),
    Fixar(usize),
    Apagar(usize),
    Tudo,
}

struct Painel {
    s: Solto,
    /// O que se digitou para achar, e a metade de uma letra que o Windows manda em duas.
    busca: String,
    meia: u16,
    lista: Vec<Copiado>,
    foco: usize,
    topo: usize,
    sobre: Option<Onde>,
    apertou: Option<Onde>,
    recado: &'static str,
    /// Aberto ou usado com o controle: o rodapé fala dos botões dele.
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

/// Uma cópia nova foi guardada (de outra thread).
pub fn chegou() {
    let h = ABERTO.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), CHEGOU, WPARAM(0), LPARAM(0));
        }
    }
}

/// O Win+V: abre na tela em que se está; aberto, fecha.
pub fn abrir() {
    if aberto() {
        return fechar();
    }
    encerrar();
    let t = Instant::now();
    let volta = unsafe { GetForegroundWindow() }.0 as usize;
    let p = match unsafe { Painel::novo(crate::teclas::onde().0 as isize, volta) } {
        Ok(p) => p,
        Err(e) => {
            eprintln!("copiados: o painel não montou ({e})");
            return crate::teclas::devolver_atalho(crate::teclas::WIN_V);
        }
    };
    let h = p.s.hwnd;
    PAINEL.with(|c| *c.borrow_mut() = Some(p));
    ABERTO.store(h.0 as usize, Ordering::Release);
    // Fora do empréstimo: o Windows responde a estes chamando a janela.
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        com(|p| p.s.entrar());
        tomar_frente(h);
    }
    copiados::ler_as_imagens();
    if crate::teclas::diag() {
        eprintln!("diag copiados: aberto em {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    }
}

/// Fecha e devolve a frente a quem estava com ela.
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
    let r = com(|p| {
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
    if h != 0 && unsafe { GetForegroundWindow() }.0 as usize != h && com(|p| p.aberto_em.elapsed() > FOLGA_DA_FRENTE).unwrap_or(false) {
        fechar();
    }
}

pub fn destruir() {
    ABERTO.store(0, Ordering::Release);
    encerrar();
}

/// Os botões do controle.
pub fn entrada(kind: crate::input::Kind) {
    use crate::input::{Direction, Kind};
    com(|p| p.controle = true);
    match kind {
        Kind::Move(Direction::Up) => drop(com(|p| p.andar(-1))),
        Kind::Move(Direction::Down) => drop(com(|p| p.andar(1))),
        Kind::TabPrev => drop(com(|p| p.andar(-(LINHAS as i32)))),
        Kind::TabNext => drop(com(|p| p.andar(LINHAS as i32))),
        Kind::Accept => usar(com(|p| Onde::Item(p.foco))),
        Kind::Alternate => usar(com(|p| Onde::Apagar(p.foco))),
        Kind::Search => usar(com(|p| Onde::Fixar(p.foco))),
        Kind::Menu => colar_so_o_texto(),
        Kind::Back => fechar(),
        _ => {}
    }
}

/// De uma imagem, cola o texto que há nela.
fn colar_so_o_texto() {
    let c = com(|p| p.lista.get(p.foco).filter(|c| c.texto_da_imagem().is_some()).map(|c| (c.id, p.volta))).flatten();
    if let Some((id, volta)) = c {
        fechar();
        copiados::colar_texto(id, volta);
    }
}

/// O clique, a tecla ou o botão.
fn usar(o: Option<Onde>) {
    let Some(o) = o else { return };
    let id = |i: usize| com(|p| p.lista.get(i).map(|c| c.id)).flatten();
    match o {
        Onde::Item(i) => {
            if let Some(id) = id(i) {
                let volta = com(|p| p.volta).unwrap_or(0);
                fechar();
                copiados::colar(id, volta);
            }
        }
        Onde::Fixar(i) => {
            if let Some(id) = id(i) {
                let deu = copiados::fixar(id);
                com(|p| p.recado = if deu { "" } else { "Já há fixados demais: solte um antes" });
                com(Painel::reler);
            }
        }
        Onde::Apagar(i) => {
            if let Some(id) = id(i) {
                copiados::apagar(id);
                com(Painel::reler);
            }
        }
        Onde::Tudo => {
            copiados::apagar_tudo();
            com(Painel::reler);
        }
    }
}

/// A linha `n` à vista, na folha.
fn linha(w: f32, n: usize, k: f32) -> Rect {
    rect(10. * k, (TITULO + LINHA * n as f32) * k, w - 20. * k, (LINHA - 6.) * k)
}

/// O botão `qual` da linha: 0 apaga, 1 fixa.
fn botao(l: Rect, qual: usize, k: f32) -> Rect {
    let b = BOTAO * k;
    rect(l.right() - (qual as f32 + 1.) * b - 4. * k, l.y + (l.h - b) / 2., b, b)
}

impl Painel {
    unsafe fn novo(tela: isize, volta: usize) -> windows::core::Result<Painel> {
        let k = crate::vidro_solto::regua(tela);
        let tamanho = (LARGURA * k, (TITULO + LINHA * LINHAS as f32 + RODAPE) * k);
        let s = Solto::novo(&Feitio { classe: w!("matrix-copiados"), titulo: w!("O que foi copiado"), procedimento: Some(procedimento), sem_frente: false }, tela, tamanho, 0.)?;
        let mut p = Painel { s, busca: String::new(), meia: 0, lista: copiados::lista(), foco: 0, topo: 0, sobre: None, apertou: None, recado: "", controle: crate::mouse_controle::controle_em_uso(), volta, aberto_em: Instant::now() };
        p.repintar();
        Ok(p)
    }

    fn reler(&mut self) {
        // O foco segue a mesma cópia; se ela saiu, fica no lugar dela a que veio depois.
        let id = self.lista.get(self.foco).map(|c| c.id);
        self.lista = self.achados();
        self.foco = self.lista.iter().position(|c| Some(c.id) == id).unwrap_or(self.foco).min(self.lista.len().saturating_sub(1));
        self.sobre = None;
        self.a_vista_o_foco();
        self.repintar();
    }

    fn achados(&self) -> Vec<Copiado> {
        let mut v = copiados::lista();
        let b = copiados::simples(&self.busca);
        v.retain(|c| c.tem(&b));
        v
    }

    /// Cada letra digitada aperta a busca; a tecla de apagar tira uma.
    fn escrever(&mut self, u: u16) {
        let meia = std::mem::take(&mut self.meia);
        match u {
            8 => drop(self.busca.pop()),
            0xD800..=0xDBFF => return self.meia = u,
            _ => {
                let v = if (0xDC00..=0xDFFF).contains(&u) { vec![meia, u] } else { vec![u] };
                let Some(Ok(c)) = char::decode_utf16(v).next() else { return };
                if c.is_control() || self.busca.chars().count() >= 60 || c == ' ' && self.busca.is_empty() {
                    return;
                }
                self.busca.push(c);
            }
        }
        self.buscar();
    }
    fn buscar(&mut self) {
        self.recado = "";
        self.lista = self.achados();
        (self.foco, self.topo, self.sobre) = (0, 0, None);
        self.repintar();
    }

    fn andar(&mut self, dy: i32) {
        self.foco = (self.foco as i32 + dy).clamp(0, self.lista.len().saturating_sub(1) as i32) as usize;
        self.recado = "";
        self.a_vista_o_foco();
        self.repintar();
    }

    fn a_vista_o_foco(&mut self) {
        self.topo = self.topo.clamp((self.foco + 1).saturating_sub(LINHAS), self.foco).min(self.lista.len().saturating_sub(LINHAS));
    }

    fn rolar(&mut self, passo: i32) {
        self.topo = (self.topo as i32 + passo).clamp(0, self.lista.len().saturating_sub(LINHAS) as i32) as usize;
    }

    fn a_vista(&self) -> std::ops::Range<usize> {
        self.topo..(self.topo + LINHAS).min(self.lista.len())
    }

    fn botao_de_tudo(&self) -> Rect {
        let k = self.s.k;
        rect(self.s.lugar().w - 186. * k, 10. * k, 172. * k, 30. * k)
    }

    /// "Apagar tudo" leva até o que a busca esconde: no meio de uma, não aparece.
    fn pode_tudo(&self) -> bool {
        !self.lista.is_empty() && self.busca.is_empty()
    }

    /// O ponto, na janela.
    fn em(&self, p: (f32, f32)) -> Option<Onde> {
        let (p, w, k) = (self.s.na_folha(p), self.s.lugar().w, self.s.k);
        if self.pode_tudo() && dentro(&self.botao_de_tudo(), p) {
            return Some(Onde::Tudo);
        }
        let i = self.a_vista().find(|i| dentro(&linha(w, i - self.topo, k), p))?;
        let l = linha(w, i - self.topo, k);
        Some(match () {
            _ if dentro(&botao(l, 0, k), p) => Onde::Apagar(i),
            _ if dentro(&botao(l, 1, k), p) => Onde::Fixar(i),
            _ => Onde::Item(i),
        })
    }

    fn quadro(&self, o: Onde) -> Option<Rect> {
        let (w, k) = (self.s.lugar().w, self.s.k);
        let l = |i: usize| self.a_vista().contains(&i).then(|| linha(w, i - self.topo, k));
        match o {
            Onde::Tudo => Some(self.botao_de_tudo()),
            Onde::Item(i) => l(i),
            Onde::Apagar(i) => l(i).map(|l| botao(l, 0, k)),
            Onde::Fixar(i) => l(i).map(|l| botao(l, 1, k)),
        }
    }

    fn acender(&mut self) {
        let foco = self.quadro(Onde::Item(self.foco)).filter(|_| !self.lista.is_empty());
        let sobre = self.sobre.and_then(|o| self.quadro(o)).filter(|r| Some(*r) != foco);
        self.s.acender(sobre, foco);
    }

    fn repintar(&mut self) {
        let (s, k) = (&self.s, self.s.k);
        let (w, h) = (s.lugar().w, s.lugar().h);
        let (texto, fraco) = (s.cores.texto, s.cores.fraco);
        let ha = !self.lista.is_empty();
        let fixos = self.lista.iter().filter(|c| c.fixo).count();
        let tudo = self.botao_de_tudo();
        let feito = s.pintar(|p| {
            let sinal = |qual: &str, r: Rect, cor: Color| {
                if let Some(b) = crate::barra_vidro::escrever(s.fontes.sinal_maior, qual, r.w as i32, r.h as i32, cor, true) {
                    p.image_at(&b, r.x.round(), r.y.round());
                }
            };
            let titulo = if self.busca.is_empty() { "O que foi copiado".to_string() } else { format!("Buscar: {}▏", self.busca) };
            letra(p, s.fontes.normal, &titulo, rect(20. * k, 4. * k, w * 0.5, TITULO * k), texto);
            if ha && !self.busca.is_empty() {
                // A busca aberta toma o lugar do botão.
            } else if ha {
                p.fill(tudo, 9. * k, Color::WHITE.alpha(0.07));
                let nome = if fixos == 0 || fixos == self.lista.len() { "Apagar tudo" } else { "Apagar os não fixados" };
                if let Some(b) = crate::barra_vidro::escrever(s.fontes.pequena, nome, tudo.w as i32, tudo.h as i32, texto, true) {
                    p.image_at(&b, tudo.x.round(), tudo.y.round());
                }
            } else {
                let diz = if self.busca.is_empty() { "Nada guardado ainda.\nO que você copiar aparece aqui, até o Matrix fechar." } else { "Nada do que foi copiado tem isso." };
                letra_assim(p, s.fontes.normal, diz, rect(20. * k, (TITULO + 12.) * k, w - 40. * k, 80. * k), fraco, DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL);
            }
            for i in self.a_vista() {
                let (c, l) = (&self.lista[i], linha(w, i - self.topo, k));
                p.fill(l, 12. * k, Color::WHITE.alpha(0.045));
                let fim = botao(l, 1, k).x - 8. * k;
                let x = l.x + 14. * k;
                match &c.mostra.mini {
                    Some((mw, mh, pontos)) => {
                        let foto = rect(x, l.y + 7. * k, 200. * k, l.h - 14. * k);
                        // Encostada à esquerda, e nunca maior do que é.
                        let z = (foto.w / *mw as f32).min(foto.h / *mh as f32).min(k.max(1.));
                        let (fw, fh) = (*mw as f32 * z, *mh as f32 * z);
                        p.points_fit((*mw, *mh, pontos), rect(foto.x, foto.y + (foto.h - fh) / 2., fw, fh), 1.);
                        let tx = foto.x + fw + 14. * k;
                        match c.texto_da_imagem() {
                            None => letra(p, s.fontes.pequena, &c.mostra.detalhe, rect(tx, l.y, fim - tx, l.h), fraco),
                            // O começo do texto que há nela, em duas linhas.
                            Some(t) => {
                                let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
                                letra_assim(p, s.fontes.pequena, &t, rect(tx, l.y + 8. * k, fim - tx, 36. * k), texto, DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL);
                                letra(p, s.fontes.pequena, &c.mostra.detalhe, rect(tx, l.y + 49. * k, fim - tx, 18. * k), fraco);
                            }
                        }
                    }
                    None => {
                        letra_assim(p, s.fontes.normal, &c.mostra.texto, rect(x, l.y + 8. * k, fim - x, 40. * k), texto, DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL);
                        letra(p, s.fontes.pequena, &c.mostra.detalhe, rect(x, l.y + 49. * k, fim - x, 18. * k), fraco);
                    }
                }
                let aceso = i == self.foco || matches!(self.sobre, Some(Onde::Item(n) | Onde::Apagar(n) | Onde::Fixar(n)) if n == i);
                if c.fixo || aceso {
                    sinal(if c.fixo { FIXADO } else { FIXAR }, botao(l, 1, k), if c.fixo { s.cores.acento } else { texto });
                }
                if aceso {
                    sinal(FECHAR, botao(l, 0, k), if self.sobre == Some(Onde::Apagar(i)) { rgb(0xff6b60) } else { texto });
                }
            }
            if self.lista.len() > LINHAS {
                let alto = LINHA * LINHAS as f32 * k;
                let pega = (alto * LINHAS as f32 / self.lista.len() as f32).max(24. * k);
                let y = TITULO * k + (alto - pega) * self.topo as f32 / (self.lista.len() - LINHAS) as f32;
                p.fill(rect(w - 7. * k, y, 3. * k, pega), 1.5 * k, Color::WHITE.alpha(0.3));
            }
            let com_texto = self.lista.get(self.foco).is_some_and(|c| c.texto_da_imagem().is_some());
            let pe = match self.recado {
                "" if !ha && self.busca.is_empty() => "Senhas dos gerenciadores não são guardadas",
                "" if self.controle && com_texto => "A: colar   Menu: colar o texto   Y: fixar   X: apagar",
                "" if self.controle => "A: colar   Y: fixar   X: apagar   B: voltar",
                "" if !ha => "Esc: limpar a busca",
                "" if com_texto => "Enter: colar   F3: colar o texto   F2: fixar   Del: apagar",
                "" => "Digite para achar   Enter: colar   F2: fixar   Del: apagar",
                r => r,
            };
            letra(p, s.fontes.pequena, pe, rect(20. * k, h - RODAPE * k, w - 110. * k, (RODAPE - 6.) * k), fraco);
            if ha {
                letra_assim(p, s.fontes.pequena, &format!("{} de {}", self.foco + 1, self.lista.len()), rect(w - 100. * k, h - RODAPE * k, 80. * k, (RODAPE - 6.) * k), fraco, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
            }
        });
        if let Err(e) = feito {
            eprintln!("copiados: não pintou ({e})");
        }
        self.acender();
    }
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_HOTKEY if atalho(h, wp.0) => {}
        WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => {
            sumir();
            return DefWindowProcW(h, m, wp, lp);
        }
        WM_CLOSE => fechar(),
        _ if !aberto() && matches!(m, WM_KEYDOWN | WM_CHAR | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_MOUSEWHEEL) => {}
        WM_CHAR => drop(com(|p| p.escrever(wp.0 as u16))),
        WM_KEYDOWN => {
            let repetida = lp.0 >> 30 & 1 == 1;
            com(|p| p.controle = false);
            let foco = || com(|p| p.foco);
            let andar = |n: i32| {
                com(|p| p.andar(n));
            };
            match VIRTUAL_KEY(wp.0 as u16) {
                VK_UP => andar(-1),
                VK_DOWN => andar(1),
                VK_PRIOR => andar(-(LINHAS as i32)),
                VK_NEXT => andar(LINHAS as i32),
                VK_HOME => andar(-10_000),
                VK_END => andar(10_000),
                // O primeiro limpa a busca; o segundo fecha.
                VK_ESCAPE => {
                    let limpou = com(|p| {
                        let ha = !p.busca.is_empty();
                        if ha {
                            p.busca.clear();
                            p.buscar();
                        }
                        ha
                    });
                    if limpou != Some(true) {
                        fechar();
                    }
                }
                VK_RETURN if !repetida => usar(foco().map(Onde::Item)),
                VK_DELETE if !repetida => usar(foco().map(Onde::Apagar)),
                VK_F2 if !repetida => usar(foco().map(Onde::Fixar)),
                VK_F3 if !repetida => colar_so_o_texto(),
                _ => {}
            }
        }
        WM_MOUSEMOVE => {
            com(|p| {
                let sobre = p.em(ponto(lp));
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
            com(|p| p.apertou = p.em(ponto(lp)));
        }
        // Só vale o que desceu e subiu no mesmo lugar.
        WM_LBUTTONUP => usar(com(|p| p.apertou.take().filter(|a| p.em(ponto(lp)) == Some(*a))).flatten()),
        WM_MOUSEWHEEL => {
            // O lugar vem na tela, e não na janela.
            let mut onde = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: (lp.0 >> 16 & 0xffff) as i16 as i32 };
            let _ = ScreenToClient(h, &mut onde);
            com(|p| {
                p.rolar(-((wp.0 >> 16) as u16 as i16 as i32).signum());
                p.sobre = p.em((onde.x as f32, onde.y as f32));
                p.repintar();
            });
        }
        CHEGOU => {
            com(Painel::reler);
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
#[path = "copiados_vidro_testes.rs"]
mod testes;

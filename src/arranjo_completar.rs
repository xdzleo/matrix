//! O RESTO DO ARRANJO: soltou uma janela num pedaço da paleta, e os pedaços que sobraram perguntam quem
//! vai para eles, um de cada vez, com as outras janelas abertas em miniatura ao vivo.
//!
//! NÃO PRENDE NINGUÉM: Esc, o B, um clique no vazio ou qualquer outra janela na frente encerra, e o que já foi
//! arrumado fica. Pedaço que já tem uma janela encaixada à vista não pergunta. Sem outra janela para
//! oferecer, nada aparece.
//!
//! NA THREAD DO ARRASTO (`arrasto`), que já tem o compositor. Quem move as janelas é `encaixe`.
use crate::arranjo::{self, Arranjo};
use crate::barra_vidro::{compositor, escrever, largura, movimento, Cores, Fontes, Gota, ALTURA};
use crate::smooth::cores::Color;
use crate::smooth::gfx::Layer;
use crate::smooth::miniaturas::Thumbs;
use crate::smooth::pincel::Bitmap;
use crate::smooth::vidro::{Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

/// Mais que isto num pedaço só, e as miniaturas não dizem mais nada.
const MAXIMO: usize = 9;
const RELOGIO_DAS_FOTOS: usize = 0x5681;
/// A frente é pedida ao Windows, e chega depois: até lá, não ter a frente não é ter perdido.
const FOLGA_DA_FRENTE: Duration = Duration::from_millis(900);

struct Opcao {
    h: isize,
    titulo: String,
    icone: Option<Rc<Bitmap>>,
    /// Minimizada, o Windows não tem o que mostrar dela: fica o ícone.
    foto: bool,
}

struct Escolha {
    hwnd: HWND,
    _alvo: DesktopWindowTarget,
    vidro: Glass,
    folha: Layer,
    gota: Gota,
    minis: Thumbs,
    fontes: Fontes,
    cores: Cores,
    k: f32,
    livre: RECT,
    /// Os pedaços que faltam; o primeiro é o que está perguntando.
    faltam: Vec<RECT>,
    opcoes: Vec<Opcao>,
    /// Onde está cada cartão, na nossa janela.
    cartoes: Vec<Rect>,
    foco: Option<usize>,
    aberta_em: Instant,
    teve_a_frente: bool,
}

/// A janela da pergunta, para as outras threads (0 fechada).
static NA_TELA: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static ESCOLHA: RefCell<Option<Escolha>> = const { RefCell::new(None) };
    static CLASSE: Cell<bool> = const { Cell::new(false) };
}

fn com<T>(f: impl FnOnce(&mut Escolha) -> T) -> Option<T> {
    ESCOLHA.with(|p| p.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn aberta() -> bool {
    ESCOLHA.with(|p| p.try_borrow().map_or(true, |p| p.is_some()))
}

/// Esta janela é a da pergunta? De qualquer thread.
pub fn e_ela(h: usize) -> bool {
    h != 0 && NA_TELA.load(Ordering::Acquire) == h
}

/// A janela `posta` foi para a `zona` deste arranjo: pergunta pelos outros pedaços.
pub unsafe fn oferecer(tela: &crate::encaixe::Tela, k: f32, a: Arranjo, zona: usize, posta: HWND, cores: Cores) {
    fechar();
    let ocupadas = crate::encaixe::ocupadas(tela, posta);
    let faltam = arranjo::vazias(tela.livre, a, zona, &ocupadas.iter().map(|o| o.1).collect::<Vec<_>>());
    if faltam.is_empty() {
        return;
    }
    let fora: Vec<isize> = ocupadas.iter().map(|o| o.0).chain([posta.0 as isize]).collect();
    let opcoes: Vec<Opcao> = crate::encaixe::que_encaixam(&fora)
        .into_iter()
        .map(|j| Opcao { h: j.hwnd as isize, foto: !IsIconic(HWND(j.hwnd as *mut _)).as_bool(), icone: icone(&j.icone), titulo: j.titulo })
        .collect();
    if opcoes.is_empty() {
        return;
    }
    match Escolha::nova(tela.livre, k, faltam, opcoes, cores) {
        Ok(e) => {
            let h = e.hwnd;
            ESCOLHA.with(|c| *c.borrow_mut() = Some(e));
            NA_TELA.store(h.0 as usize, Ordering::Release);
            perguntar();
            // Fora do empréstimo: o Windows responde a este chamando a janela.
            pedir_a_frente(h);
            // A folga conta daqui: o Windows pode demorar para responder ao pedido.
            com(|e| e.aberta_em = Instant::now());
        }
        // Sem o vidro não há pergunta: a janela solta já foi para o lugar.
        Err(e) => eprintln!("arranjos: a escolha não montou ({e})"),
    }
}

/// Na área separada dos testes ninguém pode ter a frente, e o Windows segura cada pedido por 2 s antes de
/// recusar (medido também sem nada do Matrix): lá não se pede.
unsafe fn pedir_a_frente(h: HWND) {
    if !cfg!(test) {
        crate::barra_console::tomar_frente(h);
    }
}

fn icone(chave: &str) -> Option<Rc<Bitmap>> {
    let (lado, mut p) = crate::alternar::icone_do_programa(chave.strip_prefix("app-icone:")?)?;
    // O cache dos ícones guarda RGBA sem o alfa multiplicado; o vidro quer BGRA multiplicado.
    for c in p.chunks_exact_mut(4) {
        let a = c[3] as u32;
        let m = |v: u8| ((v as u32 * a + 127) / 255) as u8;
        (c[0], c[1], c[2]) = (m(c[2]), m(c[1]), m(c[0]));
    }
    Some(Bitmap::new(lado, lado, p))
}

/// Mostra a pergunta no pedaço da vez, ou encerra se não há mais o que perguntar.
fn perguntar() {
    let acabou = com(|e| {
        e.opcoes.retain(|o| unsafe { IsWindow(HWND(o.h as *mut _)) }.as_bool());
        if e.faltam.is_empty() || e.opcoes.is_empty() {
            return true;
        }
        e.montar();
        false
    });
    if acabou == Some(true) {
        fechar();
    }
}

pub fn fechar() {
    // A janela sai fora do empréstimo: o Windows a chama ao destruí-la.
    if let Some(e) = ESCOLHA.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take())) {
        let h = e.hwnd;
        NA_TELA.store(0, Ordering::Release);
        let mut e = e;
        e.minis.show(&[], 0.);
        unsafe { e.fontes.soltar() };
        drop(e);
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

/// Chamada pela thread do arrasto enquanto está aberta: a frente pode ter ido embora sem aviso.
pub fn vigiar() {
    let perdeu = com(|e| {
        let frente = unsafe { GetForegroundWindow() } == e.hwnd;
        e.teve_a_frente |= frente;
        !frente && (e.teve_a_frente || e.aberta_em.elapsed() > FOLGA_DA_FRENTE)
    });
    if perdeu == Some(true) {
        fechar();
    }
}

fn escolher(i: usize) {
    let escolhida = com(|e| {
        if i >= e.opcoes.len().min(MAXIMO) || e.faltam.is_empty() {
            return None;
        }
        let (o, lugar) = (e.opcoes.remove(i), e.faltam.remove(0));
        e.foco = None;
        // Sobrou pergunta: a frente continua aqui. Senão, ela vai para a escolhida.
        Some((o.h, lugar, e.faltam.is_empty() || e.opcoes.is_empty()))
    });
    let Some((h, lugar, ultima)) = escolhida.flatten() else { return };
    crate::saida_da_pessoa::arrumou(h as usize);
    crate::encaixe::encaixar_atras(h as usize, lugar);
    if ultima && !cfg!(test) {
        unsafe {
            // Ainda temos a frente, e só por isso o Windows deixa passá-la.
            let _ = SetForegroundWindow(HWND(h as *mut _));
        }
    }
    perguntar();
}

impl Escolha {
    unsafe fn nova(livre: RECT, k: f32, faltam: Vec<RECT>, opcoes: Vec<Opcao>, cores: Cores) -> Result<Escolha> {
        let gfx = compositor().ok_or(Error::from(E_FAIL))?;
        let instancia = GetModuleHandleW(None)?;
        let classe = w!("matrix-arranjo-escolha");
        if !CLASSE.replace(true) {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: classe, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
        }
        let r = faltam[0];
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let hwnd = CreateWindowExW(ex, classe, w!("Escolher a janela deste pedaço"), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, instancia, None)?;
        crate::iniciar::enfeitar(hwnd);
        let area = ((livre.right - livre.left) as f32, (livre.bottom - livre.top) as f32);
        let feito = (|| {
            let c = &gfx.compositor;
            let alvo = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)?;
            let raiz = c.CreateContainerVisual()?;
            alvo.SetRoot(&raiz)?;
            let vidro = Glass::new(&gfx, area)?;
            let v = cores.vidro;
            let paleta = Palette { tint: (v.tint.0.alpha(0.5), v.tint.1.alpha(0.66)), ..v };
            let fundo = if crate::barra_vidro::sem_transparencia() { Backdrop::Solid } else { Backdrop::Live };
            vidro.style(&GlassStyle::new(&gfx, fundo, k, 0.8)?, &paleta)?;
            raiz.Children()?.InsertAtTop(&vidro.root)?;
            let a = cores.acento;
            let gota = Gota::nova(&gfx, area, 12. * k, a.alpha(0.2), a, (2. * k).round().max(1.))?;
            let folha = gfx.layer()?;
            let filhos = vidro.content.Children()?;
            filhos.InsertAtTop(&gota.visual)?;
            filhos.InsertAtTop(&folha.visual)?;
            Ok((alvo, vidro, folha, gota))
        })();
        let (_alvo, vidro, folha, gota) = feito.inspect_err(|_: &Error| {
            let _ = DestroyWindow(hwnd);
        })?;
        let mut fontes = Fontes::default();
        fontes.acertar((k * ALTURA).round() as i32);
        Ok(Escolha { hwnd, _alvo, vidro, folha, gota, minis: Thumbs::new(hwnd.0 as isize), fontes, cores, k, livre, faltam, opcoes, cartoes: Vec::new(), foco: None, aberta_em: Instant::now(), teve_a_frente: false })
    }

    fn vidro_em(&self) -> Rect {
        let (r, f) = (self.faltam[0], (6. * self.k).round());
        rect(0., 0., (r.right - r.left) as f32, (r.bottom - r.top) as f32).inset(f, f)
    }

    /// A parte do cartão que é da imagem.
    fn imagem(&self, c: &Rect) -> Rect {
        let m = 8. * self.k;
        rect(c.x + m, c.y + m, c.w - 2. * m, c.h - 2. * m - (arranjo::NOME * self.k).round())
    }

    fn montar(&mut self) {
        let r = self.faltam[0];
        self.minis.show(&[], 0.);
        let _ = self.gota.sumir(&movimento());
        let v = self.vidro_em();
        let titulo = (44. * self.k).round();
        let m = (12. * self.k).round();
        let dentro = rect(v.x + m, v.y + titulo, v.w - 2. * m, v.h - titulo - m);
        self.cartoes = arranjo::cartoes(dentro, self.opcoes.len().min(MAXIMO), self.k);
        // O pedaço com teclado ou controle já começa com um aceso.
        if self.foco.is_none() && crate::mouse_controle::controle_em_uso() {
            self.foco = Some(0);
        }
        if let Err(e) = self.pintar(v, titulo) {
            eprintln!("arranjos: a escolha não pintou ({e})");
        }
        let _ = self.vidro.move_to(Shape { rect: v, radius: 16. * self.k }, None);
        unsafe {
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        let t = movimento().popover();
        let _ = self.vidro.pop_in((v.cx(), v.cy()), t);
        self.acender();
        // As miniaturas são do Windows e não crescem com o vidro: entram quando ele assentou.
        unsafe { SetTimer(self.hwnd, RELOGIO_DAS_FOTOS, t.as_millis() as u32, None) };
    }

    fn pintar(&self, v: Rect, titulo: f32) -> Result<()> {
        let (k, cores) = (self.k, &self.cores);
        let (w, h) = ((self.livre.right - self.livre.left) as f32, (self.livre.bottom - self.livre.top) as f32);
        let sobram = self.opcoes.len() - self.cartoes.len();
        self.folha.paint(w, h, 1., |t| {
            let largo = (v.w - 32. * k) as i32;
            let texto = "Qual janela fica aqui?";
            if let Some(b) = escrever(self.fontes.normal, texto, largo, titulo as i32, cores.texto, false) {
                t.image_at(&b, (v.x + 16. * k).round(), v.y.round());
            }
            // As que não couberam não somem caladas.
            if sobram > 0 {
                let x = largura(self.fontes.normal, texto) as f32 + 12. * k;
                if let Some(b) = escrever(self.fontes.pequena, &format!("mais {sobram} não couberam"), largo - x as i32, titulo as i32, cores.fraco, false) {
                    t.image_at(&b, (v.x + 16. * k + x).round(), v.y.round());
                }
            }
            for (c, o) in self.cartoes.iter().zip(&self.opcoes) {
                t.fill(*c, 12. * k, Color::WHITE.alpha(0.07));
                let i = self.imagem(c);
                let pe = c.bottom() - i.bottom();
                let lado = (18. * k).round();
                let mut x = i.x + 2. * k;
                if let Some(b) = &o.icone {
                    if !o.foto {
                        let g = i.w.min(i.h).min(72. * k);
                        t.image_fit(b, i.center(g, g), 0.9);
                    }
                    t.image_fit(b, rect(x.round(), (i.bottom() + (pe - lado) / 2.).round(), lado, lado), 1.);
                    x += lado + 8. * k;
                }
                if let Some(b) = escrever(self.fontes.pequena, &o.titulo, (i.right() - x) as i32, pe as i32, cores.texto, false) {
                    t.image_at(&b, x.round(), i.bottom().round());
                }
            }
        })
    }

    fn fotografar(&mut self) {
        let fotos: Vec<(isize, Rect)> = self.cartoes.iter().zip(&self.opcoes).filter(|(_, o)| o.foto).map(|(c, o)| (o.h, self.imagem(c))).collect();
        self.minis.show(&fotos, 6. * self.k);
    }

    fn em(&self, p: (f32, f32)) -> Option<usize> {
        self.cartoes.iter().position(|r| p.0 >= r.x && p.0 < r.right() && p.1 >= r.y && p.1 < r.bottom())
    }

    fn acender(&mut self) {
        let m = movimento();
        let _ = match self.foco.and_then(|i| self.cartoes.get(i).copied()) {
            Some(r) => self.gota.ir(r, &m),
            None => self.gota.sumir(&m),
        };
    }

    fn focar(&mut self, i: Option<usize>) {
        if self.foco != i {
            self.foco = i;
            self.acender();
        }
    }
}

fn ponto(lp: LPARAM) -> (f32, f32) {
    (lp.0 as i16 as f32, (lp.0 >> 16) as i16 as f32)
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_HOTKEY => {
            crate::barra_console::soltar_atalho(h);
            let _ = SetForegroundWindow(h);
            return LRESULT(0);
        }
        // Só conta como perdida a frente que se teve: `vigiar` pode não ter olhado enquanto ela era nossa.
        WM_ACTIVATE => {
            if wp.0 & 0xffff != 0 && GetForegroundWindow() == h {
                com(|e| e.teve_a_frente = true);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            com(|e| {
                let i = e.em(ponto(lp));
                e.focar(i);
            });
            return LRESULT(0);
        }
        // A tela mudou de tamanho: os pedaços que se ofereciam não existem mais.
        WM_DISPLAYCHANGE => {
            fechar();
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            match com(|e| e.em(ponto(lp))).flatten() {
                Some(i) => escolher(i),
                None => fechar(),
            }
            return LRESULT(0);
        }
        // O B do controle, no modo mouse: desiste.
        WM_RBUTTONUP => {
            fechar();
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let t = VIRTUAL_KEY(wp.0 as u16);
            match t {
                VK_ESCAPE => fechar(),
                VK_RETURN | VK_SPACE => {
                    if let Some(i) = com(|e| e.foco).flatten() {
                        escolher(i);
                    }
                }
                VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_TAB => {
                    com(|e| {
                        let i = arranjo::cartao_ao_lado(&e.cartoes, e.foco, match t {
                            VK_LEFT => (-1, 0),
                            VK_UP => (0, -1),
                            VK_DOWN => (0, 1),
                            _ => (1, 0),
                        });
                        e.focar(i);
                    });
                }
                _ => return DefWindowProcW(h, m, wp, lp),
            }
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == RELOGIO_DAS_FOTOS => {
            let _ = KillTimer(h, RELOGIO_DAS_FOTOS);
            com(Escolha::fotografar);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::teste_duas_telas::Filho;
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};

    fn girar(ms: u64) {
        let fim = Instant::now() + Duration::from_millis(ms);
        let mut m = MSG::default();
        while Instant::now() < fim {
            unsafe {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn visto(h: HWND) -> RECT {
        let mut r = RECT::default();
        unsafe { DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, 16).unwrap() };
        r
    }
    fn chegou(h: HWND, quero: RECT) -> f64 {
        let t = Instant::now();
        while visto(h) != quero {
            assert!(t.elapsed() < Duration::from_secs(3), "{:?} em vez de {quero:?}", visto(h));
            girar(1);
        }
        t.elapsed().as_secs_f64() * 1000.
    }
    /// Abre a pergunta com a `posta` no pedaço `zona`, e diz quanto isso segurou a thread.
    unsafe fn abrir(t: &crate::encaixe::Tela, a: Arranjo, zona: usize, posta: HWND) -> f64 {
        let k = crate::encaixe::escala(t);
        crate::encaixe::encaixar_em(posta.0 as usize, arranjo::zonas(t.livre, a)[zona]);
        chegou(posta, arranjo::zonas(t.livre, a)[zona]);
        let i = Instant::now();
        oferecer(t, k, a, zona, posta, crate::barra_console::cores_do_vidro(false));
        i.elapsed().as_secs_f64() * 1000.
    }
    fn cartao_de(h: HWND) -> (usize, Rect) {
        com(|e| {
            let i = e.opcoes.iter().position(|o| o.h == h.0 as isize).expect("não foi oferecida");
            (i, e.cartoes[i])
        })
        .unwrap()
    }

    /// Janelas de verdade, de outro processo. Roda na área separada (`scripts/area-separada.py`).
    #[test]
    #[ignore = "abre janelas de outro processo"]
    fn os_pedacos_que_sobram_se_enchem_um_a_um() {
        unsafe {
            // No processo todo, como no app: quem move as janelas é outra thread.
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let f = [Filho::nascer("um"), Filho::nascer("dois"), Filho::nascer("tres")];
            for x in &f {
                // As do ajudante são transparentes, e o Windows não as conta debaixo do cursor.
                SetLayeredWindowAttributes(x.1, COLORREF(0), 255, LWA_ALPHA).unwrap();
            }
            let t = crate::encaixe::telas()[0];
            let z = arranjo::zonas(t.livre, Arranjo::UmaEDuas);
            println!("abriu em {:.1} ms", abrir(&t, Arranjo::UmaEDuas, 0, f[0].1));
            assert!(aberta());
            let dela = com(|e| e.hwnd.0 as usize).unwrap();
            assert!(std::thread::spawn(move || e_ela(dela)).join().unwrap(), "o mouse do controle precisa saber dela");
            assert_eq!(visto(com(|e| e.hwnd).unwrap()), z[1], "a pergunta fica no pedaço dela");
            girar(400);
            // A segunda, com um clique.
            let (_, c) = cartao_de(f[1].1);
            let onde = LPARAM((c.cy() as isize) << 16 | c.cx() as isize);
            let h = com(|e| e.hwnd).unwrap();
            SendMessageW(h, WM_MOUSEMOVE, WPARAM(0), onde);
            SendMessageW(h, WM_LBUTTONUP, WPARAM(0), onde);
            println!("a segunda no lugar em {:.1} ms", chegou(f[1].1, z[1]));
            assert!(aberta(), "falta um pedaço");
            assert!(com(|e| e.opcoes.iter().all(|o| o.h != f[1].1 .0 as isize)).unwrap(), "a que já foi não se oferece de novo");
            // A terceira, pelo teclado.
            let (i, _) = cartao_de(f[2].1);
            com(|e| e.focar(Some(i)));
            SendMessageW(h, WM_KEYDOWN, WPARAM(VK_RETURN.0 as usize), LPARAM(0));
            println!("a terceira no lugar em {:.1} ms", chegou(f[2].1, z[2]));
            assert!(!e_ela(dela));
            assert!(!aberta() && !IsWindow(h).as_bool(), "acabou, e a janela da pergunta sai");
            assert_eq!(visto(f[0].1), z[0], "a primeira não se mexeu");

            // Tudo cheio: arrumar a primeira de novo não pergunta nada. A janela chega ao lugar um instante
            // antes de ser anotada como encaixada.
            let i = Instant::now();
            while crate::encaixe::ocupadas(&t, f[0].1).len() < 2 {
                assert!(i.elapsed() < Duration::from_secs(2), "só estas contam como encaixadas: {:?}", crate::encaixe::ocupadas(&t, f[0].1));
                girar(1);
            }
            println!("as duas anotadas {:.1} ms depois de chegarem", i.elapsed().as_secs_f64() * 1000.);
            abrir(&t, Arranjo::UmaEDuas, 0, f[0].1);
            assert!(!aberta(), "não há pedaço vazio");

            // A minimizada também se oferece, sem miniatura, e volta para o pedaço. O de baixo à direita já
            // tem a terceira.
            let quatro = arranjo::zonas(t.livre, Arranjo::Grade);
            let _ = ShowWindow(f[1].1, SW_SHOWMINNOACTIVE);
            girar(300);
            assert!(IsIconic(f[1].1).as_bool());
            abrir(&t, Arranjo::Grade, 0, f[0].1);
            let (i, _) = cartao_de(f[1].1);
            assert!(com(|e| !e.opcoes[i].foto && e.faltam == [quatro[1], quatro[2]]).unwrap(), "{:?}", com(|e| e.faltam.clone()));
            escolher(i);
            println!("a minimizada no lugar em {:.1} ms", chegou(f[1].1, quatro[1]));
            assert!(!aberta(), "falta um pedaço, mas não há mais janela");
            assert_eq!(visto(f[0].1), quatro[0]);

            // Fora do lugar, ela volta a se oferecer. Esc desiste, e o que foi arrumado fica.
            girar(100);
            SetWindowPos(f[1].1, HWND::default(), 300, 200, 900, 600, SWP_NOZORDER | SWP_NOACTIVATE).unwrap();
            abrir(&t, Arranjo::Grade, 0, f[0].1);
            let h = com(|e| e.hwnd).expect("há pedaço e há janela");
            SendMessageW(h, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
            assert!(!aberta() && !IsWindow(h).as_bool());
            assert_eq!(visto(f[0].1), quatro[0]);

            // Sem a frente: enquanto o pedido pode estar a caminho ela espera, e depois fecha sozinha.
            abrir(&t, Arranjo::Grade, 0, f[0].1);
            girar(100);
            vigiar();
            assert!(aberta(), "fechou antes da folga");
            com(|e| e.aberta_em = Instant::now() - FOLGA_DA_FRENTE * 2);
            vigiar();
            assert!(!aberta(), "ficou aberta sem a frente");
            // Teve a frente e a perdeu: não espera nada.
            abrir(&t, Arranjo::Grade, 0, f[0].1);
            com(|e| e.teve_a_frente = true);
            vigiar();
            assert!(!aberta());

            // Abrir e fechar muitas vezes não deixa nada para trás. As primeiras enchem os caches.
            use windows::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS, GR_USEROBJECTS};
            let conta = || (GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS), GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS));
            let mut tempos = Vec::new();
            let mut antes = (0, 0);
            for i in 0..25 {
                if i == 5 {
                    antes = conta();
                }
                tempos.push(abrir(&t, Arranjo::Grade, 0, f[0].1));
                assert!(aberta());
                // Até as miniaturas entrarem.
                girar(movimento().popover().as_millis() as u64 + 40);
                assert!(com(|e| e.opcoes[0].foto).unwrap());
                fechar();
                girar(10);
            }
            let depois = conta();
            tempos.sort_by(f64::total_cmp);
            println!("abrir: mediana {:.1} ms, pior {:.1} ms; objetos (gdi, user) antes {antes:?} depois {depois:?}", tempos[12], tempos[24]);
            assert!(depois.0 <= antes.0 + 2 && depois.1 <= antes.1 + 2, "sobrou objeto: {antes:?} -> {depois:?}");
        }
    }
}

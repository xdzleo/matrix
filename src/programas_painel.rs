//! DESINSTALAR PROGRAMAS, em vidro: a lista de `programas` com o ícone, a versão, o tamanho e a data de cada um,
//! no lugar da página das Configurações do Windows.
//!
//! SEMPRE EM DOIS TEMPOS. O primeiro aperto pergunta na própria linha; o segundo, no mesmo programa, chama o
//! desinstalador dele. Dali em diante quem conversa com a pessoa é o desinstalador (e o Windows, se precisar de
//! administrador), e o painel sai da frente.
//!
//! SÓ LÊ ENQUANTO ESTÁ ABERTO, e depois da primeira leitura só quando o registro avisa que a lista mudou.
use crate::barra_console::{Acao, Ancora};
use crate::barra_vidro::{compositor, do_icone, escrever, escrever_assim, movimento, Cores, Fontes, Gota, ALTURA};
use crate::programas::{self, Como, Icone, Programa};
use crate::smooth::cores::{rgb, Color};
use crate::smooth::gfx::Layer;
use crate::smooth::pincel::{Bitmap, Painter};
use crate::smooth::vidro::{Backdrop, Glass, GlassStyle, Palette, Shape};
use crate::smooth::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::Numerics::Vector3;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;

const SAIU: u32 = 0x02A3;
/// Da thread que lê: há uma lista, ícones, tamanhos ou o recado do que se pediu.
const CHEGOU: u32 = WM_APP + 0x72;
const RELOGIO_DO_FIM: usize = 0x5692;
const FOLGA_DA_FRENTE: Duration = Duration::from_millis(900);
/// O segundo aperto: nem o mesmo dedo batendo duas vezes, nem um de muito depois.
const SEM_QUERER: Duration = Duration::from_millis(500);
const ESQUECE: Duration = Duration::from_secs(10);

/// As medidas, nas unidades da barra.
const LARGURA: f32 = 680.;
const MARGEM: f32 = 16.;
const TITULO: f32 = 34.;
const COLUNAS: f32 = 34.;
const LINHA: f32 = 46.;
const RODAPE: f32 = 36.;
const RAIO: f32 = 24.;
const BORDA: f32 = 40.;
const LARGA: f32 = 104.;
const ICONE: f32 = 28.;
const LINHAS: usize = 9;

static ABERTO: AtomicUsize = AtomicUsize::new(0);
static CHEGARAM: Mutex<Vec<Volta>> = Mutex::new(Vec::new());

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Ordem {
    #[default]
    Nome,
    Tamanho,
    Data,
}

impl Ordem {
    const TODAS: [Ordem; 3] = [Ordem::Nome, Ordem::Tamanho, Ordem::Data];
    fn nome(self) -> &'static str {
        ["Programa", "Tamanho", "Instalado em"][self as usize]
    }
    fn vizinha(self, passo: i32) -> Ordem {
        Self::TODAS[(self as i32 + passo).rem_euclid(3) as usize]
    }
}

/// Os que a busca deixa, nesta ordem: o maior e o mais novo primeiro.
fn escolher(v: &[Programa], ordem: Ordem, busca: &str) -> Vec<usize> {
    let letras = |s: &str| s.chars().map(crate::smooth::busca::fold).collect::<String>();
    let partes: Vec<String> = letras(busca).split_whitespace().map(String::from).collect();
    let mut q: Vec<usize> = (0..v.len())
        .filter(|i| {
            let nome = letras(&format!("{} {}", v[*i].nome, v[*i].de_quem));
            partes.iter().all(|p| nome.contains(p.as_str()))
        })
        .collect();
    // A lista já vem pelo nome, e a ordem de quem empata não muda.
    match ordem {
        Ordem::Nome => {}
        Ordem::Tamanho => q.sort_by_key(|i| std::cmp::Reverse(v[*i].tamanho)),
        Ordem::Data => q.sort_by_key(|i| std::cmp::Reverse(v[*i].data)),
    }
    q
}

fn data(d: u32) -> String {
    if d == 0 { "".into() } else { format!("{:02}/{:02}/{}", d % 100, d / 100 % 100, d / 10000) }
}

fn detalhe(p: &Programa) -> String {
    let da_loja = matches!(p.como, Como::Loja(_)).then_some("Loja do Windows");
    [p.versao.as_str(), p.de_quem.as_str(), da_loja.unwrap_or("")].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ")
}

/* ---------------- quem lê ---------------- */

enum Volta {
    Lista(Vec<Programa>),
    /// O `HBITMAP` do ícone de cada chave; quem recebe o solta.
    Icones(Vec<(String, isize)>),
    Tamanho(String, u64),
    Recado(String),
}

fn entregar(v: Volta) {
    let h = ABERTO.load(Ordering::Acquire);
    if h == 0 {
        soltar(v);
        return;
    }
    CHEGARAM.lock().unwrap_or_else(|e| e.into_inner()).push(v);
    let _ = unsafe { PostMessageW(HWND(h as *mut _), CHEGOU, WPARAM(0), LPARAM(0)) };
}

fn soltar(v: Volta) {
    if let Volta::Icones(v) = v {
        v.into_iter().for_each(|(_, b)| {
            let _ = unsafe { DeleteObject(HBITMAP(b as *mut _)) };
        });
    }
}

fn esvaziar() {
    std::mem::take(&mut *CHEGARAM.lock().unwrap_or_else(|e| e.into_inner())).into_iter().for_each(soltar);
}

unsafe fn icone(i: &Icone, lado: i32) -> Option<HBITMAP> {
    use windows::Win32::UI::Shell::SHDefExtractIconW;
    match i {
        Icone::Nenhum => None,
        Icone::App(id) => crate::barra_icones::do_arquivo(id, lado).or_else(|| crate::barra_icones::do_shell(id, lado)),
        Icone::Arquivo(p, n) => {
            let mut h = HICON::default();
            if SHDefExtractIconW(&HSTRING::from(p.as_os_str()), *n, 0, Some(&mut h), None, lado as u32) != S_OK || h.is_invalid() {
                return None;
            }
            let b = crate::barra_icones::do_hicon(h, lado);
            let _ = DestroyIcon(h);
            b
        }
    }
}

/// A thread que lê. Largada, ela acaba.
struct Leitura {
    fim: Arc<AtomicBool>,
    acorda: Arc<Evento>,
}
struct Evento(HANDLE);
unsafe impl Send for Evento {}
unsafe impl Sync for Evento {}
impl Drop for Evento {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
impl Drop for Leitura {
    fn drop(&mut self) {
        self.fim.store(true, Ordering::Release);
        let _ = unsafe { SetEvent(self.acorda.0) };
    }
}

fn ligar_leitura(lado: i32) -> Option<Leitura> {
    let acorda = Arc::new(Evento(unsafe { CreateEventW(None, false, false, None) }.ok()?));
    let fim = Arc::new(AtomicBool::new(false));
    let l = Leitura { fim: fim.clone(), acorda: acorda.clone() };
    std::thread::Builder::new()
        .name("matrix-programas".into())
        .spawn(move || {
            crate::covers::init_com();
            let acabou = || fim.load(Ordering::Acquire);
            let mudancas = programas::Mudancas::novas();
            let mut alcas = vec![acorda.0];
            alcas.extend(mudancas.alcas());
            let mut com_icone: std::collections::HashSet<String> = Default::default();
            let mut medidas: HashMap<String, u64> = HashMap::new();
            while !acabou() {
                let mut v = programas::ler();
                for p in &mut v {
                    p.tamanho = p.tamanho.max(medidas.get(&p.chave).copied().unwrap_or(0));
                }
                entregar(Volta::Lista(v.clone()));
                let mut prontos = Vec::new();
                for p in &v {
                    if acabou() {
                        break;
                    }
                    if com_icone.insert(p.chave.clone()) {
                        prontos.extend(unsafe { icone(&p.icone, lado) }.map(|b| (p.chave.clone(), b.0 as isize)));
                    }
                    // Os da primeira tela logo; os outros em punhados.
                    if prontos.len() >= LINHAS {
                        entregar(Volta::Icones(std::mem::take(&mut prontos)));
                    }
                }
                entregar(Volta::Icones(prontos));
                // O Windows não guarda o tamanho dos da Loja: é a soma da pasta deles.
                for p in v.iter().filter(|p| p.tamanho == 0) {
                    let Some(b) = p.pasta.as_ref().filter(|_| !medidas.contains_key(&p.chave)).and_then(|c| programas::medir(c, &acabou)) else { continue };
                    medidas.insert(p.chave.clone(), b);
                    entregar(Volta::Tamanho(p.chave.clone(), b));
                }
                if acabou() {
                    break;
                }
                let i = unsafe { WaitForMultipleObjects(&alcas, false, INFINITE) }.0 as usize;
                if i > 0 {
                    mudancas.tocou(i - 1);
                    // Um desinstalador mexe em várias chaves seguidas.
                    std::thread::sleep(Duration::from_millis(300));
                }
            }
        })
        .ok()?;
    Some(l)
}

/// Chama o desinstalador, noutra thread: ele pode levar minutos, e o painel já não estar aberto.
pub fn desinstalar(p: Programa) {
    let acorda = com(|x| x.leitura.as_ref().map(|l| l.acorda.clone())).flatten();
    let _ = std::thread::Builder::new().name("matrix-desinstalar".into()).spawn(move || {
        if let Err(e) = programas::desinstalar(&p) {
            eprintln!("programas: não desinstalou");
            entregar(Volta::Recado(e));
        }
        if let Some(a) = acorda {
            let _ = unsafe { SetEvent(a.0) };
        }
    });
}

/* ---------------- o painel ---------------- */

#[derive(Clone, Debug, PartialEq, Eq)]
enum Onde {
    Coluna(Ordem),
    Programa(String),
}

#[derive(Clone, PartialEq)]
struct Vista {
    chave: String,
    nome: String,
    detalhe: String,
    /// Já chegou?
    icone: bool,
    valores: [String; 2],
    armado: bool,
    saindo: bool,
}

/// Tudo o que se vê. O painel só se pinta de novo quando ela muda.
#[derive(Clone, PartialEq)]
struct Cena {
    resumo: String,
    ordem: Ordem,
    linhas: Vec<Vista>,
    vazio: &'static str,
    pe: String,
    topo: usize,
    quantas: usize,
}

struct Painel {
    hwnd: HWND,
    _alvo: DesktopWindowTarget,
    vidro: Glass,
    folha: Layer,
    gota: Gota,
    anel: Gota,
    fontes: Fontes,
    ancora: Ancora,
    k: f32,
    janela: RECT,
    leitura: Option<Leitura>,
    lista: Option<Vec<Programa>>,
    /// Os que aparecem, pelo lugar em `lista`.
    ordem_a_vista: Vec<usize>,
    icones: HashMap<String, Rc<Bitmap>>,
    ordem: Ordem,
    busca: String,
    foco: Option<String>,
    topo: usize,
    sobre: Option<Onde>,
    apertou: Option<Onde>,
    armado: Option<(String, Instant)>,
    /// O desinstalador destes já foi chamado.
    saindo: HashMap<String, String>,
    controle: bool,
    recado: String,
    pintada: Option<Cena>,
    volta: usize,
    aberto_em: Instant,
}

thread_local! {
    static PAINEL: RefCell<Option<Painel>> = const { RefCell::new(None) };
    static CLASSE: Cell<bool> = const { Cell::new(false) };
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

/// Onde abrir numa tela sem a barra do console à vista: no meio dela.
pub fn ancora_solta(tela: isize) -> Option<Ancora> {
    let tudo = crate::monitors::rect_of_id(tela)?;
    let k = (tudo.bottom - tudo.top) as f32 / 1080.;
    let baixo = tudo.top + ((tudo.bottom - tudo.top) as f32 + altura(k)) as i32 / 2;
    Some(Ancora {
        barra: 0,
        tela,
        tudo,
        faixa: RECT { left: tudo.left, right: tudo.right, top: baixo, bottom: baixo + (ALTURA * k) as i32 },
        botao: (tudo.left + tudo.right) / 2,
        cores: crate::barra_console::cores_do_vidro(crate::temas::no_xbox()),
        fechado: true,
        volta: unsafe { GetForegroundWindow() }.0 as usize,
    })
}

/// Abre o painel; se estava aberto, fecha. `busca`: já procurando este programa. `false`: sem o compositor não
/// há painel, e quem chamou abre o do Windows.
pub fn abrir(ancora: Ancora, busca: &str) -> bool {
    if aberto() {
        fechar();
        return true;
    }
    encerrar();
    esvaziar();
    let mut p = match unsafe { Painel::novo(ancora) } {
        Ok(p) => p,
        Err(e) => {
            eprintln!("programas: o painel não montou ({e})");
            return false;
        }
    };
    p.busca = busca.into();
    p.repintar();
    let (h, lado) = (p.hwnd, (ICONE * p.k).round() as i32);
    PAINEL.with(|c| *c.borrow_mut() = Some(p));
    ABERTO.store(h.0 as usize, Ordering::Release);
    let l = ligar_leitura(lado);
    com(|p| p.leitura = l);
    // Fora do empréstimo: o Windows responde a estes chamando a janela.
    unsafe {
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        com(Painel::entrar);
        if !SetForegroundWindow(h).as_bool() || GetForegroundWindow() != h {
            crate::barra_console::tomar_frente(h);
        }
    }
    true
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

fn sumir() -> Option<(HWND, usize)> {
    let era = ABERTO.swap(0, Ordering::AcqRel);
    if era == 0 {
        return None;
    }
    let r = com(|p| {
        // Sem ela, a thread que lê acaba.
        p.leitura = None;
        let t = movimento().popover();
        let _ = p.vidro.pop_out(t);
        unsafe { SetTimer(p.hwnd, RELOGIO_DO_FIM, t.as_millis() as u32 + 20, None) };
        (p.hwnd, p.volta)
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
        let h = p.hwnd;
        drop(p);
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
    esvaziar();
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

unsafe fn criar(janela: RECT) -> Result<HWND> {
    let instancia = GetModuleHandleW(None)?;
    let classe = w!("matrix-programas");
    if !CLASSE.replace(true) {
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedimento), hInstance: instancia.into(), lpszClassName: classe, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() });
    }
    let (w, h) = (janela.right - janela.left, janela.bottom - janela.top);
    let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
    let j = CreateWindowExW(ex, classe, w!("Desinstalar programas"), WS_POPUP, janela.left, janela.top, w, h, None, None, instancia, None)?;
    crate::iniciar::enfeitar(j);
    Ok(j)
}

fn altura(k: f32) -> f32 {
    (TITULO + COLUNAS + 8. + LINHA * LINHAS as f32 + RODAPE) * k
}

fn dentro(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.right() && p.1 >= r.y && p.1 < r.bottom()
}

fn a_direita(p: &Painter, f: HFONT, s: &str, r: Rect, cor: Color) {
    if let Some(b) = escrever_assim(f, s, r.w as i32, r.h as i32, cor, DT_VCENTER | DT_SINGLELINE | DT_RIGHT) {
        p.image_at(&b, r.x.round(), r.y.round());
    }
}

/// A coluna numa faixa: (x, largura). A do nome fica com o que sobra.
fn coluna(r: Rect, o: Ordem, k: f32) -> (f32, f32) {
    let w = LARGA * k;
    match o {
        Ordem::Nome => (r.x + 8. * k, r.w - 2. * w - 30. * k),
        o => (r.right() - 14. * k - w * (3 - o as usize) as f32, w),
    }
}

/// A linha `n` à vista, na folha.
fn na_lista(w: f32, n: usize, k: f32) -> Rect {
    rect(8. * k, (TITULO + COLUNAS + 8. + LINHA * n as f32) * k, w - 16. * k, LINHA * k)
}

fn pintar(p: &Painter, c: &Cena, icones: &HashMap<String, Rc<Bitmap>>, l: Rect, k: f32, fontes: &Fontes, cores: &Cores) {
    let letra = |f: HFONT, s: &str, r: Rect, cor: Color| {
        if let Some(b) = escrever(f, s, r.w as i32, r.h as i32, cor, false) {
            p.image_at(&b, r.x.round(), r.y.round());
        }
    };
    let x = MARGEM * k;
    letra(fontes.normal, "Desinstalar programas", rect(x, 6. * k, l.w * 0.45, TITULO * k), cores.texto);
    a_direita(p, fontes.pequena, &c.resumo, rect(l.w * 0.45, 6. * k, l.w * 0.55 - x, TITULO * k), cores.fraco);
    let faixa = rect(8. * k, (TITULO + 4.) * k, l.w - 16. * k, COLUNAS * k);
    for o in Ordem::TODAS {
        let (cx, cw) = coluna(faixa, o, k);
        let dela = o == c.ordem;
        let cor = if dela { cores.texto } else { cores.fraco };
        if dela {
            let q = if o == Ordem::Nome { rect(cx - 2. * k, faixa.y + 3. * k, 90. * k, faixa.h - 6. * k) } else { rect(cx + 2. * k, faixa.y + 3. * k, cw + 2. * k, faixa.h - 6. * k) };
            p.fill(q, 9. * k, cores.acento.alpha(0.24));
        }
        if o == Ordem::Nome {
            letra(fontes.pequena, o.nome(), rect(cx + 8. * k, faixa.y, 90. * k, faixa.h), cor);
        } else {
            a_direita(p, fontes.pequena, o.nome(), rect(cx, faixa.y, cw - 4. * k, faixa.h), cor);
        }
    }
    for (n, v) in c.linhas.iter().enumerate() {
        let r = na_lista(l.w, n, k);
        if v.armado {
            p.fill(r.inset(0., 2. * k), 12. * k, rgb(0xff4d45).alpha(0.24));
        }
        let forca = if v.saindo { 0.55 } else { 1. };
        let i = ICONE * k;
        let ic = rect((r.x + 8. * k).round(), (r.y + (r.h - i) / 2.).round(), i.round(), i.round());
        match icones.get(&v.chave) {
            Some(b) => p.image_fit(b, ic, forca),
            None => {
                p.fill(ic, i / 4., Color::WHITE.alpha(0.14));
                let inicial: String = v.nome.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                if let Some(b) = escrever(fontes.normal, &inicial, i as i32, i as i32, cores.texto, true) {
                    p.image_at(&b, ic.x, ic.y);
                }
            }
        }
        let tx = ic.right() + 10. * k;
        let max = coluna(r, Ordem::Tamanho, k).0 - tx;
        letra(fontes.normal, &v.nome, rect(tx, r.y + 4. * k, max, 21. * k), cores.texto.alpha(forca));
        letra(fontes.pequena, &v.detalhe, rect(tx, r.y + 23. * k, max, 18. * k), if v.armado { cores.texto } else { cores.fraco.alpha(cores.fraco.a * forca) });
        for (o, s) in [Ordem::Tamanho, Ordem::Data].into_iter().zip(&v.valores) {
            let (cx, cw) = coluna(r, o, k);
            let cor = if c.ordem == o { cores.texto } else { cores.fraco };
            a_direita(p, fontes.normal, s, rect(cx, r.y, cw - 4. * k, r.h), cor.alpha(cor.a * forca));
        }
    }
    if c.linhas.is_empty() {
        letra(fontes.normal, c.vazio, na_lista(l.w, 0, k).inset(8. * k, 0.), cores.fraco);
    }
    // Onde a lista está, quando não cabe inteira.
    if c.quantas > LINHAS {
        let r = na_lista(l.w, 0, k);
        let alto = LINHA * k * LINHAS as f32;
        let pega = (alto * LINHAS as f32 / c.quantas as f32).max(24. * k);
        let y = r.y + (alto - pega) * c.topo as f32 / (c.quantas - LINHAS) as f32;
        p.fill(rect(l.w - 7. * k, y, 3. * k, pega), 1.5 * k, Color::WHITE.alpha(0.3));
    }
    letra(fontes.pequena, &c.pe, rect(x, l.h - RODAPE * k, l.w - 2. * x, (RODAPE - 8.) * k), cores.texto.alpha(0.75));
}

impl Painel {
    unsafe fn novo(ancora: Ancora) -> Result<Painel> {
        let gfx = compositor().ok_or(Error::from(E_FAIL))?;
        let k = (ancora.faixa.bottom - ancora.faixa.top) as f32 / ALTURA;
        let b = (BORDA * k).round() as i32;
        let (w, h) = ((LARGURA * k).round() as i32, altura(k).round() as i32);
        let folga = (10. * k).round() as i32;
        let esquerda = ancora.tudo.left + folga;
        let x = (ancora.botao - w / 2).clamp(esquerda, (ancora.tudo.right - folga - w).max(esquerda));
        let baixo = ancora.faixa.top - folga;
        let janela = RECT { left: x - b, top: baixo - h - b, right: x + w + b, bottom: baixo + b };
        let hwnd = criar(janela)?;
        let feito = (|| {
            let c = &gfx.compositor;
            let alvo = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)?;
            let raiz = c.CreateContainerVisual()?;
            alvo.SetRoot(&raiz)?;
            let area = ((janela.right - janela.left) as f32, (janela.bottom - janela.top) as f32);
            let vidro = Glass::new(&gfx, area)?;
            let v = ancora.cores.vidro;
            let paleta = Palette { tint: (v.tint.0.alpha(0.5), v.tint.1.alpha(0.66)), ..v };
            vidro.style(&GlassStyle::new(&gfx, if ancora.fechado { Backdrop::Solid } else { Backdrop::Live }, k, 0.8)?, &paleta)?;
            vidro.set_anchor(0.5, 1.)?;
            raiz.Children()?.InsertAtTop(&vidro.root)?;
            let filhos = vidro.content.Children()?;
            let branco = Color::WHITE;
            let gota = Gota::nova(&gfx, area, 12. * k, branco.alpha(0.1), branco.alpha(0.26), 1.)?;
            let a = ancora.cores.acento;
            let anel = Gota::nova(&gfx, area, 12. * k, a.alpha(0.22), a, (2. * k).round().max(1.))?;
            let folha = gfx.layer()?;
            filhos.InsertAtTop(&gota.visual)?;
            filhos.InsertAtTop(&anel.visual)?;
            filhos.InsertAtTop(&folha.visual)?;
            Ok((alvo, vidro, folha, gota, anel))
        })();
        let (_alvo, vidro, folha, gota, anel) = feito.inspect_err(|_: &Error| {
            let _ = DestroyWindow(hwnd);
        })?;
        let mut fontes = Fontes::default();
        fontes.acertar((k * ALTURA).round() as i32);
        let p = Painel {
            hwnd,
            _alvo,
            vidro,
            folha,
            gota,
            anel,
            fontes,
            k,
            janela,
            leitura: None,
            lista: None,
            ordem_a_vista: Vec::new(),
            icones: HashMap::new(),
            ordem: Ordem::default(),
            busca: String::new(),
            foco: None,
            topo: 0,
            sobre: None,
            apertou: None,
            armado: None,
            saindo: HashMap::new(),
            controle: crate::mouse_controle::controle_em_uso(),
            recado: String::new(),
            pintada: None,
            volta: ancora.volta,
            aberto_em: Instant::now(),
            ancora,
        };
        let l = p.lugar();
        let _ = p.vidro.move_to(Shape { rect: l, radius: RAIO * k }, None);
        Ok(p)
    }

    fn entrar(&mut self) {
        let de = ((self.ancora.botao - self.janela.left) as f32, (self.ancora.faixa.top - self.janela.top) as f32);
        let _ = self.vidro.pop_in(de, movimento().popover());
    }

    /// O painel na janela.
    fn lugar(&self) -> Rect {
        let b = (BORDA * self.k).round();
        rect(b, b, (self.janela.right - self.janela.left) as f32 - 2. * b, (self.janela.bottom - self.janela.top) as f32 - 2. * b)
    }

    fn na_janela(&self, r: Rect) -> Rect {
        let l = self.lugar();
        rect(r.x + l.x, r.y + l.y, r.w, r.h)
    }

    fn programa(&self, i: usize) -> Option<&Programa> {
        self.lista.as_ref()?.get(*self.ordem_a_vista.get(i)?)
    }
    fn indice(&self, chave: &str) -> Option<usize> {
        (0..self.ordem_a_vista.len()).find(|i| self.programa(*i).is_some_and(|p| p.chave == chave))
    }
    fn em_foco(&self) -> usize {
        self.foco.as_ref().and_then(|c| self.indice(c)).unwrap_or(0)
    }
    fn a_vista(&self) -> std::ops::Range<usize> {
        self.topo..(self.topo + LINHAS).min(self.ordem_a_vista.len())
    }

    fn em(&self, p: (f32, f32)) -> Option<Onde> {
        let l = self.lugar();
        for o in Ordem::TODAS {
            if self.quadro(&Onde::Coluna(o)).is_some_and(|q| dentro(&q, p)) {
                return Some(Onde::Coluna(o));
            }
        }
        self.a_vista().find(|i| dentro(&self.na_janela(na_lista(l.w, i - self.topo, self.k)), p)).and_then(|i| Some(Onde::Programa(self.programa(i)?.chave.clone())))
    }

    fn quadro(&self, o: &Onde) -> Option<Rect> {
        let (l, k) = (self.lugar(), self.k);
        match o {
            Onde::Coluna(o) => {
                let faixa = self.na_janela(rect(8. * k, (TITULO + 4.) * k, l.w - 16. * k, COLUNAS * k));
                let (x, w) = coluna(faixa, *o, k);
                let (x, w) = if *o == Ordem::Nome { (x - 2. * k, 90. * k) } else { (x + 2. * k, w + 2. * k) };
                Some(rect(x, faixa.y + 3. * k, w, faixa.h - 6. * k))
            }
            Onde::Programa(c) => {
                let i = self.indice(c).filter(|i| self.a_vista().contains(i))?;
                Some(self.na_janela(na_lista(l.w, i - self.topo, k)).inset(0., 2. * k))
            }
        }
    }

    /// O mouse acende onde está; o controle e o teclado, onde o foco está.
    fn acender(&mut self) {
        let m = movimento();
        let sobre = self.sobre.as_ref().filter(|_| !self.controle).and_then(|o| self.quadro(o));
        let foco = self.programa(self.em_foco()).filter(|_| self.controle).and_then(|p| self.quadro(&Onde::Programa(p.chave.clone())));
        for (g, r) in [(&mut self.gota, sobre), (&mut self.anel, foco)] {
            let _ = match r {
                Some(r) => g.ir(r, &m),
                None => g.sumir(&m),
            };
        }
    }

    fn cena(&self) -> Cena {
        let armado = self.armado.as_ref().map(|a| a.0.as_str());
        let uma = |i: usize| {
            let p = self.programa(i)?;
            let (armado, saindo) = (armado == Some(p.chave.as_str()), self.saindo.contains_key(&p.chave));
            Some(Vista {
                nome: p.nome.clone(),
                detalhe: if armado { "Aperte de novo para desinstalar".into() } else if saindo { "Desinstalando…".into() } else { detalhe(p) },
                icone: self.icones.contains_key(&p.chave),
                valores: [if p.tamanho == 0 { String::new() } else { crate::arquivos::tamanho(p.tamanho) }, data(p.data)],
                armado,
                saindo,
                chave: p.chave.clone(),
            })
        };
        let quantos = self.lista.as_ref().map_or(0, Vec::len);
        Cena {
            resumo: match (&self.lista, self.busca.as_str()) {
                (None, _) => String::new(),
                (_, "") => format!("{quantos} programas"),
                (_, b) => format!("“{b}”   ·   {} de {quantos}", self.ordem_a_vista.len()),
            },
            ordem: self.ordem,
            linhas: self.a_vista().filter_map(uma).collect(),
            vazio: if self.lista.is_none() { "Lendo os programas…" } else { "Nenhum programa com esse nome" },
            pe: match self.recado.as_str() {
                "" if self.controle => "Direcional: escolher   A: desinstalar   LB/RB: ordem   B: voltar".into(),
                "" => "Escreva para procurar. O clique pergunta antes de desinstalar".into(),
                r => r.into(),
            },
            topo: self.topo,
            quantas: self.ordem_a_vista.len(),
        }
    }

    fn repintar(&mut self) {
        let c = self.cena();
        if self.pintada.as_ref() != Some(&c) || self.folha.stale() {
            let l = self.lugar();
            let feito = self
                .folha
                .visual
                .SetOffset(Vector3 { X: l.x, Y: l.y, Z: 0. })
                .and_then(|_| self.folha.paint(l.w, l.h, 1., |p| pintar(p, &c, &self.icones, l, self.k, &self.fontes, &self.ancora.cores)));
            match feito {
                Ok(()) => self.pintada = Some(c),
                Err(e) => eprintln!("programas: não pintou ({e})"),
            }
        }
        self.acender();
    }

    fn reordenar(&mut self) {
        let lugar = self.em_foco();
        self.ordem_a_vista = self.lista.as_ref().map(|v| escolher(v, self.ordem, &self.busca)).unwrap_or_default();
        // O programa em foco saiu: fica no lugar dele o que veio depois.
        if self.foco.as_ref().is_some_and(|c| self.indice(c).is_none()) {
            self.foco = self.programa(lugar.min(self.ordem_a_vista.len().saturating_sub(1))).map(|p| p.chave.clone());
        }
        self.acertar_rolagem();
    }

    /// A rolagem não passa do fim e, com o controle, não perde o foco de vista.
    fn acertar_rolagem(&mut self) {
        let fim = self.ordem_a_vista.len().saturating_sub(LINHAS);
        if self.controle {
            let f = self.em_foco();
            self.topo = self.topo.clamp((f + 1).saturating_sub(LINHAS), f);
        }
        self.topo = self.topo.min(fim);
    }

    fn trocar_ordem(&mut self, o: Ordem) {
        self.ordem = o;
        self.desarmar();
        (self.foco, self.topo) = (None, 0);
        self.reordenar();
        self.repintar();
    }

    fn procurar(&mut self, busca: String) {
        self.busca = busca;
        self.desarmar();
        self.recado.clear();
        (self.foco, self.topo) = (None, 0);
        self.reordenar();
        self.repintar();
    }

    fn desarmar(&mut self) {
        if self.armado.take().is_some() {
            self.recado.clear();
        }
    }

    fn andar(&mut self, dy: i32) {
        let vinha = std::mem::replace(&mut self.controle, true);
        if self.ordem_a_vista.is_empty() {
            return;
        }
        let ultima = self.ordem_a_vista.len() as i32 - 1;
        // Vindo do mouse, o foco começa no que está à vista.
        let de = if vinha { self.em_foco() } else { self.em_foco().clamp(self.topo, self.a_vista().end - 1) };
        let i = if vinha || self.foco.is_some() { (de as i32 + dy).clamp(0, ultima) as usize } else { de };
        self.foco = self.programa(i).map(|p| p.chave.clone());
        self.desarmar();
        self.recado.clear();
        self.acertar_rolagem();
        self.repintar();
    }

    /// O A, o Enter ou o clique num programa: o primeiro pergunta, o segundo desinstala. Devolve quem sai.
    fn usar(&mut self, chave: &str) -> Option<Programa> {
        let p = self.indice(chave).and_then(|i| self.programa(i)).cloned()?;
        self.foco = Some(chave.into());
        let vai = match self.armado.take().filter(|a| a.0 == chave && a.1.elapsed() < ESQUECE) {
            Some(a) if a.1.elapsed() < SEM_QUERER => {
                self.armado = Some(a);
                None
            }
            Some(_) => {
                self.saindo.insert(p.chave.clone(), p.nome.clone());
                self.recado = format!("Chamei o desinstalador de {}", p.nome);
                Some(p)
            }
            None if self.saindo.contains_key(chave) => {
                self.recado = format!("O desinstalador de {} já foi chamado", p.nome);
                None
            }
            None => {
                self.armado = Some((chave.into(), Instant::now()));
                self.recado = format!("Desinstalar {}? Aperte de novo para confirmar", p.nome);
                None
            }
        };
        self.repintar();
        vai
    }

    /// O B e o Esc: primeiro desistem de desinstalar, depois da busca. `true`: fechar o painel.
    fn voltar(&mut self) -> bool {
        if self.armado.is_some() {
            self.desarmar();
            self.repintar();
        } else if !self.busca.is_empty() {
            self.procurar(String::new());
        } else {
            return true;
        }
        false
    }

    fn rolar(&mut self, passo: i32) {
        let fim = self.ordem_a_vista.len().saturating_sub(LINHAS) as i32;
        self.controle = false;
        self.desarmar();
        self.topo = (self.topo as i32 + passo).clamp(0, fim) as usize;
    }

    fn chegou(&mut self) {
        for v in std::mem::take(&mut *CHEGARAM.lock().unwrap_or_else(|e| e.into_inner())) {
            match v {
                Volta::Lista(v) => {
                    let sairam: Vec<String> = self.saindo.keys().filter(|c| !v.iter().any(|p| p.chave == **c)).cloned().collect();
                    for c in sairam {
                        let nome = self.saindo.remove(&c).unwrap_or_default();
                        self.recado = format!("{nome} foi desinstalado");
                    }
                    if self.armado.as_ref().is_some_and(|a| !v.iter().any(|p| p.chave == a.0)) {
                        self.armado = None;
                    }
                    self.lista = Some(v);
                    self.reordenar();
                }
                Volta::Icones(v) => {
                    let mudou = !v.is_empty();
                    for (c, h) in v {
                        if let Some(b) = do_icone(h) {
                            self.icones.insert(c, b);
                        }
                        let _ = unsafe { DeleteObject(HBITMAP(h as *mut _)) };
                    }
                    if !mudou {
                        continue;
                    }
                }
                Volta::Tamanho(c, b) => {
                    if let Some(p) = self.lista.as_mut().and_then(|v| v.iter_mut().find(|p| p.chave == c)) {
                        p.tamanho = b;
                    }
                    // Quem aponta para uma linha não a vê fugir.
                    if self.ordem == Ordem::Tamanho && self.foco.is_none() && self.armado.is_none() && self.sobre.is_none() {
                        self.reordenar();
                    }
                }
                Volta::Recado(r) => {
                    self.saindo.clear();
                    self.recado = r;
                }
            }
        }
        self.repintar();
    }
}

impl Drop for Painel {
    fn drop(&mut self) {
        unsafe { self.fontes.soltar() };
    }
}

/// O desinstalador é uma janela de outro programa: o laço solta a frente e a tela antes de chamá-lo.
fn pedir(p: Option<Programa>) {
    match p {
        // O da Loja sai calado.
        Some(p) if matches!(p.como, Como::Loja(_)) => desinstalar(p),
        Some(p) => crate::barra_console::pedir_acao(Acao::Desinstalar(Box::new(p))),
        None => {}
    }
}

/* ---------------- o controle ---------------- */

/// Um botão do controle com o painel aberto.
pub fn entrada(kind: crate::input::Kind) {
    use crate::input::{Direction, Kind};
    crate::mouse_controle::anotar_uso();
    crate::barra_console::marcar_controle();
    let r = com(|p| {
        let passo = LINHAS as i32;
        match kind {
            Kind::Move(Direction::Up) => p.andar(-1),
            Kind::Move(Direction::Down) => p.andar(1),
            Kind::Pagina(baixo) => p.andar(if baixo { passo } else { -passo }),
            Kind::TabPrev | Kind::Move(Direction::Left) => {
                p.controle = true;
                p.trocar_ordem(p.ordem.vizinha(-1));
            }
            Kind::TabNext | Kind::Move(Direction::Right) => {
                p.controle = true;
                p.trocar_ordem(p.ordem.vizinha(1));
            }
            Kind::Accept => {
                p.controle = true;
                let c = p.programa(p.em_foco()).map(|x| x.chave.clone());
                return (false, c.and_then(|c| p.usar(&c)));
            }
            Kind::Back => return (p.voltar(), None),
            _ => {}
        }
        (false, None)
    });
    let (fecha, vai) = r.unwrap_or((false, None));
    pedir(vai);
    if fecha {
        fechar();
    }
}

/* ---------------- o mouse e o teclado ---------------- */

fn ponto(l: LPARAM) -> (f32, f32) {
    ((l.0 & 0xffff) as i16 as f32, (l.0 >> 16 & 0xffff) as i16 as f32)
}

unsafe extern "system" fn procedimento(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_HOTKEY => {
            crate::barra_console::atalho_da_frente(h, wp.0);
            return LRESULT(0);
        }
        // A frente é de outro: um clique fora, ou o desinstalador, que é quem interessa agora.
        WM_ACTIVATE if wp.0 & 0xffff == WA_INACTIVE as usize => {
            sumir();
        }
        WM_CLOSE => {
            fechar();
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            let repetida = lp.0 >> 30 & 1 == 1;
            let r = com(|p| {
                match VIRTUAL_KEY(wp.0 as u16) {
                    VK_UP => p.andar(-1),
                    VK_DOWN => p.andar(1),
                    VK_PRIOR => p.andar(-(LINHAS as i32)),
                    VK_NEXT => p.andar(LINHAS as i32),
                    VK_LEFT => p.trocar_ordem(p.ordem.vizinha(-1)),
                    VK_RIGHT => p.trocar_ordem(p.ordem.vizinha(1)),
                    // A tecla presa não vira o segundo aperto.
                    VK_RETURN | VK_DELETE if !repetida => {
                        p.controle = true;
                        let c = p.programa(p.em_foco()).map(|x| x.chave.clone());
                        return (false, c.and_then(|c| p.usar(&c)));
                    }
                    VK_ESCAPE => return (p.voltar(), None),
                    _ => {}
                }
                (false, None)
            });
            let (fecha, vai) = r.unwrap_or((false, None));
            pedir(vai);
            if fecha {
                fechar();
            }
            return LRESULT(0);
        }
        WM_CHAR => {
            com(|p| {
                let mut b = p.busca.clone();
                match char::from_u32(wp.0 as u32) {
                    Some('\u{8}') => drop(b.pop()),
                    Some(c) if !c.is_control() && b.len() < 60 && (c != ' ' || !b.is_empty()) => b.push(c),
                    _ => return,
                }
                p.procurar(b);
            });
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let onde = ponto(lp);
            com(|p| {
                let sobre = p.em(onde);
                if sobre == p.sobre {
                    return;
                }
                p.sobre = sobre;
                p.controle = false;
                p.repintar();
                let mut aviso = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut aviso);
            });
            return LRESULT(0);
        }
        SAIU => {
            com(|p| {
                p.sobre = None;
                p.acender();
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            com(|p| p.apertou = p.em(ponto(lp)));
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let onde = ponto(lp);
            let r = com(|p| {
                let apertou = p.apertou.take();
                p.controle = false;
                // Só vale o que desceu e subiu no mesmo programa.
                match p.em(onde).filter(|o| Some(o) == apertou.as_ref()) {
                    Some(Onde::Coluna(o)) => p.trocar_ordem(o),
                    Some(Onde::Programa(c)) => return (false, p.usar(&c)),
                    // A sombra do painel também é da janela dele.
                    None => return (apertou.is_none() && !dentro(&p.lugar(), onde), None),
                }
                (false, None)
            });
            let (fecha, vai) = r.unwrap_or((false, None));
            pedir(vai);
            if fecha {
                fechar();
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let passo = -((wp.0 >> 16) as u16 as i16 as i32).signum() * 3;
            // O lugar vem na tela, e não na janela.
            let mut onde = POINT { x: (lp.0 & 0xffff) as i16 as i32, y: (lp.0 >> 16 & 0xffff) as i16 as i32 };
            let _ = ScreenToClient(h, &mut onde);
            com(|p| {
                p.rolar(passo);
                p.sobre = p.em((onde.x as f32, onde.y as f32));
                p.repintar();
            });
            return LRESULT(0);
        }
        CHEGOU => {
            com(Painel::chegou);
            return LRESULT(0);
        }
        WM_TIMER if wp.0 == RELOGIO_DO_FIM => {
            let _ = KillTimer(h, RELOGIO_DO_FIM);
            if !aberto() {
                encerrar();
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

#[cfg(test)]
#[path = "programas_testes.rs"]
mod tests;

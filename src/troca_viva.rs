//! A LISTA DA TROCA DE APLICATIVO, VIVA: enquanto o menu está aberto, a janela que abre entra e a
//! que fecha sai na hora, pelos mesmos avisos do Windows que a barra ouve (`janelas_vivas`).
//!
//! O FOCO É DA JANELA, e não da posição: quando a lista muda, o cartão em foco continua o mesmo e
//! parado no lugar. Os cartões também não trocam de ordem com o menu aberto; a ordem de quem foi
//! usado por último vale ao abrir.
//!
//! FECHAR NÃO ESPERA: o cartão sai no aperto. Ele só volta se o programa perguntou alguma coisa
//! (salvar?) ou continua aberto depois de `TEIMA`.
use crate::alternar::{self, Janela};
use crate::console_model::Page;
use crate::janelas_vivas::{self, Dono, Retrato};
use crate::layout::{Screen, UiState};
use std::collections::HashSet;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

/// Quanto se espera, no máximo, pelo programa que não fechou nem perguntou nada.
const TEIMA: Duration = Duration::from_millis(700);
/// O cartão em foco sumiu sozinho: por um instante o X não vale, ou fecharia o vizinho.
const SUSTO: Duration = Duration::from_millis(300);

struct Fechando {
    janela: Janela,
    /// O lugar dela na lista, para voltar a ele.
    lugar: usize,
    desde: Instant,
    /// Já havia uma pergunta aberta antes do pedido: ela não diz nada sobre ele.
    perguntava: bool,
}

pub struct Troca {
    visto: Option<Arc<Retrato>>,
    fechando: Vec<Fechando>,
    /// Os ícones já pedidos nesta visita, e os que não existem.
    pedidos: HashSet<String>,
    sem_icone: HashSet<String>,
    prontos: (mpsc::Sender<Vec<String>>, mpsc::Receiver<Vec<String>>),
    sumiu: Option<Instant>,
}

impl Default for Troca {
    fn default() -> Self {
        Troca { visto: None, fechando: Vec::new(), pedidos: HashSet::new(), sem_icone: HashSet::new(), prontos: mpsc::channel(), sumiu: None }
    }
}

/// Onde os ícones ficam: o vetor da placa.
pub trait Icones {
    fn pedir(&mut self, chave: &str) -> i32;
    fn arte_nova(&mut self);
}
impl Icones for crate::cover_array::CoverArray {
    fn pedir(&mut self, chave: &str) -> i32 { crate::cover_array::CoverArray::pedir(self, chave) }
    fn arte_nova(&mut self) { crate::cover_array::CoverArray::arte_nova(self) }
}

/// A lista de janelas está na tela, em qualquer tema.
pub fn na_tela(ui: &UiState) -> bool {
    ui.screen == Screen::Console && ui.console.page == Page::Switcher || crate::ps5_guia::no_seletor(ui)
}

impl Troca {
    /// O menu abriu: a lista de agora, da mais recente para a mais antiga.
    pub unsafe fn abrir(&mut self, ui: &mut UiState, icones: &mut dyn Icones, propria: HWND) {
        icones.arte_nova();
        self.pedidos.clear();
        self.visto = None;
        let mut lista = alternar::listar(propria);
        lista.retain(|j| !self.fechando.iter().any(|f| f.janela.hwnd == j.hwnd));
        ui.janelas = lista;
        ui.console.janelas_mudaram(ui.janelas.len());
        self.icones(ui, icones);
    }

    /// A cada volta do laço. Devolve se a tela mudou.
    pub unsafe fn andar(&mut self, ui: &mut UiState, icones: &mut dyn Icones, aberta: bool) -> bool {
        janelas_vivas::ligar(Dono::Troca, aberta);
        let mut mudou = false;
        while let Ok(faltam) = self.prontos.1.try_recv() {
            self.sem_icone.extend(faltam);
            icones.arte_nova();
            self.icones(ui, icones);
            mudou = true;
        }
        if !aberta {
            self.visto = None;
            self.sumiu = None;
            self.fechando.retain(|f| f.desde.elapsed() < TEIMA);
            return false;
        }
        let Some(r) = janelas_vivas::retrato_da_troca() else { return mudou };
        if self.fechando.is_empty() && self.visto.as_ref().is_some_and(|v| Arc::ptr_eq(v, &r)) {
            return mudou;
        }
        let vivas = r.troca.as_deref().unwrap_or_default();
        let agora = Instant::now();
        let mut voltam = Vec::new();
        self.fechando.retain(|f| {
            let h = f.janela.hwnd;
            if !alternar::existe(h) {
                // Morreu, mas o retrato pode ser de um instante antes: até o próximo, ela continua fora.
                return vivas.iter().any(|j| j.hwnd == h);
            }
            let volta = agora - f.desde >= TEIMA || (!f.perguntava && alternar::pergunta(h));
            if volta {
                voltam.push((f.lugar, h));
            }
            !volta
        });
        let fechando: Vec<usize> = self.fechando.iter().map(|f| f.janela.hwnd).collect();
        let nova = acompanhar(&ui.janelas, vivas, &fechando, &voltam);
        self.visto = Some(r);
        if nova != ui.janelas {
            if trocar(ui, nova) {
                self.sumiu = Some(agora);
            }
            self.icones(ui, icones);
            mudou = true;
        }
        mudou
    }

    /// O X no cartão `i` (o 0 é o Matrix).
    pub unsafe fn fechar(&mut self, ui: &mut UiState, i: usize) {
        if i == 0 || i > ui.janelas.len() || self.sumiu.is_some_and(|t| t.elapsed() < SUSTO) {
            return;
        }
        let mut lista = ui.janelas.clone();
        let janela = lista.remove(i - 1);
        let h = janela.hwnd;
        trocar(ui, lista);
        let perguntava = alternar::pergunta(h);
        self.fechando.push(Fechando { janela, lugar: i - 1, desde: Instant::now(), perguntava });
        alternar::fechar(h);
        // Quem fecha avisa sozinho; quem pergunta, ou teima, não.
        let _ = std::thread::Builder::new().name("matrix-fechando".into()).spawn(move || {
            let ate = Instant::now() + TEIMA;
            while Instant::now() < ate && unsafe { alternar::existe(h) && (perguntava || !alternar::pergunta(h)) } {
                std::thread::sleep(Duration::from_millis(5));
            }
            crate::wake::notify();
        });
    }

    /// Os ícones: os que estão na placa já, e o resto sai do programa noutra thread.
    fn icones(&mut self, ui: &mut UiState, icones: &mut dyn Icones) {
        let mut novos = Vec::new();
        for j in ui.janelas.iter_mut().filter(|j| !j.icone.is_empty()) {
            if self.sem_icone.contains(&j.icone) {
                continue;
            }
            j.slot = icones.pedir(&j.icone);
            if j.slot < 0 && self.pedidos.insert(j.icone.clone()) {
                novos.push(j.icone.clone());
            }
        }
        if !novos.is_empty() {
            alternar::pedir_icones(novos, self.prontos.0.clone());
        }
    }
}

/// A lista de agora sem trocar ninguém de lugar: quem fechou sai, a nova entra na frente, e a que
/// volta (`voltam`: lugar e janela) entra onde estava.
fn acompanhar(atual: &[Janela], vivas: &[Janela], fechando: &[usize], voltam: &[(usize, usize)]) -> Vec<Janela> {
    let com_slot = |j: &Janela| {
        let mut j = j.clone();
        j.slot = atual.iter().find(|a| a.hwnd == j.hwnd && a.icone == j.icone).map_or(-1, |a| a.slot);
        j
    };
    let viva = |h: usize| vivas.iter().find(|j| j.hwnd == h);
    let volta = |h: usize| voltam.iter().any(|v| v.1 == h);
    let mut lista: Vec<Janela> = vivas
        .iter()
        .filter(|j| !atual.iter().any(|a| a.hwnd == j.hwnd) && !fechando.contains(&j.hwnd) && !volta(j.hwnd))
        .map(com_slot)
        .collect();
    let novas = lista.len();
    lista.extend(atual.iter().filter(|a| !fechando.contains(&a.hwnd)).filter_map(|a| viva(a.hwnd)).map(com_slot));
    for &(lugar, h) in voltam {
        if let Some(j) = viva(h).filter(|_| !lista.iter().any(|j| j.hwnd == h)) {
            lista.insert((novas + lugar).min(lista.len()), com_slot(j));
        }
    }
    lista
}

/// Troca a lista com o foco preso à janela dele. Devolve se a janela em foco sumiu.
fn trocar(ui: &mut UiState, nova: Vec<Janela>) -> bool {
    let antes = std::mem::replace(&mut ui.janelas, nova);
    if ui.console.page != Page::Switcher {
        return crate::ps5_guia::janelas_mudaram(ui, &antes);
    }
    let i = if ui.console.row == 1 { ui.console.pick } else { ui.console.selected };
    let em_foco = i.checked_sub(1).and_then(|i| antes.get(i)).map(|j| j.hwnd);
    let novo = em_foco.and_then(|h| ui.janelas.iter().position(|j| j.hwnd == h)).map(|n| n + 1);
    if let Some(n) = novo.filter(|n| *n != i) {
        if ui.console.row == 1 { ui.console.pick = n } else { ui.console.selected = n }
        // O carrossel vai junto: na tela, o cartão não sai do lugar.
        ui.motion.list.deslocar(n as f32 - i as f32);
    }
    ui.console.janelas_mudaram(ui.janelas.len());
    em_foco.is_some() && novo.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn j(h: usize) -> Janela {
        Janela { hwnd: h, titulo: format!("janela {h}"), icone: format!("app-icone:{h}"), slot: -1, ..Default::default() }
    }
    fn js(v: &[usize]) -> Vec<Janela> {
        v.iter().map(|h| j(*h)).collect()
    }
    fn hs(v: &[Janela]) -> Vec<usize> {
        v.iter().map(|j| j.hwnd).collect()
    }

    #[test]
    fn ninguem_troca_de_lugar_com_o_menu_aberto() {
        let atual = js(&[1, 2, 3, 4]);
        // Outra veio para a frente, uma fechou e uma nasceu.
        assert_eq!(hs(&acompanhar(&atual, &js(&[9, 4, 1, 3]), &[], &[])), [9, 1, 3, 4]);
        // A que está fechando ainda existe para o Windows, e não reaparece.
        assert_eq!(hs(&acompanhar(&js(&[1, 3, 4]), &js(&[1, 2, 3, 4]), &[2], &[])), [1, 3, 4]);
        // Perguntou se salva: volta para onde estava.
        assert_eq!(hs(&acompanhar(&js(&[1, 3, 4]), &js(&[2, 1, 3, 4]), &[], &[(1, 2)])), [1, 2, 3, 4]);
        assert_eq!(hs(&acompanhar(&js(&[1]), &js(&[2, 1, 7]), &[], &[(5, 2)])), [7, 1, 2]);
        assert!(acompanhar(&atual, &[], &[], &[]).is_empty());
    }

    #[test]
    fn o_titulo_novo_chega_e_o_icone_da_placa_fica() {
        let mut atual = js(&[1, 2]);
        atual[0].slot = 12;
        let mut vivas = js(&[2, 1]);
        vivas[1].titulo = "outro".into();
        let n = acompanhar(&atual, &vivas, &[], &[]);
        assert_eq!((n[0].hwnd, n[0].titulo.as_str(), n[0].slot, n[1].slot), (1, "outro", 12, -1));
        // Sem novidade, a lista é a mesma: nada é redesenhado.
        assert_eq!(acompanhar(&n, &vivas, &[], &[]), n);
    }

    #[test]
    fn o_foco_e_da_janela() {
        let mut ui = UiState { screen: Screen::Console, janelas: js(&[1, 2, 3]), ..Default::default() };
        ui.console.open(Page::Switcher);
        ui.console.selected = 2;
        ui.motion.list.snap(2.0);
        // Uma nova na frente: o foco anda com a janela 2, e o carrossel também.
        assert!(!trocar(&mut ui, js(&[9, 1, 2, 3])));
        assert_eq!((ui.console.selected, ui.motion.list.get(0.0)), (3, 3.0));
        // A de trás fechou: nada muda na tela.
        assert!(!trocar(&mut ui, js(&[9, 1, 2])));
        assert_eq!(ui.console.selected, 3);
        // A própria fechou: o foco fica na vizinha.
        assert!(trocar(&mut ui, js(&[9, 1])));
        assert_eq!(ui.console.selected, 2);
        // No Matrix (o primeiro cartão) ele não sai, e na barra de baixo vale o de onde desceu.
        ui.console.selected = 0;
        assert!(!trocar(&mut ui, js(&[5, 9, 1])));
        assert_eq!(ui.console.selected, 0);
        (ui.console.row, ui.console.pick, ui.console.selected) = (1, 3, 1);
        trocar(&mut ui, js(&[9, 1]));
        assert_eq!((ui.console.pick, ui.console.selected), (2, 1));
        trocar(&mut ui, vec![]);
        assert_eq!(ui.console.pick, 0);
    }
    #[derive(Default)]
    struct SemPlaca;
    impl Icones for SemPlaca {
        fn pedir(&mut self, _: &str) -> i32 { 3 }
        fn arte_nova(&mut self) {}
    }

    fn resumo(nome: &str, mut t: Vec<f64>) {
        t.sort_by(f64::total_cmp);
        eprintln!("{nome:<48} mediana {:>8.3} ms | p99 {:>8.3} | pior {:>8.3}", t[t.len() / 2], t[t.len() * 99 / 100], t[t.len() - 1]);
    }

    /// O menu de verdade com janelas de outros processos, na área de trabalho que ninguém vê
    /// (`scripts/area-separada.py`): a que some e aparece, a que fecha e a que pergunta.
    #[test]
    #[ignore = "só na área de trabalho separada"]
    fn a_troca_acompanha_as_janelas() {
        use crate::teste_duas_telas::Filho;
        use windows::Win32::UI::WindowsAndMessaging::*;
        assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
        unsafe {
            let mut filhos: Vec<Filho> = (0..3).map(|i| Filho::nascer(&format!("ajudante da troca {i}"))).collect();
            filhos.push(Filho::nascer("pergunta antes de fechar"));
            let dela = |i: usize| filhos[i].1 .0 as usize;
            let (mut ui, mut troca, mut placa) = (UiState { screen: Screen::Console, ..Default::default() }, Troca::default(), SemPlaca);
            ui.console.open(Page::Switcher);
            let t = Instant::now();
            troca.abrir(&mut ui, &mut placa, HWND::default());
            eprintln!("abrir a lista: {:.3} ms", t.elapsed().as_secs_f64() * 1e3);
            assert_eq!(hs(&ui.janelas).len(), 4);
            assert!(ui.janelas.iter().all(|j| j.slot == 3));
            // O foco numa que fica, enquanto outra some e aparece.
            let i = ui.janelas.iter().position(|j| j.hwnd == dela(0)).unwrap();
            ui.console.selected = i + 1;
            let foco = |ui: &UiState| ui.janelas[ui.console.selected - 1].hwnd;
            let mut esperar = |ui: &mut UiState, troca: &mut Troca, ok: &dyn Fn(&UiState) -> bool, max: u64| {
                let t = Instant::now();
                while !ok(ui) {
                    troca.andar(ui, &mut placa, true);
                    if t.elapsed() > Duration::from_millis(max) { return None; }
                    std::thread::yield_now();
                }
                Some(t.elapsed().as_secs_f64() * 1e3)
            };
            let mut avisos = Vec::new();
            for vez in 0..200 {
                let some = vez % 2 == 0;
                let h = filhos[1].1;
                let _ = ShowWindowAsync(h, if some { SW_HIDE } else { SW_SHOWNOACTIVATE });
                while IsWindowVisible(h).as_bool() == some { std::hint::spin_loop(); }
                let tem = |ui: &UiState| ui.janelas.iter().any(|j| j.hwnd == h.0 as usize);
                avisos.push(esperar(&mut ui, &mut troca, &|ui| tem(ui) != some, 3000).expect("a troca não viu a janela"));
                assert_eq!(foco(&ui), dela(0), "o foco saiu da janela");
            }
            resumo("a janela some ou aparece -> lista refeita", avisos);

            /* ---- fechar: sai já, e não reaparece enquanto morre ---- */
            let onde = |ui: &UiState, h: usize| ui.janelas.iter().position(|j| j.hwnd == h);
            let (h, i) = (dela(2), onde(&ui, dela(2)).unwrap());
            let t = Instant::now();
            troca.fechar(&mut ui, i + 1);
            eprintln!("fechar: o cartão sai em {:.3} ms", t.elapsed().as_secs_f64() * 1e3);
            assert!(onde(&ui, h).is_none());
            assert!(esperar(&mut ui, &mut troca, &|ui| onde(ui, h).is_some(), 1000).is_none(), "a fechada reapareceu");
            assert!(!alternar::existe(h) && troca.fechando.is_empty());

            /* ---- a que pergunta volta para o lugar dela, sem esperar o prazo ---- */
            let (h, i) = (dela(3), onde(&ui, dela(3)).unwrap());
            troca.fechar(&mut ui, i + 1);
            assert!(onde(&ui, h).is_none());
            let ms = esperar(&mut ui, &mut troca, &|ui| onde(ui, h).is_some(), 3000).expect("a que perguntou não voltou");
            eprintln!("perguntou se salva -> de volta à lista: {ms:.1} ms");
            assert!(ms < TEIMA.as_secs_f64() * 1e3, "esperou o prazo");
            assert_eq!(onde(&ui, h), Some(i));
            troca.andar(&mut ui, &mut placa, false);
            assert!(janelas_vivas::retrato_da_troca().is_none());
        }
    }

    /// As imagens ao vivo por cima de uma tela desenhada pela placa (aqui, a de software), FORA de
    /// todos os monitores: elas andam, crescem e apagam sem serem refeitas. `foto_da_troca`.
    #[test]
    #[ignore = "lê as janelas abertas de quem usa a máquina"]
    fn foto_da_troca() {
        use crate::smooth::{miniaturas::{self, Place, Thumbs}};
        use windows::core::{w, Interface};
        use windows::Win32::Foundation::*;
        use windows::Win32::Graphics::{Direct3D::*, Direct3D11::*, Dxgi::{Common::*, *}, Gdi::*};
        use windows::Win32::UI::WindowsAndMessaging::*;
        #[link(name = "user32")]
        extern "system" {
            fn PrintWindow(h: HWND, dc: HDC, como: u32) -> BOOL;
        }
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { DefWindowProcW(h, m, w, l) }
        unsafe {
            let fontes: Vec<isize> = alternar::listar_barra().iter().filter(|j| !IsIconic(HWND(j.hwnd as *mut _)).as_bool()).take(3).map(|j| j.hwnd as isize).collect();
            let (l, a) = (1920i32, 1080i32);
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("matrix-foto-da-troca"), ..Default::default() });
            let h = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("matrix-foto-da-troca"), w!("foto"), WS_POPUP, -32000, -32000, l, a, None, None, None, None).unwrap();
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            // A mesma forma da tela do Matrix: uma corrente de troca presa à janela.
            let (mut dev, mut ctx) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, None, D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx)).unwrap();
            let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.unwrap(), ctx.unwrap());
            let fabrica: IDXGIFactory2 = dev.cast::<IDXGIDevice>().unwrap().GetAdapter().unwrap().GetParent().unwrap();
            let desc = DXGI_SWAP_CHAIN_DESC1 { Width: l as u32, Height: a as u32, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, ..Default::default() };
            let sc = fabrica.CreateSwapChainForHwnd(&dev, h, &desc, None, None).unwrap();
            let quadro = || {
                let b: ID3D11Texture2D = sc.GetBuffer(0).unwrap();
                let mut v = None;
                dev.CreateRenderTargetView(&b, None, Some(&mut v)).unwrap();
                ctx.ClearRenderTargetView(v.as_ref().unwrap(), &[0.1, 0.35, 0.2, 1.0]);
                assert!(sc.Present(0, DXGI_PRESENT(0)).is_ok(), "a tela parou com as imagens por cima");
            };
            quadro();
            let memoria = || {
                use windows::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
                let mut m = PROCESS_MEMORY_COUNTERS::default();
                let _ = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut m, std::mem::size_of_val(&m) as u32);
                m.PagefileUsage
            };
            let antes = memoria();
            let t = Instant::now();
            miniaturas::warm();
            eprintln!("o compositor pronto (outra thread): {:.2} ms, {} KB", t.elapsed().as_secs_f64() * 1e3, (memoria() as i64 - antes as i64) / 1024);
            let mut minis = Thumbs::new(h.0 as isize);
            // O carrossel a `p` do meio, como a troca desenha.
            let lista = |p: f32, entra: f32| -> Vec<Place> {
                let mut ui = UiState { screen: Screen::Console, janelas: fontes.iter().map(|h| Janela { hwnd: *h as usize, ..Default::default() }).collect(), ..Default::default() };
                ui.console.open(Page::Switcher);
                ui.motion.list.snap(p);
                let mut v = crate::console_layout::imagens(&ui, l as f32, a as f32);
                v.iter_mut().for_each(|i| i.opacity = (0.55 + 0.45 * (1.0 - (fontes.iter().position(|f| *f == i.source).unwrap() as f32 + 1.0 - p).abs()).max(0.0)) * entra);
                v
            };
            let t = Instant::now();
            minis.animate(&lista(2.0, 1.0));
            eprintln!("primeiro quadro com {} imagens: {:.3} ms", lista(2.0, 1.0).len(), t.elapsed().as_secs_f64() * 1e3);
            eprintln!("tamanhos lidos: {:?}", minis.source_sizes());
            for vez in 0..3 {
                minis.release();
                let t = Instant::now();
                minis.animate(&lista(2.0, 1.0));
                eprintln!("abrir de novo ({vez}): {:.3} ms", t.elapsed().as_secs_f64() * 1e3);
            }
            let ids = minis.ids();
            let mut andar = Vec::new();
            for n in 0..600 {
                let v = lista(2.0 + (n as f32 / 40.0).sin() * 0.4, 1.0);
                let t = Instant::now();
                minis.animate(&v);
                andar.push(t.elapsed().as_secs_f64() * 1e3);
                quadro();
            }
            resumo("um quadro com elas andando", andar);
            assert_eq!(ids, minis.ids(), "uma imagem foi refeita só por andar");
            let v = lista(2.0, 1.0);
            minis.animate(&v);
            resumo("um quadro com elas paradas", (0..600).map(|_| { let t = Instant::now(); minis.animate(&v); t.elapsed().as_secs_f64() * 1e3 }).collect());
            std::thread::sleep(Duration::from_millis(400));
            let dc = GetDC(None);
            let mem = CreateCompatibleDC(dc);
            let bmp = CreateCompatibleBitmap(dc, l, a);
            SelectObject(mem, bmp);
            let ok = PrintWindow(h, mem, 2).as_bool();
            let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: l, biHeight: a, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut px = vec![0u8; (l * a * 4) as usize];
            GetDIBits(mem, bmp, 0, a as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
            let mut arq = b"BM".to_vec();
            for v in [54 + px.len() as u32, 0, 54, 40, l as u32, a as u32, 1 | 32 << 16, 0, px.len() as u32, 0, 0, 0, 0] { arq.extend(v.to_le_bytes()); }
            arq.extend(px);
            std::fs::write(r"E:\vtmp\troca.bmp", arq).unwrap();
            eprintln!("retrato {ok}");
            minis.release();
            assert!(minis.is_empty());
            quadro();
            drop(minis);
            let _ = DestroyWindow(h);
        }
    }
}

//! O SMOOTH (o app, github.com/fursonek/smooth) SAI DA FRENTE NO MODO LIVRE.
//!
//! Ele troca a barra do Windows pela dele, e a dele ficava por cima da do Matrix: duas barras
//! no mesmo pé de tela, uma disputando a frente com a outra. Enquanto a barra do Matrix está à
//! vista, as janelas do Smooth daquela tela ficam escondidas; depois voltam.
//!
//! SÓ AS JANELAS. O programa continua aberto, com as teclas e as configurações dele. Chamado
//! pelo teclado (a tecla Windows, o Alt+Tab), o painel aparece, e some de novo ao fechar.
//!
//! AS DUAS DE CADA TELA: a que desenha, do tamanho da tela, e a que recebe o clique, só do
//! tamanho do que está à vista. Pela altura da segunda se sabe o que o Smooth mostra: nada (com
//! algo em tela cheia ele se retira sozinho), a barra ou um painel.
//!
//! NADA SE PERDE: cada janela escondida leva uma marca nela mesma. Se o Matrix cair, o próximo
//! a abrir acha a marca e devolve a janela.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Nos testes é outra: o Smooth de quem usa o PC não entra neles.
const CLASSE: PCWSTR = if cfg!(test) { w!("SmoothShell-do-teste") } else { w!("SmoothShell") };
const MARCA: PCWSTR = w!("Matrix.Escondida");

/// Quanto esperar antes de devolver: o jogo ou a dashboard ainda estão chegando à frente.
const FOLGA: Duration = Duration::from_millis(400);
/// Com algo em tela cheia, o tempo de o Smooth se retirar sozinho.
const FOLGA_CHEIA: Duration = Duration::from_millis(1500);

/// As telas com a barra do Matrix, e desde quando são estas.
static TELAS: Mutex<(Vec<isize>, Option<Instant>)> = Mutex::new((Vec::new(), None));
/// Há (ou pode haver, de um Matrix que caiu) janela por devolver.
static PENDENTE: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mostra {
    Nada,
    Barra,
    Painel,
}

/// O que o Smooth tem à vista, pela altura da janela do clique. A barra dele tem 54 unidades, e
/// o fio que a chama de volta, 2.
fn mostra(altura: i32, dpi: u32) -> Mostra {
    match altura * 96 / dpi.max(96) as i32 {
        ..=10 => Mostra::Nada,
        11..=100 => Mostra::Barra,
        _ => Mostra::Painel,
    }
}

struct Janela {
    h: HWND,
    tela: isize,
    /// A que desenha: o clique a atravessa.
    desenha: bool,
}

unsafe fn janelas() -> Vec<Janela> {
    let mut v: Vec<Janela> = Vec::new();
    let mut antes = HWND::default();
    while let Ok(h) = FindWindowExW(None, antes, CLASSE, None) {
        if h.0.is_null() || v.iter().any(|j| j.h == h) {
            break;
        }
        v.push(Janela { h, tela: tela_de(h), desenha: GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT.0 != 0 });
        antes = h;
    }
    v
}

unsafe fn tela_de(h: HWND) -> isize {
    MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST).0 as isize
}

unsafe fn na_tela(todas: &[Janela], tela: isize) -> Mostra {
    let Some(j) = todas.iter().find(|j| j.tela == tela && !j.desenha) else { return Mostra::Nada };
    let mut r = RECT::default();
    let _ = GetWindowRect(j.h, &mut r);
    mostra(r.bottom - r.top, GetDpiForWindow(j.h))
}

unsafe fn esconder(h: HWND) {
    // Sem a marca (o Smooth como administrador, e nós não), não haveria como devolver.
    if IsWindowVisible(h).as_bool() && SetPropW(h, MARCA, HANDLE(1 as _)).is_ok() {
        PENDENTE.store(true, Ordering::Release);
        // Sem esperar: um Smooth travado não pode travar o Matrix.
        let _ = ShowWindowAsync(h, SW_HIDE);
    }
}

unsafe fn devolver(j: &Janela, estado: Mostra) {
    let _ = RemovePropW(j.h, MARCA);
    // Sem nada à vista, a que desenha já estaria escondida, e ele mesmo a mostra ao voltar.
    if !(j.desenha && estado == Mostra::Nada) {
        let _ = ShowWindowAsync(j.h, SW_SHOWNA);
    }
}

unsafe fn marcada(h: HWND) -> bool {
    !GetPropW(h, MARCA).0.is_null()
}

/// Chamada a cada volta do laço. `telas`: onde a barra do Matrix está à vista. `cheia`: há algo
/// em tela cheia na frente naquela tela?
pub fn acompanhar(telas: &[isize], agora: Instant, cheia: impl Fn(isize) -> bool) {
    let desde = {
        let mut t = TELAS.lock().unwrap_or_else(|e| e.into_inner());
        if t.1.is_none() || t.0 != telas {
            *t = (telas.to_vec(), Some(agora));
        }
        t.1.unwrap_or(agora)
    };
    if telas.is_empty() && !PENDENTE.swap(false, Ordering::AcqRel) {
        return;
    }
    unsafe {
        let todas = janelas();
        for j in &todas {
            let estado = na_tela(&todas, j.tela);
            let nossa = telas.contains(&j.tela);
            if nossa && estado != Mostra::Painel {
                esconder(j.h);
                continue;
            }
            if !marcada(j.h) {
                continue;
            }
            let ja = nossa || {
                let cheia = cheia(j.tela);
                // Retirado por causa do que está em tela cheia: uma janela a mais por cima do
                // jogo só atrapalharia. Fica para quando a tela cheia acabar.
                !(cheia && estado == Mostra::Nada) && agora.duration_since(desde) >= if cheia { FOLGA_CHEIA } else { FOLGA }
            };
            if ja {
                devolver(j, estado);
            } else {
                PENDENTE.store(true, Ordering::Release);
            }
        }
    }
}

/// Uma janela apareceu (da thread que ouve o Windows): se é a do Smooth voltando sozinha por
/// cima da nossa barra, some antes da próxima volta do laço.
pub fn apareceu(h: HWND) {
    unsafe {
        let mut nome = [0u16; 32];
        let n = GetClassNameW(h, &mut nome).max(0) as usize;
        if nome[..n] != *CLASSE.as_wide() {
            return;
        }
        let tela = tela_de(h);
        if TELAS.lock().unwrap_or_else(|e| e.into_inner()).0.contains(&tela) && na_tela(&janelas(), tela) != Mostra::Painel {
            esconder(h);
        }
    }
}

/// O Matrix está fechando: tudo volta já.
pub fn devolver_tudo() {
    *TELAS.lock().unwrap_or_else(|e| e.into_inner()) = (Vec::new(), None);
    unsafe {
        let todas = janelas();
        for j in todas.iter().filter(|j| marcada(j.h)) {
            devolver(j, na_tela(&todas, j.tela));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::GENERIC_ALL;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::StationsAndDesktops::{CreateDesktopW, SetThreadDesktop, DESKTOP_CONTROL_FLAGS};

    #[test]
    fn a_altura_diz_o_que_ele_mostra() {
        // Medido no Smooth 0.6.0, em 300%: retirado 1, o fio 6, a barra 162.
        assert_eq!([1, 6, 162, 1200].map(|a| mostra(a, 288)), [Mostra::Nada, Mostra::Nada, Mostra::Barra, Mostra::Painel]);
        assert_eq!([1, 2, 54, 400].map(|a| mostra(a, 96)), [Mostra::Nada, Mostra::Nada, Mostra::Barra, Mostra::Painel]);
    }

    unsafe extern "system" fn nada(h: HWND, m: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
        DefWindowProcW(h, m, w, l)
    }

    /// O par de janelas do Smooth, de mentira, numa área de trabalho que ninguém vê.
    #[test]
    fn some_com_a_nossa_barra_e_volta_sem_perder_nada() {
        unsafe {
            let area = CreateDesktopW(w!("matrix-teste-vizinho"), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None).unwrap();
            SetThreadDesktop(area).unwrap();
            let inst = GetModuleHandleW(None).unwrap();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(nada), hInstance: inst.into(), lpszClassName: CLASSE, ..Default::default() });
            let criar = |ex: WINDOW_EX_STYLE, a: i32| CreateWindowExW(ex | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, CLASSE, w!(""), WS_POPUP | WS_VISIBLE, 0, 0, 200, a, None, None, inst, None).unwrap();
            let (desenha, clique) = (criar(WS_EX_TRANSPARENT | WS_EX_LAYERED, 600), criar(WINDOW_EX_STYLE(0), 1));
            let dpi = GetDpiForWindow(clique) as i32;
            let altura = |logica: i32| SetWindowPos(clique, None, 0, 0, 200, (logica * dpi / 96).max(1), SWP_NOZORDER | SWP_NOACTIVATE).unwrap();
            let bombear = || {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            };
            let vis = || { bombear(); (IsWindowVisible(desenha).as_bool(), IsWindowVisible(clique).as_bool()) };
            let (tela, t0) = (tela_de(clique), Instant::now());
            let ms = |n: u64| t0 + Duration::from_millis(n);
            let (livre, cheia) = (|_: isize| false, |_: isize| true);

            // Sem a nossa barra ali, ninguém mexe nele.
            altura(54);
            acompanhar(&[], ms(0), livre);
            acompanhar(&[tela + 1], ms(0), livre);
            assert_eq!(vis(), (true, true));
            // A barra à vista: some, e some de novo quando ele se mostra.
            acompanhar(&[tela], ms(0), livre);
            assert_eq!(vis(), (false, false));
            let _ = ShowWindow(desenha, SW_SHOWNOACTIVATE);
            apareceu(desenha);
            assert_eq!(vis(), (false, false));
            // Um painel chamado pelo teclado aparece, e ao fechar some outra vez.
            altura(500);
            acompanhar(&[tela], ms(10), livre);
            assert_eq!(vis(), (true, true));
            apareceu(desenha);
            assert_eq!(vis(), (true, true), "o painel fica");
            altura(54);
            acompanhar(&[tela], ms(20), livre);
            assert_eq!(vis(), (false, false));
            // De volta à dashboard: espera ele se retirar, e nada aparece por cima dela.
            acompanhar(&[], ms(100), cheia);
            assert_eq!(vis(), (false, false));
            altura(0);
            acompanhar(&[], ms(9_000), cheia);
            assert_eq!(vis(), (false, false), "retirado, espera a tela cheia acabar");
            // Acabou: a do clique volta, e a que desenha é ele quem mostra.
            acompanhar(&[], ms(9_100), livre);
            assert_eq!(vis(), (false, true));
            assert!(!marcada(desenha) && !marcada(clique));
            // Da área de trabalho para o modo do teclado: voltam as duas, passada a folga.
            let _ = ShowWindow(desenha, SW_SHOWNOACTIVATE);
            altura(54);
            acompanhar(&[tela], ms(10_000), livre);
            acompanhar(&[], ms(10_100), livre);
            assert_eq!(vis(), (false, false));
            acompanhar(&[], ms(10_100) + FOLGA, livre);
            assert_eq!(vis(), (true, true));
            // Tela cheia de que ele não se retira: volta mesmo assim.
            acompanhar(&[tela], ms(20_000), livre);
            acompanhar(&[], ms(20_100), cheia);
            assert_eq!(vis(), (false, false));
            acompanhar(&[], ms(20_100) + FOLGA_CHEIA, cheia);
            assert_eq!(vis(), (true, true));
            // Fechando o Matrix: já.
            acompanhar(&[tela], ms(30_000), livre);
            assert_eq!(vis(), (false, false));
            devolver_tudo();
            assert_eq!(vis(), (true, true));
            // O Matrix que caiu deixou a marca: o próximo devolve.
            acompanhar(&[tela], ms(40_000), livre);
            assert_eq!(vis(), (false, false));
            *TELAS.lock().unwrap() = (Vec::new(), None);
            PENDENTE.store(true, Ordering::Release);
            acompanhar(&[], ms(50_000), livre);
            acompanhar(&[], ms(50_000) + FOLGA, livre);
            assert_eq!(vis(), (true, true));
            for h in [desenha, clique] {
                let _ = DestroyWindow(h);
            }
        }
    }
}

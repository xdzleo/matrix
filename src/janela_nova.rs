//! O WINDOWS AVISA QUANDO UMA JANELA NASCE OU VEM PARA A FRENTE, e é nessa hora que se procura o jogo
//! aberto por fora. Antes a procura era de 2 em 2 segundos: o jogo esperava em média um segundo para o
//! Matrix saber dele, e com o PC parado a procura rodava à toa.
//!
//! Só interessa a janela que pode ser de um jogo: a de um programa conhecido (navegador, Explorer) para
//! aqui, e o executável de cada processo só é olhado uma vez.
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Um aviso já foi mandado e ninguém o leu: os seguintes são o mesmo.
static MANDADO: AtomicBool = AtomicBool::new(false);
/// Quem ouve está esperando um jogo. Com um na sessão, os avisos param aqui.
static ESPERANDO: AtomicBool = AtomicBool::new(false);

thread_local! {
    static AVISAR: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    static SERVEM: RefCell<HashMap<(u32, u64), bool>> = RefCell::new(HashMap::new());
}

pub fn lido() { MANDADO.store(false, Ordering::Release); }
pub fn esperar(sim: bool) { ESPERANDO.store(sim, Ordering::Release); }

unsafe extern "system" fn evento(_: HWINEVENTHOOK, _: u32, h: HWND, objeto: i32, filho: i32, _: u32, _: u32) {
    if !ESPERANDO.load(Ordering::Acquire) || MANDADO.load(Ordering::Acquire) || h.0.is_null() || objeto != OBJID_WINDOW.0 || filho != 0 { return; }
    if GetAncestor(h, GA_ROOT) != h || !IsWindowVisible(h).as_bool() || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 { return; }
    let mut r = RECT::default();
    if GetWindowRect(h, &mut r).is_err() || r.right - r.left < 64 || r.bottom - r.top < 64 { return; }
    let pid = crate::bridge_win::dono(h);
    let Some(nasceu) = crate::bridge_win::nascido(pid) else { return };
    let serve = SERVEM.with(|v| {
        let mut v = v.borrow_mut();
        if v.len() > 512 { v.clear(); }
        *v.entry((pid, nasceu)).or_insert_with(|| crate::game_session::pid_pode_ser_jogo(pid))
    });
    if serve && !MANDADO.swap(true, Ordering::AcqRel) { AVISAR.with(|a| if let Some(a) = &*a.borrow() { a() }); }
}

/// Uma thread só para ouvir: `avisar` roda nela.
pub fn ouvir(avisar: impl Fn() + Send + 'static) {
    let _ = std::thread::Builder::new().name("matrix-janela-nova".into()).spawn(move || unsafe {
        AVISAR.with(|a| *a.borrow_mut() = Some(Box::new(avisar)));
        let fora = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        for qual in [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_SHOW] { let _ = SetWinEventHook(qual, qual, None, Some(evento), 0, 0, fora); }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 { DispatchMessageW(&m); }
    });
}

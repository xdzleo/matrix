//! O bloqueio do Matrix (ver `src/bloqueio/mod.rs`). Programa separado e pequeno: não carrega nada do
//! console, e se ele cair o Matrix continua, e o contrário também.
//!
//!     --bloquear [--depois suspender|hibernar]   tranca agora
//!     --teste N                                  tranca e se abre sozinho em N segundos
//!     --criar-pin                                escolhe ou troca o PIN
//!     --instalar-entrada, --tirar-entrada        a entrada no login do Windows (administrador)
//!     --atualizar-entrada                        leva para ela o que mudou nos ajustes
//!     --residente [--shell vitrine_shell.exe]    fica no ar e tranca na hora certa
//!     --ensaio [--teste N]                       a tela numa janela comum, sem trocar de área
//!
//! `--tela` é o próprio programa, chamado pelo guarda (`area`), e `--login` por `native/entrada`.
#![cfg_attr(not(any(debug_assertions, test)), windows_subsystem = "windows")]
#![allow(dead_code)]

#[path = "../barra_vidro.rs"] mod barra_vidro;
#[path = "../controller_family.rs"] mod controller_family;
#[path = "../input.rs"] mod input;
#[path = "../bloqueio/letras.rs"] mod text;
#[path = "../bloqueio/programa.rs"] mod bloqueio;
#[path = "../secrets.rs"] mod secrets;
#[path = "../smooth/mod.rs"] mod smooth;
#[path = "../update_store.rs"] mod update_store;
mod controller_glyphs { pub use crate::controller_family::{Family, Preference}; }
mod motion {
    /// Os "efeitos de animação" do Windows estão desligados?
    pub fn system_prefers_reduced() -> bool {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let mut ligados = windows::Win32::Foundation::BOOL(1);
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut ligados as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok() && !ligados.as_bool()
    }
}

use bloqueio::{ajustes::Ajustes, area, energia, entrada, residente, tela};
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;

fn dizer(r: Result<(), String>) -> i32 {
    r.map_or_else(|e| { eprintln!("bloqueio: {e}"); 1 }, |()| 0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let tem = |n: &str| args.iter().any(|a| a == n);
    let valor = |n: &str| args.windows(2).find(|a| a[0] == n).map(|a| a[1].as_str());
    let teste = valor("--teste").and_then(|v| v.parse().ok()).map(|s: u64| Duration::from_secs(s.clamp(1, 600)));
    let evento = |n: &str| valor(n).and_then(|v| v.parse::<usize>().ok()).map(|h| HANDLE(h as *mut _));
    unsafe {
        use windows::Win32::UI::HiDpi::*;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    let codigo = if tem("--tela") {
        tela::rodar(Ajustes::ler(), tela::Pedido { pronto: evento("--pronto"), vai: evento("--vai"), teste, ..Default::default() })
    } else if tem("--login") {
        tela::rodar(tela::ajustes_do_login(), tela::Pedido { login: true, ..Default::default() })
    } else if tem("--ensaio") {
        tela::rodar(Ajustes::ler(), tela::Pedido { teste: teste.or(Some(Duration::from_secs(60))), ensaio: true, ..Default::default() })
    } else if tem("--criar-pin") {
        tela::rodar(Ajustes::ler(), tela::Pedido { tarefa: tela::Tarefa::CriarPin, ..Default::default() })
    } else if tem("--instalar-entrada") {
        tela::rodar(Ajustes::ler(), tela::Pedido { tarefa: tela::Tarefa::Entrada, ..Default::default() })
    } else if tem("--tirar-entrada") {
        dizer(entrada::tirar())
    } else if tem("--atualizar-entrada") {
        dizer(entrada::atualizar(&Ajustes::ler()))
    } else if tem("--residente") {
        residente::rodar(valor("--shell").map(Into::into)).map_or(1, |()| 0)
    } else if tem("--bloquear") || teste.is_some() {
        let depois = match valor("--depois") {
            Some("suspender") => Some(energia::Acao::Suspender),
            Some("hibernar") => Some(energia::Acao::Hibernar),
            _ => None,
        };
        let fim = area::trancar(teste, || {
            if let Some(a) = depois {
                std::thread::spawn(move || {
                    std::thread::sleep(residente::ASSENTAR);
                    energia::fazer(a, false)
                });
            }
        });
        if fim == area::Fim::Entrou && Ajustes::ler().abrir_matrix {
            residente::abrir_o_matrix(valor("--shell").map(std::path::Path::new));
        }
        fim as i32
    } else {
        2
    };
    // Sem desmontar nada: o compositor não gosta de ser solto com a thread já indo embora.
    std::process::exit(codigo)
}

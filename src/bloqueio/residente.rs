//! O que fica no ar com o bloqueio ligado: tranca quando ninguém mexe, quando o PC vai dormir, quando
//! a tampa fecha e no atalho (Ctrl+Alt+L). Sem janela à vista; entre uma olhada e outra, dorme.
use super::ajustes::{arquivo, Ajustes};
use super::chamar::{Depois, CLASSE, TRANCAR};
use super::{area, energia, entrada};
use std::time::{Duration, SystemTime};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::SystemServices::GUID_LIDSWITCH_STATE_CHANGE;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::XboxController::{XInputGetState, XINPUT_STATE};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::*;

const OLHADA: u32 = 5000;

/// Trancar por ninguém mexer? `parado` em segundos.
fn hora_de_trancar(minutos: u32, parado: u64, ocupado: bool) -> bool {
    minutos > 0 && !ocupado && parado >= minutos as u64 * 60
}

/// Um jogo ou vídeo em tela cheia, ou um programa que pediu a tela acesa.
fn ocupado() -> bool {
    unsafe {
        let cheia = SHQueryUserNotificationState().is_ok_and(|q| [QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].contains(&q));
        let mut e = 0u32;
        let acesa = CallNtPowerInformation(SystemExecutionState, None, 0, Some(&mut e as *mut _ as _), 4).is_ok() && e & ES_DISPLAY_REQUIRED.0 != 0;
        cheia || acesa
    }
}

/// Há quantos segundos ninguém mexe no teclado nem no mouse.
fn parado() -> u64 {
    let mut i = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if unsafe { GetLastInputInfo(&mut i) }.as_bool() { unsafe { GetTickCount() }.wrapping_sub(i.dwTime) as u64 / 1000 } else { 0 }
}

/// Muda a cada toque num controle; o Windows não conta o controle como alguém mexendo.
fn controles() -> [u32; 4] {
    std::array::from_fn(|i| {
        let mut s = XINPUT_STATE::default();
        if unsafe { XInputGetState(i as u32, &mut s) } == 0 { s.dwPacketNumber } else { 0 }
    })
}

unsafe extern "system" fn janela(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        // O laço de `rodar` é quem tranca: aqui dentro, o Windows ficaria esperando a pessoa entrar.
        TRANCAR => pedir(Porque::Pedido(Depois::de(w.0))),
        WM_HOTKEY => pedir(Porque::Pedido(Depois::Nada)),
        WM_POWERBROADCAST if w.0 as u32 == PBT_APMSUSPEND => pedir(Porque::Dormir),
        WM_POWERBROADCAST if w.0 as u32 == PBT_POWERSETTINGCHANGE => {
            let s = &*(l.0 as *const POWERBROADCAST_SETTING);
            if s.PowerSetting == GUID_LIDSWITCH_STATE_CHANGE && s.Data[0] == 0 {
                pedir(Porque::Tampa);
            }
        }
        WM_CLOSE | WM_ENDSESSION => PostQuitMessage(0),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Porque {
    Pedido(Depois),
    Dormir,
    Tampa,
}

thread_local! {
    static PEDIDO: std::cell::Cell<Option<Porque>> = const { std::cell::Cell::new(None) };
}

fn pedir(p: Porque) {
    PEDIDO.set(Some(p));
}

fn quando() -> Option<SystemTime> {
    std::fs::metadata(arquivo()).and_then(|m| m.modified()).ok()
}

pub fn rodar(shell: Option<std::path::PathBuf>) -> Result<()> {
    unsafe {
        let _um = CreateMutexW(None, true, w!("Local\\Matrix.Bloqueio.Residente"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return Ok(());
        }
        let i = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(janela), hInstance: i.into(), lpszClassName: CLASSE, ..Default::default() });
        // O título é a versão: a de um Matrix atualizado troca esta.
        // Uma janela de verdade, escondida: as de só mensagem não recebem os avisos de energia.
        let h = CreateWindowExW(WS_EX_TOOLWINDOW, CLASSE, &HSTRING::from(env!("CARGO_PKG_VERSION")), WS_POPUP, 0, 0, 0, 0, None, None, i, None)?;
        let _ = RegisterHotKey(h, 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_L.0 as u32);
        let _ = RegisterPowerSettingNotification(HANDLE(h.0), &GUID_LIDSWITCH_STATE_CHANGE, DEVICE_NOTIFY_WINDOW_HANDLE);
        let (mut a, mut lido) = (Ajustes::ler(), quando());
        let (mut antes, mut mexeu) = (controles(), GetTickCount());
        SetTimer(h, 1, OLHADA, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let olhada = m.message == WM_TIMER;
            DispatchMessageW(&m);
            if olhada {
                let agora = quando();
                if agora != lido {
                    (a, lido) = (Ajustes::ler(), agora);
                }
                if !a.ligado {
                    return Ok(());
                }
                let c = controles();
                if c != antes {
                    (antes, mexeu) = (c, GetTickCount());
                }
            }
            let sem_controle = GetTickCount().wrapping_sub(mexeu) as u64 / 1000;
            let pedido = PEDIDO.take();
            let tranca = match pedido {
                Some(Porque::Pedido(_)) => true,
                Some(Porque::Dormir) => a.ao_dormir,
                Some(Porque::Tampa) => a.na_tampa,
                None => olhada && a.minutos > 0 && hora_de_trancar(a.minutos, parado().min(sem_controle), ocupado()),
            };
            if tranca {
                let depois = if let Some(Porque::Pedido(d)) = pedido { d } else { Depois::Nada };
                let entrou = trancar(depois);
                if entrou && a.abrir_matrix {
                    abrir_o_matrix(shell.as_deref());
                }
                // O que chegou com a tela trancada já passou.
                PEDIDO.set(None);
                mexeu = GetTickCount();
            }
        }
        Ok(())
    }
}

/// Com a nossa entrada no login do Windows, quem tranca é o Windows, e a tela dele é a nossa: é a
/// tranca de verdade do sistema. `true` se a pessoa já entrou, na nossa área.
pub fn trancar(depois: Depois) -> bool {
    let seguir = move || {
        let a = match depois {
            Depois::Nada => return,
            Depois::Suspender => energia::Acao::Suspender,
            Depois::Hibernar => energia::Acao::Hibernar,
        };
        std::thread::spawn(move || {
            std::thread::sleep(ASSENTAR);
            energia::fazer(a, false)
        });
    };
    if entrada::instalada() {
        if area::seguro().is_ok() {
            seguir();
        }
        return false;
    }
    area::trancar(None, seguir) == area::Fim::Entrou
}

pub fn abrir_o_matrix(shell: Option<&std::path::Path>) {
    if let Some(s) = shell.filter(|s| s.is_file()) {
        let _ = std::process::Command::new(s).current_dir(s.parent().unwrap_or(s)).spawn();
    }
}

/// O tempo que a tela precisa antes de o PC dormir por ordem nossa.
pub const ASSENTAR: Duration = Duration::from_millis(900);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_tranca_sozinho_se_ninguem_mexe_nem_assiste() {
        assert!(!hora_de_trancar(0, 99_999, false), "nunca é nunca");
        assert!(!hora_de_trancar(5, 299, false) && hora_de_trancar(5, 300, false));
        assert!(!hora_de_trancar(5, 9_999, true), "jogo ou vídeo");
    }
}

//! O GUARDA: põe a tela de bloqueio numa área de trabalho só dela e decide quando voltar.
//!
//! A área nova nasce vazia: sem barra, sem Explorer, sem as janelas de ninguém. É o que o próprio
//! Windows faz com a tela dele. A tela roda noutro processo (`--tela`), e o guarda só espera por ela:
//!
//! * saiu com `ENTROU`: volta para a área de trabalho;
//! * saiu com qualquer outra coisa, ou morreu: tranca pelo Windows ANTES de voltar (`seguro`);
//! * o guarda morreu: a tela percebe na hora e faz o papel dele (`sem_guarda`);
//! * alguém trocou de área com ela no ar (o Ctrl+Alt+Del cancelado, por exemplo): volta para a nossa.
use super::chamar::{area_na_frente as na_frente, windows_trancado, PADRAO};
use super::tela::ENTROU;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::*;

/// Quanto a tela tem para ficar pronta. Passou, tranca pelo Windows.
const PRAZO: Duration = Duration::from_secs(8);
/// De quem está trancando, do começo ao fim.
const GUARDA: PCWSTR = w!("Local\\Matrix.Bloqueio");

struct Dono(HANDLE);
impl Drop for Dono {
    fn drop(&mut self) {
        unsafe { let _ = CloseHandle(self.0); }
    }
}

/// O processo da tela.
struct Filho(Dono);
impl Filho {
    fn matar(&self) {
        unsafe { let _ = TerminateProcess(self.0 .0, 1); }
    }
    fn codigo(&self) -> Option<i32> {
        let mut c = 0;
        unsafe { GetExitCodeProcess(self.0 .0, &mut c) }.ok().map(|()| c as i32)
    }
}

struct Area(HDESK);
impl Drop for Area {
    fn drop(&mut self) {
        unsafe { let _ = CloseDesktop(self.0); }
    }
}

fn padrao() -> Result<Area> {
    unsafe { OpenDesktopW(w!("Default"), DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_SWITCHDESKTOP.0).map(Area) }
}

/// Um evento que o processo filho herda.
fn evento() -> Result<Dono> {
    let s = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, bInheritHandle: true.into(), ..Default::default() };
    unsafe { CreateEventW(Some(&s), true, false, PCWSTR::null()).map(Dono) }
}

/// Volta para a área de trabalho, insistindo: com o Windows trancado por cima, só depois que ele abre.
fn voltar() {
    loop {
        if na_frente().as_deref() == Some(PADRAO) {
            return;
        }
        if let Ok(a) = padrao() {
            let _ = unsafe { SwitchDesktop(a.0) };
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// O bloqueio do Windows: no lugar do nosso, ou com a nossa tela dentro dele (`native/entrada`).
pub fn seguro() -> Result<()> {
    unsafe { LockWorkStation()? };
    // A ordem é só um pedido: espera ele trancar mesmo antes de largar a nossa.
    let fim = Instant::now() + Duration::from_secs(5);
    while !windows_trancado() && Instant::now() < fim {
        std::thread::sleep(Duration::from_millis(20));
    }
    if windows_trancado() { Ok(()) } else { Err(E_FAIL.into()) }
}

/// A nossa não serve mais: entrega ao Windows. Se ele não trancou daqui, tranca da área de trabalho.
/// O teste ao vivo só volta: ele promete abrir sozinho, dê no que der.
fn largar(teste: bool) {
    if teste {
        return voltar();
    }
    let trancou = seguro().is_ok();
    voltar();
    if !trancou {
        let _ = seguro();
    }
}

/// Na tela: espera o guarda morrer. O Windows larga a trava de quem morre, e sem ele ninguém traria a
/// pessoa de volta depois do PIN.
pub fn sem_guarda(teste: bool) {
    unsafe {
        let Ok(h) = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, GUARDA).map(Dono) else { return };
        if !morreu(&h) {
            return;
        }
    }
    largar(teste);
    std::process::exit(1)
}

/// Só volta quando o dono da trava se vai. `false`: não deu para esperar.
unsafe fn morreu(trava: &Dono) -> bool {
    [WAIT_ABANDONED, WAIT_OBJECT_0].contains(&WaitForSingleObject(trava.0, INFINITE))
}

/// Como acabou.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fim {
    Entrou,
    /// A nossa não deu certo, e o bloqueio do Windows entrou no lugar.
    PeloWindows,
    /// O PC já estava trancado, ou já havia uma tela nossa.
    JaEstava,
}

/// Tranca e só volta quando a pessoa entrar. `trancou` roda uma vez, com a tela já na frente.
/// `teste`: a tela se abre sozinha depois desse tempo.
pub fn trancar(teste: Option<Duration>, trancou: impl FnOnce()) -> Fim {
    unsafe {
        let Ok(unica) = CreateMutexW(None, true, GUARDA).map(Dono) else { return Fim::JaEstava };
        if GetLastError() == ERROR_ALREADY_EXISTS || na_frente().as_deref() != Some(PADRAO) || windows_trancado() {
            return Fim::JaEstava;
        }
        let r = tentar(teste, trancou);
        drop(unica);
        match r {
            Ok(true) => Fim::Entrou,
            Ok(false) => Fim::PeloWindows,
            Err(e) => {
                eprintln!("bloqueio: {e}");
                largar(teste.is_some());
                Fim::PeloWindows
            }
        }
    }
}

unsafe fn tentar(teste: Option<Duration>, trancou: impl FnOnce()) -> Result<bool> {
    let nome = format!("MatrixBloqueio-{}", GetCurrentProcessId());
    let area = Area(CreateDesktopW(&HSTRING::from(&nome), None, None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None)?);
    let (pronto, vai) = (evento()?, evento()?);
    let filho = abrir(&nome, &pronto, &vai, teste)?;
    let processo = filho.0 .0;
    let ate = |h: &Dono, prazo: Duration| WaitForMultipleObjects(&[h.0, processo], false, prazo.as_millis() as u32) == WAIT_OBJECT_0;
    if !ate(&pronto, PRAZO) || SwitchDesktop(area.0).is_err() {
        filho.matar();
        return Err(E_FAIL.into());
    }
    SetEvent(vai.0)?;
    trancou();
    let nasceu = Instant::now();
    loop {
        if WaitForSingleObject(processo, 150) == WAIT_OBJECT_0 {
            break;
        }
        // Voltou para a de trabalho com a tela no ar: a nossa toma a frente de novo.
        if na_frente().as_deref() == Some(PADRAO) && !windows_trancado() {
            let _ = SwitchDesktop(area.0);
        }
        // O teste ao vivo abre de qualquer jeito, mesmo com a tela parada.
        if teste.is_some_and(|t| nasceu.elapsed() > t + Duration::from_secs(4)) {
            filho.matar();
            voltar();
            return Ok(true);
        }
    }
    let entrou = filho.codigo() == Some(ENTROU);
    if entrou { voltar() } else { largar(teste.is_some()) }
    Ok(entrou)
}

/// Este mesmo programa, na área nova.
unsafe fn abrir(area: &str, pronto: &Dono, vai: &Dono, teste: Option<Duration>) -> Result<Filho> {
    let mut linha = format!("\"{}\" --tela --pronto {} --vai {}", std::env::current_exe().unwrap_or_default().display(), pronto.0 .0 as usize, vai.0 .0 as usize);
    if let Some(t) = teste {
        linha += &format!(" --teste {}", t.as_secs());
    }
    let mut linha: Vec<u16> = linha.encode_utf16().chain(Some(0)).collect();
    let mut area: Vec<u16> = format!("WinSta0\\{area}").encode_utf16().chain(Some(0)).collect();
    // Só os dois eventos passam para o filho.
    let mut herda = [pronto.0, vai.0];
    let mut n = 0;
    let _ = InitializeProcThreadAttributeList(LPPROC_THREAD_ATTRIBUTE_LIST::default(), 1, 0, &mut n);
    let mut memoria = vec![0u8; n];
    let lista = LPPROC_THREAD_ATTRIBUTE_LIST(memoria.as_mut_ptr() as _);
    InitializeProcThreadAttributeList(lista, 1, 0, &mut n)?;
    let feito = UpdateProcThreadAttribute(lista, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, Some(herda.as_mut_ptr() as _), std::mem::size_of_val(&herda), None, None).and_then(|()| {
        let s = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOEXW>() as u32, lpDesktop: PWSTR(area.as_mut_ptr()), ..Default::default() },
            lpAttributeList: lista,
        };
        let mut p = PROCESS_INFORMATION::default();
        CreateProcessW(None, PWSTR(linha.as_mut_ptr()), None, None, true, EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW, None, None, &s.StartupInfo, &mut p)?;
        let _ = CloseHandle(p.hThread);
        Ok(Filho(Dono(p.hProcess)))
    });
    DeleteProcThreadAttributeList(lista);
    feito
}

#[cfg(test)]
mod tests {
    /// Só olha: a área de trabalho de quem roda o teste continua onde está.
    #[test]
    fn sabe_qual_area_esta_na_frente() {
        assert!(super::na_frente().is_none_or(|n| !n.is_empty()));
    }

    #[test]
    fn a_tela_percebe_o_guarda_que_morre() {
        use super::*;
        let nome = HSTRING::from(format!("Local\\Matrix.Teste.Guarda.{}", std::process::id()));
        let (n, (tem, veja), (morre, ordem)) = (nome.clone(), std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let guarda = std::thread::spawn(move || {
            let h = unsafe { CreateMutexW(None, true, &n) }.unwrap();
            tem.send(()).unwrap();
            let _ = ordem.recv();
            // Vai embora sem soltar a trava, como quem é morto.
            let _ = h;
        });
        veja.recv().unwrap();
        let h = Dono(unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &nome) }.unwrap());
        assert_eq!(unsafe { WaitForSingleObject(h.0, 50) }, WAIT_TIMEOUT, "com ele vivo, espera");
        morre.send(()).unwrap();
        guarda.join().unwrap();
        assert!(unsafe { morreu(&h) });
    }
}

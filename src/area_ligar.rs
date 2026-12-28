//! O lado do Matrix: abre o processo da área de trabalho, abre de novo se ele cair, e o fecha quando a pessoa
//! desliga a opção. Uma thread que dorme até um dos dois acontecer; com a opção desligada, nem ela existe.
use super::*;

static LIGADA: AtomicBool = AtomicBool::new(false);
static PARA: AtomicUsize = AtomicUsize::new(0);
/// Caiu tantas vezes seguidas: a do Windows fica, até a pessoa desligar e ligar.
const QUEDAS: usize = 3;
const EM: Duration = Duration::from_secs(120);

/// Chamada a cada volta do laço: sem mudança, é uma comparação.
pub fn manter(sim: bool) {
    if LIGADA.swap(sim, Ordering::AcqRel) == sim {
        return;
    }
    unsafe {
        if sim {
            let Ok(e) = CreateEventW(None, true, false, None) else { return };
            PARA.store(e.0 as usize, Ordering::Release);
            let e = e.0 as usize;
            let _ = std::thread::Builder::new().name("matrix-area".into()).stack_size(256 << 10).spawn(move || cuidar(HANDLE(e as *mut _)));
        } else {
            let e = PARA.swap(0, Ordering::AcqRel);
            if e != 0 {
                let _ = SetEvent(HANDLE(e as *mut _));
            }
        }
    }
}

/// O Matrix está fechando. O processo da área também espera por isso, e sai mesmo que daqui ninguém avise.
pub fn encerrar() {
    manter(false);
}

unsafe fn cuidar(para: HANDLE) {
    let mut quedas: Vec<Instant> = Vec::new();
    while let Some(p) = nascer() {
        let quem = WaitForMultipleObjects(&[para, p], false, INFINITE);
        if quem != WAIT_EVENT(1) {
            fechar(p);
            let _ = CloseHandle(p);
            break;
        }
        let mut c = 0;
        let _ = GetExitCodeProcess(p, &mut c);
        let _ = CloseHandle(p);
        quedas.retain(|q| q.elapsed() < EM);
        quedas.push(Instant::now());
        eprintln!("area: o processo saiu ({c:#x})");
        if quedas.len() >= QUEDAS || WaitForSingleObject(para, 1000) == WAIT_OBJECT_0 {
            break;
        }
    }
    let _ = CloseHandle(para);
}

unsafe fn nascer() -> Option<HANDLE> {
    let eu = std::env::current_exe().ok()?;
    let args = [OsString::from(ARG), std::process::id().to_string().into()];
    let p = crate::elevacao::abrir_comum(&eu, &args, eu.parent()?);
    if p.is_none() {
        eprintln!("area: não houve como abrir sem ser administrador; fica a do Windows");
    }
    p
}

/// Pede para sair, e só insiste se ela não responder.
unsafe fn fechar(p: HANDLE) {
    let mut h = HWND::default();
    while let Ok(j) = FindWindowExW(None, h, MESTRE, None) {
        let mut pid = 0;
        GetWindowThreadProcessId(j, Some(&mut pid));
        if pid == GetProcessId(p) {
            let _ = PostMessageW(j, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        h = j;
    }
    if WaitForSingleObject(p, 2000) != WAIT_OBJECT_0 {
        let _ = TerminateProcess(p, 1);
    }
}

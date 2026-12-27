//! Um LogonUI de mentira: carrega a peça como o Windows carrega, digita na tela que ela abre e confere
//! o que ela entregaria. Não registra nada e não entra em sessão nenhuma. Rodar numa área separada
//! (`scripts/area-separada.py`), com o `matrix_bloqueio.exe` ao lado deste programa.
use matrix_entrada::{cofre, senha, DllCanUnloadNow, DllGetClassObject};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authentication::Identity::KERB_INTERACTIVE_UNLOCK_LOGON;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static AVISOS: AtomicU32 = AtomicU32::new(0);

#[implement(ICredentialProviderEvents)]
struct Ouvido;
impl ICredentialProviderEvents_Impl for Ouvido_Impl {
    fn CredentialsChanged(&self, c: usize) -> Result<()> {
        assert_eq!(c, 77);
        AVISOS.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn janela() -> Option<HWND> {
    unsafe { FindWindowW(w!("Matrix.Bloqueio"), None).ok().filter(|h| IsWindowVisible(*h).as_bool()) }
}
fn ate(s: u64, f: impl Fn() -> bool) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(s) {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}
fn digitar(s: &str) {
    let h = janela().expect("a tela");
    s.encode_utf16().for_each(|c| unsafe { PostMessageW(h, WM_CHAR, WPARAM(c as usize), LPARAM(0)).unwrap() });
}

unsafe fn nova(cenario: CREDENTIAL_PROVIDER_USAGE_SCENARIO) -> ICredentialProvider {
    let mut f = None::<IClassFactory>;
    DllGetClassObject(&cofre::CLSID, &IClassFactory::IID, &mut f as *mut _ as _).unwrap();
    let p: ICredentialProvider = f.unwrap().CreateInstance(None).unwrap();
    p.SetUsageScenario(cenario, 0).unwrap();
    let e: ICredentialProviderEvents = Ouvido.into();
    p.Advise(&e, 77).unwrap();
    p
}

unsafe fn quantas(p: &ICredentialProvider) -> (u32, bool) {
    let (mut n, mut d, mut a) = (9, 0, BOOL(0));
    p.GetCredentialCount(&mut n, &mut d, &mut a).unwrap();
    (n, a.as_bool())
}

/// O que o Windows levaria: (tipo, usuário, senha).
unsafe fn levar(p: &ICredentialProvider) -> (ICredentialProviderCredential, Option<(i32, String, String)>) {
    let c = p.GetCredentialAt(0).unwrap();
    let (mut r, mut s, mut t, mut i) = (Default::default(), Default::default(), PWSTR::null(), Default::default());
    c.GetSerialization(&mut r, &mut s, &mut t, &mut i).unwrap();
    if r != CPGSR_RETURN_CREDENTIAL_FINISHED {
        return (c, None);
    }
    let b = std::slice::from_raw_parts(s.rgbSerialization, s.cbSerialization as usize);
    let k = std::ptr::read_unaligned(b.as_ptr() as *const KERB_INTERACTIVE_UNLOCK_LOGON);
    let x = |t: windows::Win32::Security::Authentication::Identity::LSA_UNICODE_STRING| {
        let de = t.Buffer.0 as usize;
        String::from_utf16(&b[de..de + t.Length as usize].chunks(2).map(|p| u16::from_le_bytes([p[0], p[1]])).collect::<Vec<_>>()).unwrap()
    };
    let v = (k.Logon.MessageType.0, x(k.Logon.UserName), x(k.Logon.Password));
    CoTaskMemFree(Some(s.rgbSerialization as _));
    (c, Some(v))
}

unsafe fn resultado(c: &ICredentialProviderCredential, r: i32) {
    let (mut t, mut i) = (PWSTR::null(), Default::default());
    c.ReportResult(NTSTATUS(r), NTSTATUS(0), &mut t, &mut i).unwrap();
}

fn main() {
    let casa = std::env::temp_dir().join(format!("matrix-entrada-{}", std::process::id()));
    std::env::set_var("ProgramData", &casa);
    std::fs::create_dir_all(cofre::pasta()).unwrap();
    let eu = std::env::var("USERNAME").unwrap();
    let gravar = |livre: bool| std::fs::write(cofre::arquivo_do_dono(), serde_json::to_vec(&cofre::Dono { usuario: eu.clone(), dominio: "PC".into(), sid: "S-1-5-21-1".into(), livre }).unwrap()).unwrap();
    let quedas = || std::fs::read_to_string(cofre::arquivo_das_quedas()).unwrap_or_default();
    std::fs::write(cofre::pasta().join("senha-de-teste.txt"), "antiga").unwrap();
    std::fs::write(cofre::arquivo_dos_ajustes(), "{}").unwrap();
    gravar(false);
    senha::definir("2580").unwrap();
    std::fs::rename(senha::arquivo(), cofre::arquivo_do_pin()).unwrap();
    let ok = |n: &str| println!("ok    {n}");
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // O PIN certo: o Windows é avisado, leva a senha uma vez só, e a tela sai sozinha.
        let p = nova(CPUS_UNLOCK_WORKSTATION);
        assert_eq!(quantas(&p), (0, false));
        assert!(ate(15, || janela().is_some()), "a tela abriu");
        std::thread::sleep(Duration::from_millis(400));
        digitar("1111\r");
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!((AVISOS.load(Ordering::SeqCst), quantas(&p)), (0, (0, false)), "errado não entrega nada");
        digitar("2580\r");
        assert!(ate(5, || AVISOS.load(Ordering::SeqCst) == 1), "avisou");
        assert_eq!(quantas(&p), (1, true));
        let (c, l) = levar(&p);
        assert_eq!(l, Some((7, eu.clone(), "antiga".into())));
        assert_eq!((quantas(&p), levar(&p).1), ((0, false), None), "uma vez só");
        ok("o PIN certo entrega a conta, uma vez só");

        // O Windows recusa a senha guardada: a tela pede a nova, e ela passa a ser a guardada.
        resultado(&c, 0xC000_006Au32 as i32);
        drop(c);
        std::thread::sleep(Duration::from_millis(600));
        digitar("nova senha\r");
        assert!(ate(5, || AVISOS.load(Ordering::SeqCst) == 2), "avisou da escrita");
        let (c, l) = levar(&p);
        assert_eq!(l.unwrap().2, "nova senha");
        assert!(janela().is_some(), "só sai quando o Windows aceita");
        resultado(&c, 0);
        assert!(ate(5, || janela().is_none()), "a tela saiu");
        assert_eq!((std::fs::read_to_string(cofre::pasta().join("senha-de-teste.txt")).unwrap(), quedas()), ("nova senha".into(), "0".into()));
        p.UnAdvise().unwrap();
        drop((c, p));
        ok("senha trocada: pede a nova uma vez e guarda");

        // Dispensada pelo Windows: some, e não conta como queda. Ao ligar o PC o pacote é outro.
        let p = nova(CPUS_LOGON);
        assert!(ate(15, || janela().is_some()));
        std::thread::sleep(Duration::from_millis(400));
        digitar("2580\r");
        assert!(ate(5, || quantas(&p).0 == 1));
        let (c, l) = levar(&p);
        assert_eq!(l.unwrap().0, 2);
        p.UnAdvise().unwrap();
        drop((c, p));
        assert!(ate(5, || janela().is_none()));
        assert!(ate(5, || quedas() == "0"), "{}", quedas());
        ok("no boot o pacote é o de entrar, e a dispensa não é queda");

        // Entrar sem PIN, escolhido por um administrador.
        gravar(true);
        let p = nova(CPUS_LOGON);
        assert!(ate(15, || janela().is_some()));
        std::thread::sleep(Duration::from_millis(400));
        digitar(" ");
        assert!(ate(5, || quantas(&p).0 == 1));
        let (c, _) = levar(&p);
        resultado(&c, 0);
        assert!(ate(5, || janela().is_none()));
        p.UnAdvise().unwrap();
        drop((c, p));
        gravar(false);
        ok("sem PIN, uma tecla entra");

        // Três quedas seguidas: na quarta vez, só a entrada do Windows.
        for n in 1..=3 {
            let p = nova(CPUS_UNLOCK_WORKSTATION);
            assert!(ate(15, || janela().is_some()), "queda {n}");
            let mut pid = 0;
            GetWindowThreadProcessId(janela().unwrap(), Some(&mut pid));
            let h = windows::Win32::System::Threading::OpenProcess(windows::Win32::System::Threading::PROCESS_TERMINATE, false, pid).unwrap();
            windows::Win32::System::Threading::TerminateProcess(h, 9).unwrap();
            assert!(ate(5, || janela().is_none()));
            std::thread::sleep(Duration::from_millis(900));
            assert_eq!(quedas(), n.to_string());
            p.UnAdvise().unwrap();
        }
        let p = nova(CPUS_UNLOCK_WORKSTATION);
        assert!(!ate(2, || janela().is_some()), "desistiu");
        assert_eq!(quantas(&p), (0, false));
        drop(p);
        ok("depois de três quedas só a do Windows");

        // Trocar a senha e o administrador não passam por aqui, e a DLL pode sair.
        let mut f = None::<IClassFactory>;
        DllGetClassObject(&cofre::CLSID, &IClassFactory::IID, &mut f as *mut _ as _).unwrap();
        let p: ICredentialProvider = f.unwrap().CreateInstance(None).unwrap();
        assert!(p.SetUsageScenario(CPUS_CREDUI, 0).is_err() && p.SetUsageScenario(CPUS_CHANGE_PASSWORD, 0).is_err());
        drop(p);
        assert!(ate(3, || DllCanUnloadNow() == S_OK), "nada ficou vivo");
        ok("nada fica vivo");
    }
    let _ = std::fs::remove_dir_all(casa);
}

//! DOCUMENTO, LINK E APP DA LOJA SEM PEDIR AO EXPLORER.
//!
//! O Matrix é administrador, e o que ele abre não pode ser. `abrir_direto` cria sozinho o processo dos
//! programas; o resto precisa do Windows para saber quem atende (o programa do PDF, o navegador, o app da
//! Loja). Quem pergunta aqui é um processo nosso com os direitos comuns da pessoa: ele chama a mesma função
//! que o Explorer chama, e sai. O aviso do arquivo que veio da internet, a pergunta do administrador e o
//! "abrir com" são dessa função, e aparecem iguais.
//!
//! O EXPLORER FICA COMO VOLTA: sem os direitos comuns, com o processo recusado ou com um erro, o pedido vai
//! para ele, que também é quem conta o erro à pessoa. Se ela mesma disse não, ninguém pergunta de novo.
use std::ffi::OsString;
use windows::core::{Error, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SW_SHOWNORMAL};

/// `vitrine.exe --abrir-comum <tela> <pasta> <parâmetros> <o quê>`
pub const ARG: &str = "--abrir-comum";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pedido {
    pub o_que: String,
    pub parametros: String,
    /// A pasta de trabalho; vazia, a do Windows.
    pub pasta: String,
    /// O monitor onde a janela nasce; 0, o Windows decide.
    pub tela: isize,
}

const FEITO: i32 = 0;
const DESISTIU: i32 = 1;
const FALHOU: i32 = 2;
const COM_PODER: i32 = 3;

impl Pedido {
    fn argumentos(&self) -> Vec<OsString> {
        [ARG, &self.tela.to_string(), &self.pasta, &self.parametros, &self.o_que].iter().map(OsString::from).collect()
    }
    /// Os argumentos, já sem o nosso.
    fn ler(a: &[OsString]) -> Option<Self> {
        let [tela, pasta, parametros, o_que] = a else { return None };
        let s = |o: &OsString| o.to_str().map(str::to_string);
        let p = Self { o_que: s(o_que)?, parametros: s(parametros)?, pasta: s(pasta)?, tela: tela.to_str()?.parse().ok()? };
        (!p.o_que.is_empty()).then_some(p)
    }
}

/// O processo comum: abre e sai com a resposta.
pub fn processo(a: &[OsString]) -> i32 {
    // Com poderes demais, o programa aberto os herdaria.
    if crate::elevacao::elevado() {
        return COM_PODER;
    }
    let Some(p) = Pedido::ler(a) else { return FALHOU };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        // A frente que o Matrix nos passou é de quem vamos abrir.
        let _ = AllowSetForegroundWindow(u32::MAX);
        match executar(&p) {
            Ok(()) => FEITO,
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => DESISTIU,
            Err(e) => {
                eprintln!("abrir comum: {e}");
                FALHOU
            }
        }
    }
}

unsafe fn executar(p: &Pedido) -> Result<()> {
    if let Some(app) = da_loja(&p.o_que).filter(|_| p.parametros.is_empty()) {
        let quem: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
        let _ = CoAllowSetForegroundWindow(&quem, None);
        return quem.ActivateApplication(&HSTRING::from(app), PCWSTR::null(), AO_NONE).map(|_| ());
    }
    let (o_que, parametros, pasta) = (HSTRING::from(&p.o_que), HSTRING::from(&p.parametros), HSTRING::from(&p.pasta));
    let ou_nada = |s: &HSTRING| if s.is_empty() { PCWSTR::null() } else { PCWSTR(s.as_ptr()) };
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // Só volta com tudo entregue, porque este processo acaba em seguida. O erro, quem mostra é o Explorer.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | SEE_MASK_FLAG_LOG_USAGE,
        lpFile: PCWSTR(o_que.as_ptr()),
        lpParameters: ou_nada(&parametros),
        lpDirectory: ou_nada(&pasta),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    if p.tela != 0 {
        i.fMask |= SEE_MASK_HMONITOR;
        i.Anonymous.hMonitor = HANDLE(p.tela as *mut _);
    }
    ShellExecuteExW(&mut i)
}

/// O nome do app da Loja: o que tem `!`. Os outros da pasta de apps são programas, e a função comum os abre.
fn da_loja(o_que: &str) -> Option<&str> {
    const PASTA: &str = r"shell:appsfolder\";
    let n = o_que.get(..PASTA.len()).filter(|c| c.eq_ignore_ascii_case(PASTA))?.len();
    Some(&o_que[n..]).filter(|a| a.contains('!'))
}

/// Pede para abrir. `false`: nada foi pedido, e quem chamou segue pelo Explorer. Depois de um `true`, se não
/// der certo, `volta` é chamada noutra thread.
pub fn pedir(p: Pedido, volta: impl FnOnce(&Pedido) + Send + 'static) -> bool {
    if cfg!(test) {
        return false;
    }
    std::env::current_exe().is_ok_and(|eu| pedir_a(&eu, p, volta))
}

fn pedir_a(eu: &std::path::Path, p: Pedido, volta: impl FnOnce(&Pedido) + Send + 'static) -> bool {
    let Some(h) = crate::abrir_direto::ajudante(eu, &p.argumentos()).map(std::mem::ManuallyDrop::new) else { return false };
    // A espera pode ser longa: a pessoa lendo o aviso do Windows. Sem a thread, ninguém volta ao Explorer, e só.
    let h = h.0 .0 as isize;
    let _ = std::thread::Builder::new().name("matrix-abrir-volta".into()).spawn(move || unsafe {
        use windows::Win32::System::Threading::*;
        let h = crate::elevacao::Fecha(HANDLE(h as *mut _));
        WaitForSingleObject(h.0, INFINITE);
        let mut c = FALHOU as u32;
        let _ = GetExitCodeProcess(h.0, &mut c);
        if !matches!(c as i32, FEITO | DESISTIU) {
            eprintln!("abrir comum: saiu com {c}; vai pelo Explorer");
            volta(&p);
        }
    });
    true
}

#[cfg(test)]
#[path = "abrir_comum_testes.rs"]
mod testes;

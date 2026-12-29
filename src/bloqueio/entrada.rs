//! Pôr e tirar a entrada do Matrix no login do Windows (`native/entrada`). Pede administrador.
//!
//! O QUE MUDA NO PC, e volta ao tirar:
//! * uma pasta em Arquivos de Programas com a DLL e a tela, separada da do Matrix: uma atualização pela
//!   metade nunca mexe na porta do PC;
//! * uma pasta de dados que só o sistema e um administrador abrem;
//! * o registro da DLL como provedor de entrada, SEM filtro: os do Windows continuam todos;
//! * a cortina do Windows (a tela com o relógio dele) desligada, porque a nossa já é uma.
use super::ajustes::Ajustes;
use super::cofre::{self, Dono};
use super::imagem::{self, Papel};
use super::senha;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT};
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::CreateDirectoryW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

type Feito<T = ()> = std::result::Result<T, String>;

const DLL: &str = "matrix_entrada.dll";
const TELA: &str = "matrix_bloqueio.exe";
const PROVEDORES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\Credential Providers";
const CORTINA: (PCWSTR, PCWSTR) = (w!(r"SOFTWARE\Policies\Microsoft\Windows\Personalization"), w!("NoLockScreen"));

fn clsid() -> String {
    format!("{{{:?}}}", cofre::CLSID)
}
fn chave_do_provedor() -> HSTRING {
    format!(r"{PROVEDORES}\{}", clsid()).into()
}
fn chave_da_classe() -> HSTRING {
    format!(r"SOFTWARE\Classes\CLSID\{}", clsid()).into()
}

fn casa() -> PathBuf {
    std::env::var_os("ProgramFiles").map_or_else(|| PathBuf::from(r"C:\Program Files"), PathBuf::from).join("Matrix Entrada")
}

pub fn instalada() -> bool {
    unsafe {
        let mut k = HKEY::default();
        let tem = RegOpenKeyExW(HKEY_LOCAL_MACHINE, &chave_do_provedor(), 0, KEY_READ, &mut k).is_ok();
        if tem {
            let _ = RegCloseKey(k);
        }
        tem
    }
}

fn escrever(chave: &HSTRING, nome: PCWSTR, v: &str) -> Feito {
    let b: Vec<u16> = v.encode_utf16().chain(Some(0)).collect();
    unsafe { RegSetKeyValueW(HKEY_LOCAL_MACHINE, chave, nome, REG_SZ.0, Some(b.as_ptr() as _), std::mem::size_of_val(&b[..]) as u32) }.ok().map_err(|e| e.message())
}

fn apagar(chave: &HSTRING) -> Feito {
    match unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, chave) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        e => Err(e.to_hresult().message()),
    }
}

fn sid() -> Feito<String> {
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).map_err(|e| e.message())?;
        let (mut b, mut n) = ([0u64; 32], 0);
        let r = GetTokenInformation(t, TokenUser, Some(b.as_mut_ptr() as _), std::mem::size_of_val(&b) as u32, &mut n).and_then(|()| {
            let mut s = PWSTR::null();
            ConvertSidToStringSidW((*(b.as_ptr() as *const TOKEN_USER)).User.Sid, &mut s)?;
            let texto = s.to_string().unwrap_or_default();
            let _ = LocalFree(HLOCAL(s.0 as _));
            Ok(texto)
        });
        let _ = CloseHandle(t);
        r.map_err(|e| e.message())
    }
}

/// A pasta dos dados, nova e fechada. Uma que já estivesse lá pode ter sido feita por outra pessoa.
fn pasta_fechada() -> Feito {
    let p = cofre::pasta();
    if p.exists() {
        std::fs::remove_dir_all(&p).map_err(|e| format!("Não deu para refazer a pasta da entrada: {e}"))?;
    }
    unsafe {
        let mut d = PSECURITY_DESCRIPTOR::default();
        // Dono e acesso só para os administradores e o sistema, sem herdar nada.
        ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"), SDDL_REVISION_1, &mut d, None).map_err(|e| e.message())?;
        let s = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: d.0, bInheritHandle: false.into() };
        let r = CreateDirectoryW(&HSTRING::from(p.as_path()), Some(&s));
        let _ = LocalFree(HLOCAL(d.0));
        r.map_err(|e| format!("Não deu para criar a pasta da entrada: {}", e.message()))
    }
}

/// O login roda estes programas como o sistema: quem pudesse trocá-los mandaria no PC. Só um
/// administrador escreve aqui, e nem a conta que criou os arquivos muda isso.
fn so_administrador_escreve(p: &Path) -> Feito {
    unsafe {
        let mut d = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(w!("O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)(A;OICI;RC;;;OW)"), SDDL_REVISION_1, &mut d, None).map_err(|e| e.message())?;
        let (mut dono, mut lista, mut tem, mut padrao) = (PSID::default(), std::ptr::null_mut(), false.into(), false.into());
        let r = GetSecurityDescriptorOwner(d, &mut dono, &mut padrao)
            .and_then(|()| GetSecurityDescriptorDacl(d, &mut tem, &mut lista, &mut padrao))
            .and_then(|()| {
                let oque = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
                SetNamedSecurityInfoW(&HSTRING::from(p), SE_FILE_OBJECT, oque, dono, PSID::default(), Some(lista), None).ok()
            });
        let _ = LocalFree(HLOCAL(d.0));
        r.map_err(|e| format!("Não deu para fechar a pasta da entrada: {}", e.message()))
    }
}

/// A DLL e a tela que vieram com o Matrix.
fn origem() -> Feito<[PathBuf; 2]> {
    let eu = std::env::current_exe().map_err(|e| e.to_string())?;
    // Ao lado, na versão instalada; em `media`, na pasta em que o Matrix é compilado.
    let dll = [DLL.into(), Path::new("media/bloqueio").join(DLL)].iter().map(|d: &PathBuf| eu.with_file_name(d)).find(|p| p.is_file());
    Ok([dll.ok_or("A peça da entrada não veio com esta versão")?, eu])
}

fn copiar_programas() -> Feito {
    let casa = casa();
    std::fs::create_dir_all(&casa).map_err(|e| e.to_string())?;
    so_administrador_escreve(&casa)?;
    for (de, nome) in origem()?.iter().zip([DLL, TELA]) {
        let para = casa.join(nome);
        if de == &para || iguais(de, &para) {
            continue;
        }
        // Em uso não se escreve por cima, mas se troca de nome.
        let velho = casa.join(format!("{nome}.velho"));
        let _ = std::fs::remove_file(&velho);
        let _ = std::fs::rename(&para, &velho);
        if let Err(e) = std::fs::copy(de, &para) {
            let _ = std::fs::rename(&velho, &para);
            return Err(format!("Não deu para copiar {nome}: {e}"));
        }
        let _ = std::fs::remove_file(&velho);
    }
    Ok(())
}

fn iguais(a: &Path, b: &Path) -> bool {
    matches!((std::fs::read(a), std::fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

/// O jeito da tela e o papel de parede de agora: na entrada, o Windows ainda não sabe os da pessoa.
fn copiar_ajustes(a: &Ajustes) -> Feito {
    let papel = a.papel.clone().filter(|p| p.is_file()).map_or_else(|| imagem::atual(0, 0), Papel::Arquivo);
    let mut a = a.clone();
    a.papel = None;
    if let Papel::Arquivo(p) = papel {
        let para = cofre::pasta().join("papel");
        if std::fs::copy(p, &para).is_ok() {
            a.papel = Some(para);
        }
    }
    a.gravar_em(&cofre::arquivo_dos_ajustes()).map_err(|e| e.to_string())
}

fn copiar_pin() -> Feito {
    if senha::tem_pin() { senha::copiar(&cofre::arquivo_do_pin()) } else { Ok(()) }
}

fn cortina(desligar: bool) -> Feito {
    let guardado = cofre::pasta().join("cortina.txt");
    let (chave, nome) = CORTINA;
    unsafe {
        if desligar {
            let (mut v, mut n) = (0u32, 4u32);
            let tinha = RegGetValueW(HKEY_LOCAL_MACHINE, chave, nome, RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)).is_ok();
            std::fs::write(guardado, if tinha { v.to_string() } else { String::new() }).map_err(|e| e.to_string())?;
            return RegSetKeyValueW(HKEY_LOCAL_MACHINE, chave, nome, REG_DWORD.0, Some(&1u32 as *const _ as _), 4).ok().map_err(|e| e.message());
        }
        // Sem o arquivo, não fomos nós que mexemos.
        let Ok(antes) = std::fs::read_to_string(guardado) else { return Ok(()) };
        match antes.trim().parse::<u32>() {
            Ok(v) => RegSetKeyValueW(HKEY_LOCAL_MACHINE, chave, nome, REG_DWORD.0, Some(&v as *const _ as _), 4).ok().map_err(|e| e.message()),
            Err(_) => match RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, chave, nome) {
                ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
                e => Err(e.to_hresult().message()),
            },
        }
    }
}

/// Tudo pronto antes, e o registro por último: até ele, o login do Windows não mudou em nada.
pub fn instalar(senha_do_windows: &str, a: &Ajustes) -> Feito {
    let livre = a.entrada == super::ajustes::Entrada::Livre;
    if !livre && !senha::tem_pin() {
        return Err("Crie um PIN antes".into());
    }
    if instalada() {
        tirar()?;
    }
    let feito = (|| {
        copiar_programas()?;
        pasta_fechada()?;
        copiar_ajustes(a)?;
        copiar_pin()?;
        cofre::guardar(Some(senha_do_windows)).map_err(|e| format!("O Windows não guardou a senha: {}", e.message()))?;
        let dono = Dono { usuario: senha::usuario(), dominio: std::env::var("USERDOMAIN").unwrap_or_else(|_| ".".into()), sid: sid()?, livre };
        super::ajustes::gravar_json(&cofre::arquivo_do_dono(), &dono).map_err(|e| e.to_string())?;
        cortina(true)?;
        escrever(&chave_da_classe(), PCWSTR::null(), "Matrix")?;
        let servidor = HSTRING::from(format!(r"{}\InprocServer32", chave_da_classe()));
        escrever(&servidor, PCWSTR::null(), &casa().join(DLL).to_string_lossy())?;
        escrever(&servidor, w!("ThreadingModel"), "Apartment")?;
        escrever(&chave_do_provedor(), PCWSTR::null(), "Matrix")
    })();
    if feito.is_err() {
        let _ = tirar();
    }
    feito
}

/// O registro primeiro: daí em diante o login já é só o do Windows, mesmo que o resto falhe.
pub fn tirar() -> Feito {
    let mut r = apagar(&chave_do_provedor());
    r = r.and(apagar(&chave_da_classe()));
    r = r.and(cortina(false));
    r = r.and(cofre::guardar(None).or_else(|e| if e.code() == STATUS_OBJECT_NAME_NOT_FOUND.to_hresult() { Ok(()) } else { Err(e) }).map_err(|e| e.message()));
    for p in [cofre::pasta(), casa()] {
        if p.exists() {
            // A DLL pode ainda estar em uso por uma tela trancada: fica, sem registro ela não vale nada.
            let _ = std::fs::remove_dir_all(p);
        }
    }
    r
}

/// O que mudou nos ajustes, no papel, no PIN ou na versão, se a entrada está instalada.
pub fn atualizar(a: &Ajustes) -> Feito {
    if !instalada() {
        return Ok(());
    }
    copiar_programas().and(copiar_ajustes(a)).and(copiar_pin()).and(apertar(a))
}
/// Quem passou de "qualquer botão" para PIN ou senha passa também aqui. O contrário, não: afrouxar a porta do PC pede a senha,
/// e isso é pôr a entrada de novo.
fn apertar(a: &Ajustes) -> Feito {
    let Some(d) = cofre::dono().filter(|d| d.livre && a.entrada != super::ajustes::Entrada::Livre) else { return Ok(()) };
    super::ajustes::gravar_json(&cofre::arquivo_do_dono(), &Dono { livre: false, ..d }).map_err(|e| format!("A entrada do Windows continua sem pedir nada: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_chaves_sao_as_do_windows() {
        assert_eq!(clsid(), "{6D617472-6978-4B1E-9D2A-E27A0B10C0E1}");
        assert!(chave_do_provedor().to_string().ends_with(r"\Credential Providers\{6D617472-6978-4B1E-9D2A-E27A0B10C0E1}"));
        assert!(sid().unwrap().starts_with("S-1-5-"));
        assert!(!instalada() || casa().exists());
    }
}

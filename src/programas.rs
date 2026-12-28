//! OS PROGRAMAS INSTALADOS, para desinstalar daqui: a mesma lista das Configurações do Windows.
//!
//! DE ONDE VEM. Os programas comuns se registram em `Uninstall` (o PC em 64 bits, em 32 bits e a pessoa); os da
//! Loja, no gerenciador de pacotes. O que o Windows esconde da lista dele (componentes, atualizações, partes de
//! outro programa) não aparece aqui.
//!
//! QUEM DESINSTALA É O PRÓPRIO PROGRAMA, com a linha de comando que ele registrou. O Matrix roda como
//! administrador e não passa isso adiante: a linha vai num processo comum (`--desinstalar`), e se o
//! desinstalador precisa de mais, quem pergunta é o Windows. NENHUMA PASTA É APAGADA POR AQUI.
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;

pub const ARG: &str = "--desinstalar";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Como {
    /// O programa e os argumentos, como ele os escreveu.
    Comando { exe: PathBuf, args: String },
    /// O nome completo do pacote da Loja.
    Loja(String),
}

/// De onde sai o ícone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Icone {
    #[default]
    Nenhum,
    Arquivo(PathBuf, i32),
    /// `shell:AppsFolder\...`.
    App(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Programa {
    /// Quem ele é, de uma leitura para a outra.
    pub chave: String,
    pub nome: String,
    pub versao: String,
    pub de_quem: String,
    /// Em bytes; 0 se ninguém disse.
    pub tamanho: u64,
    /// `aaaammdd`; 0 se ninguém disse.
    pub data: u32,
    pub icone: Icone,
    pub como: Como,
    /// A pasta do pacote da Loja, para medir o tamanho.
    pub pasta: Option<PathBuf>,
}

/* ---------------- as chaves Uninstall ---------------- */

const ONDE: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
/// As três listas, com o nome que separa a mesma chave em duas delas.
const LISTAS: [(HKEY, REG_SAM_FLAGS, &str); 3] = [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, "pc64"), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, "pc32"), (HKEY_CURRENT_USER, REG_SAM_FLAGS(0), "pessoa")];

struct Chave(HKEY);
impl Drop for Chave {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Chave {
    fn abrir(pai: HKEY, nome: &str, como: REG_SAM_FLAGS) -> Option<Chave> {
        let mut k = HKEY::default();
        unsafe { RegOpenKeyExW(pai, &HSTRING::from(nome), 0, como, &mut k) }.is_ok().then_some(Chave(k))
    }
    fn texto(&self, nome: &str) -> String {
        let nome = HSTRING::from(nome);
        unsafe {
            let mut n = 0u32;
            let marcas = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
            if RegGetValueW(self.0, None, &nome, marcas, None, None, Some(&mut n)).is_err() || n < 2 {
                return String::new();
            }
            let mut b = vec![0u16; n as usize / 2 + 1];
            let mut n = (b.len() * 2) as u32;
            if RegGetValueW(self.0, None, &nome, marcas, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).is_err() {
                return String::new();
            }
            let fim = b.iter().position(|c| *c == 0).unwrap_or(b.len());
            String::from_utf16_lossy(&b[..fim]).trim().to_string()
        }
    }
    fn numero(&self, nome: &str) -> u32 {
        let (mut v, mut n) = (0u32, 4u32);
        let li = unsafe { RegGetValueW(self.0, None, &HSTRING::from(nome), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n)) }.is_ok();
        if li { v } else { 0 }
    }
    /// As subchaves, com a hora em que cada uma mudou.
    fn filhas(&self) -> Vec<(String, FILETIME)> {
        let mut v = Vec::new();
        for i in 0.. {
            let (mut b, mut n, mut quando) = ([0u16; 256], 256u32, FILETIME::default());
            let r = unsafe { RegEnumKeyExW(self.0, i, PWSTR(b.as_mut_ptr()), &mut n, None, PWSTR::null(), None, Some(&mut quando)) };
            if r == ERROR_NO_MORE_ITEMS {
                break;
            }
            if r.is_ok() {
                v.push((String::from_utf16_lossy(&b[..n as usize]), quando));
            } else if r != ERROR_MORE_DATA {
                break;
            }
        }
        v
    }
}

/// O que a chave diz, para decidir sem o registro (e nos testes).
#[derive(Clone, Debug, Default)]
struct Ficha {
    id: String,
    nome: String,
    versao: String,
    de_quem: String,
    icone: String,
    comando: String,
    data: String,
    kb: u32,
    do_sistema: bool,
    sem_remover: bool,
    msi: bool,
    pai: String,
    tipo: String,
}

impl Ficha {
    fn ler(k: &Chave, id: &str) -> Ficha {
        let pai = k.texto("ParentKeyName");
        Ficha {
            id: id.into(),
            nome: k.texto("DisplayName"),
            versao: k.texto("DisplayVersion"),
            de_quem: k.texto("Publisher"),
            icone: k.texto("DisplayIcon"),
            comando: k.texto("UninstallString"),
            data: k.texto("InstallDate"),
            kb: k.numero("EstimatedSize"),
            do_sistema: k.numero("SystemComponent") == 1,
            sem_remover: k.numero("NoRemove") == 1,
            msi: k.numero("WindowsInstaller") == 1,
            pai: if pai.is_empty() { k.texto("ParentDisplayName") } else { pai },
            tipo: k.texto("ReleaseType"),
        }
    }

    /// Está na lista do Windows?
    fn aparece(&self) -> bool {
        let atualizacao = ["Security Update", "Update Rollup", "Hotfix", "Update"].iter().any(|t| self.tipo.eq_ignore_ascii_case(t));
        !self.nome.is_empty() && !self.do_sistema && !self.sem_remover && self.pai.is_empty() && !atualizacao
    }

    fn como(&self, existe: impl Fn(&Path) -> bool) -> Option<Como> {
        // O do Windows Installer é sempre este, escreva o que escrever a linha: muitas abrem o "reparar".
        if self.msi && e_guid(&self.id) {
            return Some(Como::Comando { exe: do_sistema("msiexec.exe"), args: format!("/X{}", self.id) });
        }
        separar(&self.comando, existe).map(|(exe, args)| Como::Comando { exe, args })
    }
}

fn e_guid(s: &str) -> bool {
    s.len() == 38 && s.starts_with('{') && s.ends_with('}') && s[1..37].bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
}

fn do_sistema(nome: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32").join(nome)
}

fn expandir(s: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    if !s.contains('%') {
        return s.into();
    }
    let s = HSTRING::from(s);
    unsafe {
        let mut b = vec![0u16; ExpandEnvironmentStringsW(&s, None) as usize + 1];
        ExpandEnvironmentStringsW(&s, Some(&mut b));
        String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
    }
}

/// O programa e os argumentos de uma linha de desinstalação. Os argumentos ficam como estão: cada desinstalador
/// lê os dele do seu jeito.
///
/// MUITAS LINHAS VÊM SEM ASPAS, com espaço no caminho (`C:\Program Files\X\un.exe /S`). O Windows, ali, tentaria
/// antes um `C:\Program.exe`; aqui vale o primeiro pedaço que termina em `.exe` e existe.
pub fn separar(linha: &str, existe: impl Fn(&Path) -> bool) -> Option<(PathBuf, String)> {
    let linha = expandir(linha.trim());
    let achar = |nome: &str| -> Option<PathBuf> {
        let nome = nome.trim();
        let p = PathBuf::from(nome);
        if p.is_absolute() {
            return existe(&p).then_some(p);
        }
        // Sem pasta só vale o que é do Windows (`MsiExec.exe`, `rundll32.exe`): outro nome seria adivinhar.
        if nome.is_empty() || nome.contains(['\\', '/', ':']) {
            return None;
        }
        let nome = if nome.to_lowercase().ends_with(".exe") { nome.to_string() } else { format!("{nome}.exe") };
        Some(do_sistema(&nome)).filter(|p| existe(p))
    };
    if let Some(resto) = linha.strip_prefix('"') {
        let (exe, args) = resto.split_once('"')?;
        return Some((achar(exe)?, args.trim().into()));
    }
    let fim = |i: usize| linha[i..].chars().next().is_none_or(|c| c == ' ' || c == '\t' || c == '"');
    // O tamanho em bytes não muda: só as letras de `.exe` são trocadas.
    let baixa = linha.to_ascii_lowercase();
    for ext in [".exe", ".bat", ".cmd"] {
        for (i, _) in baixa.match_indices(ext) {
            let i = i + ext.len();
            if fim(i) {
                if let Some(p) = achar(&linha[..i]) {
                    return Some((p, linha[i..].trim().into()));
                }
            }
        }
    }
    let (exe, args) = linha.split_once([' ', '\t']).unwrap_or((&linha, ""));
    Some((achar(exe)?, args.trim().into()))
}

/// `caminho,3`, `"caminho",-101` ou só o caminho.
fn separar_icone(s: &str) -> Option<(PathBuf, i32)> {
    let s = expandir(s.trim());
    let (p, n) = match s.rsplit_once(',') {
        Some((p, n)) if n.trim().parse::<i32>().is_ok() => (p, n.trim().parse().unwrap_or(0)),
        _ => (s.as_str(), 0),
    };
    let p = p.trim().trim_matches('"');
    (!p.is_empty()).then(|| (p.into(), n))
}

/// O ícone que o Windows Installer guardou deste produto.
fn icone_do_msi(id: &str) -> Option<String> {
    let k = Chave::abrir(HKEY_CLASSES_ROOT, &format!(r"Installer\Products\{}", embaralhar(id)), KEY_READ)?;
    Some(k.texto("ProductIcon")).filter(|s| !s.is_empty())
}

/// O Installer guarda o GUID com os três primeiros grupos de trás para a frente e o resto trocado aos pares.
fn embaralhar(id: &str) -> String {
    let g: Vec<&str> = id.trim_matches(['{', '}']).split('-').collect();
    if g.len() != 5 {
        return String::new();
    }
    let pares = |s: &str| s.as_bytes().chunks(2).flat_map(|p| p.iter().rev()).map(|b| *b as char).collect::<String>();
    let mut v: String = g[..3].iter().flat_map(|s| s.chars().rev()).collect();
    v += &pares(g[3]);
    v += &pares(g[4]);
    v.to_uppercase()
}

fn data_de(s: &str, quando: FILETIME) -> u32 {
    let d: u32 = if s.len() == 8 { s.parse().unwrap_or(0) } else { 0 };
    if (1..=12).contains(&(d / 100 % 100)) && (1..=31).contains(&(d % 100)) && d > 19900000 {
        return d;
    }
    dia(quando)
}

/// O dia, no relógio da pessoa.
fn dia(quando: FILETIME) -> u32 {
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        if quando.dwHighDateTime == 0 || FileTimeToSystemTime(&quando, &mut u).is_err() || SystemTimeToTzSpecificLocalTime(None, &u, &mut l).is_err() {
            return 0;
        }
    }
    l.wYear as u32 * 10000 + l.wMonth as u32 * 100 + l.wDay as u32
}

fn comuns() -> Vec<Programa> {
    let mut v: Vec<Programa> = Vec::new();
    for (raiz, lado, lista) in LISTAS {
        let Some(k) = Chave::abrir(raiz, ONDE, KEY_READ | lado) else { continue };
        for (id, quando) in k.filhas() {
            let Some(c) = Chave::abrir(k.0, &id, KEY_READ | lado) else { continue };
            let f = Ficha::ler(&c, &id);
            if !f.aparece() {
                continue;
            }
            let Some(como) = f.como(|p| p.is_file()) else { continue };
            // Um Windows de 64 bits mostra algumas chaves nas duas listas.
            if v.iter().any(|p| p.nome == f.nome && p.versao == f.versao && p.como == como) {
                continue;
            }
            let icone = separar_icone(&f.icone).filter(|i| i.0.is_file()).or_else(|| f.msi.then(|| icone_do_msi(&id)).flatten().and_then(|s| separar_icone(&s))).map_or(Icone::Nenhum, |(p, n)| Icone::Arquivo(p, n));
            v.push(Programa { chave: format!("{lista}:{id}"), nome: f.nome, versao: f.versao, de_quem: f.de_quem, tamanho: f.kb as u64 * 1024, data: data_de(&f.data, quando), icone, como, pasta: None });
        }
    }
    v
}

/* ---------------- os da Loja ---------------- */

fn da_loja() -> Result<Vec<Programa>> {
    use windows::ApplicationModel::PackageSignatureKind;
    use windows::Management::Deployment::{PackageManager, PackageTypes};
    crate::elevacao::mta();
    let mut v = Vec::new();
    // Vazio é a pessoa que está usando o PC.
    for p in PackageManager::new()?.FindPackagesByUserSecurityIdWithPackageTypes(&HSTRING::new(), PackageTypes::Main)? {
        let um = || -> Result<Option<Programa>> {
            if p.IsFramework()? || p.IsResourcePackage()? || p.SignatureKind()? == PackageSignatureKind::System {
                return Ok(None);
            }
            let id = p.Id()?;
            let pasta = p.InstalledLocation().and_then(|l| l.Path()).map(|s| PathBuf::from(s.to_os_string())).ok();
            // Peças do Windows que vêm assinadas como as da Loja.
            if pasta.as_ref().is_some_and(|c| c.components().any(|c| c.as_os_str().eq_ignore_ascii_case("SystemApps"))) {
                return Ok(None);
            }
            // Sem nada para abrir, é peça de outro.
            let apps = p.GetAppListEntries()?;
            if apps.Size()? == 0 {
                return Ok(None);
            }
            let nome = p.DisplayName()?.to_string_lossy();
            let (ve, inteiro) = (id.Version()?, id.FullName()?.to_string_lossy());
            let de_quem = p.PublisherDisplayName().map(|s| s.to_string_lossy()).unwrap_or_default();
            let t = p.InstalledDate().map(|d| d.UniversalTime as u64).unwrap_or(0);
            let icone = apps.GetAt(0)?.AppUserModelId().map_or(Icone::Nenhum, |i| Icone::App(format!(r"shell:AppsFolder\{i}")));
            Ok((!nome.is_empty()).then(|| Programa {
                chave: format!("loja:{}", id.FamilyName().map(|f| f.to_string_lossy()).unwrap_or_else(|_| inteiro.clone())),
                nome,
                versao: format!("{}.{}.{}.{}", ve.Major, ve.Minor, ve.Build, ve.Revision),
                de_quem,
                tamanho: 0,
                data: dia(FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 }),
                icone,
                como: Como::Loja(inteiro),
                pasta,
            }))
        };
        // Um pacote quebrado não esconde os outros.
        v.extend(um().ok().flatten());
    }
    Ok(v)
}

/// A lista inteira, pelo nome. Demora: chamada de uma thread.
pub fn ler() -> Vec<Programa> {
    let mut v = comuns();
    match da_loja() {
        Ok(l) => v.extend(l),
        Err(e) => eprintln!("programas: a Loja não respondeu ({e})"),
    }
    v.sort_by_cached_key(|p| p.nome.to_lowercase());
    v
}

/// Quanto a pasta ocupa. `None`: mandaram parar.
pub fn medir(pasta: &Path, parar: &impl Fn() -> bool) -> Option<u64> {
    let (mut soma, mut fila) = (0, vec![pasta.to_path_buf()]);
    while let Some(p) = fila.pop() {
        if parar() {
            return None;
        }
        for e in std::fs::read_dir(&p).into_iter().flatten().flatten() {
            // O tamanho vem com a lista da pasta: nenhum arquivo é aberto. Uma ligação leva para fora dela.
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                fila.push(e.path());
            } else if !m.file_type().is_symlink() {
                soma += m.len();
            }
        }
    }
    Some(soma)
}

/* ---------------- desinstalar ---------------- */

/// Chama o desinstalador e espera ele terminar. Alguns saem logo e deixam outro trabalhando: quem diz que o
/// programa saiu é a lista, e não esta volta.
pub fn desinstalar(p: &Programa) -> std::result::Result<(), String> {
    match &p.como {
        Como::Loja(pacote) => crate::loja_api::remover(pacote).map_err(|e| format!("O Windows não desinstalou {} ({})", p.nome, e.code())),
        Como::Comando { exe, args } => {
            let eu = std::env::current_exe().map_err(|e| e.to_string())?;
            chamar(&eu, exe, args, &p.nome)
        }
    }
}

fn chamar(eu: &Path, exe: &Path, args: &str, nome: &str) -> std::result::Result<(), String> {
    use windows::Win32::System::Threading::*;
    let a = [OsString::from(ARG), exe.into(), args.into()];
    let pasta = eu.parent().unwrap_or(Path::new("."));
    let codigo = if crate::elevacao::elevado() {
        let h = crate::elevacao::abrir_comum(eu, &a, pasta).map(crate::elevacao::Fecha).ok_or("Não houve como abrir o desinstalador sem ser administrador")?;
        unsafe {
            WaitForSingleObject(h.0, INFINITE);
            let mut c = 0;
            let _ = GetExitCodeProcess(h.0, &mut c);
            c as i32
        }
    } else {
        std::process::Command::new(eu).args(&a).current_dir(pasta).status().ok().and_then(|s| s.code()).unwrap_or(2)
    };
    match codigo {
        0 => Ok(()),
        DESISTIU => Err(format!("{nome}: você não deu a permissão")),
        DEMAIS => Err("O desinstalador não abre como administrador direto daqui".into()),
        _ => Err(format!("O desinstalador de {nome} não abriu")),
    }
}

const DESISTIU: i32 = 10;
const DEMAIS: i32 = 11;
const NAO_ABRIU: i32 = 12;

/// `--desinstalar PROGRAMA ARGUMENTOS`: o processo comum. Abre como o Explorer abriria e espera.
pub fn processo(exe: &Path, args: &OsString) -> i32 {
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    // Com os poderes do Matrix o Windows não perguntaria nada.
    if crate::elevacao::elevado() {
        return DEMAIS;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let (arquivo, a, pasta) = (HSTRING::from(exe.as_os_str()), HSTRING::from(args.as_os_str()), HSTRING::from(exe.parent().unwrap_or(Path::new("")).as_os_str()));
        let mut i = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpFile: PCWSTR(arquivo.as_ptr()),
            lpParameters: PCWSTR(a.as_ptr()),
            lpDirectory: PCWSTR(pasta.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        match ShellExecuteExW(&mut i) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => DESISTIU,
            Err(_) => NAO_ABRIU,
            Ok(()) => {
                if !i.hProcess.is_invalid() {
                    WaitForSingleObject(i.hProcess, INFINITE);
                    let _ = CloseHandle(i.hProcess);
                }
                0
            }
        }
    }
}

/// Os avisos do registro: uma das três listas mudou. A mesma ordem de `esperar`.
pub struct Mudancas(Vec<(Chave, HANDLE)>);
impl Mudancas {
    pub fn novas() -> Mudancas {
        let uma = |(raiz, lado, _): (HKEY, REG_SAM_FLAGS, &str)| unsafe {
            let k = Chave::abrir(raiz, ONDE, KEY_NOTIFY | lado)?;
            let e = windows::Win32::System::Threading::CreateEventW(None, false, false, None).ok()?;
            Some((k, e))
        };
        let m = Mudancas(LISTAS.into_iter().filter_map(uma).collect());
        m.0.iter().for_each(|x| Self::armar(x));
        m
    }
    fn armar((k, e): &(Chave, HANDLE)) {
        let _ = unsafe { RegNotifyChangeKeyValue(k.0, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, *e, true) };
    }
    pub fn alcas(&self) -> Vec<HANDLE> {
        self.0.iter().map(|x| x.1).collect()
    }
    pub fn tocou(&self, i: usize) {
        if let Some(x) = self.0.get(i) {
            Self::armar(x);
        }
    }
}
impl Drop for Mudancas {
    fn drop(&mut self) {
        for (_, e) in &self.0 {
            let _ = unsafe { CloseHandle(*e) };
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn a_linha_de_cada_jeito_que_escrevem() {
        let ha = [r"C:\Program Files\Um App\un.exe", r"C:\Program.exe", r"C:\x.exe.d\y.exe", r"C:\Jogo\unins000.exe", r"C:\Windows\System32\msiexec.exe", r"C:\Windows\System32\rundll32.exe", r"C:\a\tira.bat"];
        let raiz = std::env::var("SystemRoot").unwrap();
        let existe = |p: &Path| ha.iter().any(|h| p.to_string_lossy().eq_ignore_ascii_case(&h.replace(r"C:\Windows", &raiz)));
        let s = |l: &str| separar(l, existe).map(|(e, a)| (e.to_string_lossy().to_lowercase(), a));
        let tem = |l: &str, e: &str, a: &str| assert_eq!(s(l), Some((e.replace(r"C:\Windows", &raiz).to_lowercase(), a.to_string())), "{l}");
        tem(r#""C:\Program Files\Um App\un.exe" /S _?=C:\Program Files\Um App"#, r"C:\Program Files\Um App\un.exe", r"/S _?=C:\Program Files\Um App");
        // Sem aspas, e com um programa plantado no caminho.
        tem(r"C:\Program Files\Um App\un.exe /S", r"C:\Program Files\Um App\un.exe", "/S");
        tem(r"C:\Program Files\Um App\un.exe", r"C:\Program Files\Um App\un.exe", "");
        tem(r"C:\x.exe.d\y.exe a.exe b", r"C:\x.exe.d\y.exe", "a.exe b");
        tem(r"MsiExec.exe /I{A}", r"C:\Windows\System32\msiexec.exe", "/I{A}");
        tem(r"msiexec /X {A}", r"C:\Windows\System32\msiexec.exe", "/X {A}");
        tem(r"rundll32.exe dfshim.dll,ShArpMaintain Um App", r"C:\Windows\System32\rundll32.exe", "dfshim.dll,ShArpMaintain Um App");
        tem(r"  %SystemRoot%\System32\msiexec.exe /X{B}  ", r"C:\Windows\System32\msiexec.exe", "/X{B}");
        tem(r#""C:\a\tira.bat" "um dois""#, r"C:\a\tira.bat", r#""um dois""#);
        tem(r"C:\a\tira.bat x", r"C:\a\tira.bat", "x");
        tem("\"C:\\Jogo\\unins000.exe\"\t/L", r"C:\Jogo\unins000.exe", "/L");
        for l in ["", "\"", r#""C:\sem fim"#, r"C:\nao\existe.exe /S", "estranho.exe /S", r"..\un.exe", "   "] {
            assert_eq!(s(l), None, "{l}");
        }
    }

    #[test]
    fn o_que_o_windows_esconde_nao_aparece() {
        let f = Ficha { nome: "App".into(), comando: r"C:\un.exe".into(), id: "App".into(), ..Default::default() };
        assert!(f.aparece());
        for g in [Ficha { do_sistema: true, ..f.clone() }, Ficha { nome: String::new(), ..f.clone() }, Ficha { pai: "Outro".into(), ..f.clone() }, Ficha { tipo: "Hotfix".into(), ..f.clone() }, Ficha { sem_remover: true, ..f.clone() }] {
            assert!(!g.aparece(), "{g:?}");
        }
        assert_eq!(f.como(|_| true), Some(Como::Comando { exe: r"C:\un.exe".into(), args: String::new() }));
        assert_eq!(f.como(|_| false), None, "o desinstalador sumiu: não há o que chamar");
        let id = "{90160000-008C-0000-1000-0000000FF1CE}";
        let msi = Ficha { msi: true, id: id.into(), comando: format!("MsiExec.exe /I{id}"), ..f };
        assert_eq!(msi.como(|_| true), Some(Como::Comando { exe: do_sistema("msiexec.exe"), args: format!("/X{id}") }));
        assert_eq!(embaralhar(id), "00006109C80000000100000000F01FEC");
        assert!(!e_guid("{90160000-008C-0000-1000-0000000FF1CX}") && !e_guid("App"));
    }

    #[test]
    fn icones_e_datas() {
        assert_eq!(separar_icone(r#""C:\a b\x.exe",-101"#), Some((r"C:\a b\x.exe".into(), -101)));
        assert_eq!(separar_icone(r"C:\a,b\x.ico"), Some((r"C:\a,b\x.ico".into(), 0)));
        assert_eq!(separar_icone(" "), None);
        assert_eq!(data_de("20261228", FILETIME::default()), 20261228);
        assert_eq!(data_de("28/12/26", FILETIME::default()), 0);
        // 01/01/2026 ao meio-dia, em qualquer fuso é esse dia ou um vizinho.
        let t = 116444736000000000u64 + 1767268800 * 10_000_000;
        assert!([20251231, 20260101, 20260102].contains(&data_de("20269999", FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 })));
    }

    #[test]
    fn a_pasta_e_medida() {
        let p = std::env::temp_dir().join(format!("matrix-medir-{}", std::process::id()));
        std::fs::create_dir_all(p.join("a/b")).unwrap();
        std::fs::write(p.join("x"), [0; 100]).unwrap();
        std::fs::write(p.join("a/b/y"), [0; 23]).unwrap();
        assert_eq!(medir(&p, &|| false), Some(123));
        assert_eq!(medir(&p, &|| true), None);
        let _ = std::fs::remove_dir_all(p);
    }

    #[test]
    fn a_lista_deste_pc_so_tem_o_que_se_desinstala() {
        let v = ler();
        let mut chaves: Vec<&str> = v.iter().map(|p| p.chave.as_str()).collect();
        chaves.sort_unstable();
        chaves.dedup();
        assert_eq!(chaves.len(), v.len());
        for p in &v {
            assert!(!p.nome.is_empty());
            if let Como::Comando { exe, .. } = &p.como {
                assert!(exe.is_absolute() && exe.is_file(), "{}", p.nome);
            }
        }
    }

    /// O DESINSTALADOR DE MENTIRA: este mesmo teste, noutro processo, que escreve o que recebeu.
    #[test]
    #[ignore = "é o desinstalador de mentira do outro teste"]
    fn desinstalador_de_mentira() {
        let Some(saida) = std::env::var_os("MATRIX_DESINSTALADOR_DE_MENTIRA") else { return };
        let linha = unsafe { windows::Win32::System::Environment::GetCommandLineW().to_string() }.unwrap();
        std::fs::write(saida, linha).unwrap();
    }

    /// Da linha do registro até o programa receber os argumentos dele, letra por letra. Nada é desinstalado.
    #[test]
    fn a_linha_chega_inteira_ao_desinstalador() {
        let p = std::env::temp_dir().join(format!("matrix desinstala {}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        let exe = p.join("tira tudo.exe");
        let eu = std::env::current_exe().unwrap();
        if std::fs::hard_link(&eu, &exe).is_err() {
            std::fs::copy(&eu, &exe).unwrap();
        }
        let args = r#"--ignored --exact programas::testes::desinstalador_de_mentira "um  dois" _?=C:\Pasta com espaço\ /x:"a b""#;
        for (i, linha) in [format!("\"{}\" {args}", exe.display()), format!("{} {args}", exe.display())].iter().enumerate() {
            let (e, a) = separar(linha, |p| p.is_file()).unwrap();
            assert!(e == exe && a == args, "{e:?} {a}");
            let saida = p.join(format!("recebeu{i}"));
            // Pelo `cmd` a variável chegaria torta: ela vai no ambiente deste processo de teste.
            std::env::set_var("MATRIX_DESINSTALADOR_DE_MENTIRA", &saida);
            use windows::Win32::UI::Shell::*;
            use windows::Win32::System::Threading::WaitForSingleObject;
            let (f, a, d) = (HSTRING::from(e.as_os_str()), HSTRING::from(&a), HSTRING::from(p.as_os_str()));
            let mut x = SHELLEXECUTEINFOW { cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI, lpFile: PCWSTR(f.as_ptr()), lpParameters: PCWSTR(a.as_ptr()), lpDirectory: PCWSTR(d.as_ptr()), nShow: 0, ..Default::default() };
            unsafe {
                ShellExecuteExW(&mut x).unwrap();
                WaitForSingleObject(x.hProcess, 60_000);
                let _ = CloseHandle(x.hProcess);
            }
            let recebeu = std::fs::read_to_string(&saida).expect("o desinstalador de mentira rodou");
            assert!(recebeu.trim_end().ends_with(args), "{recebeu}");
        }
        std::env::remove_var("MATRIX_DESINSTALADOR_DE_MENTIRA");
        for _ in 0..50 {
            if std::fs::remove_dir_all(&p).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn com_os_poderes_do_matrix_o_processo_recusa() {
        if crate::elevacao::elevado() {
            assert_eq!(processo(Path::new(r"C:\nao-existe.exe"), &OsString::new()), DEMAIS);
        }
    }

    /// `-- --ignored medir_os_programas --nocapture`.
    #[test]
    #[ignore = "mede"]
    fn medir_os_programas() {
        let (mut comum, mut loja, mut n) = (Vec::new(), Vec::new(), (0, 0));
        for _ in 0..15 {
            let t = std::time::Instant::now();
            n.0 = comuns().len();
            comum.push(t.elapsed().as_secs_f64() * 1000.);
            let t = std::time::Instant::now();
            n.1 = da_loja().map_or(0, |v| v.len());
            loja.push(t.elapsed().as_secs_f64() * 1000.);
        }
        eprintln!("  a primeira: {} comuns em {:.1} ms, {} da Loja em {:.1} ms", n.0, comum[0], n.1, loja[0]);
        for (nome, mut v) in [("comuns", comum), ("da Loja", loja)] {
            v.sort_by(f64::total_cmp);
            eprintln!("  {nome:<10} mediana {:>7.1}  pior {:>7.1} ms", v[v.len() / 2], v[v.len() - 1]);
        }
        let v = ler();
        let t = std::time::Instant::now();
        let soma: u64 = v.iter().filter_map(|p| medir(p.pasta.as_ref()?, &|| false)).sum();
        eprintln!("  medir as pastas da Loja: {:.0} ms ({} MB)", t.elapsed().as_secs_f64() * 1000., soma >> 20);
    }
}

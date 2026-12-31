//! ABRIR UM PROGRAMA SEM PEDIR AO EXPLORER, dizendo onde a janela nasce.
//!
//! O Matrix é administrador e o que ele abre não pode ser (ver `elevacao`). O caminho de sempre pede ao
//! Explorer que abra; este cria o processo direto, com os direitos comuns da pessoa, e o pedido já leva o
//! lugar: o programa que deixa o Windows escolher nasce na tela certa, sem aparecer numa e pular para outra.
//!
//! SÓ O QUE SE SABE FAZER IGUAL. O Explorer resolve muita coisa calado: o aviso do arquivo que veio da
//! internet, o atalho marcado como administrador, o instalável sob demanda, o app da Loja. Tudo isso, e
//! qualquer dúvida, continua com ele: `abrir` devolve `false` e quem chamou segue pelo caminho antigo.
//!
//! O CLIQUE NÃO PROCURA NADA. Quem lê a lista de apps e a dos fixados, noutra thread, já deixa cada um pronto
//! aqui (`preparar`): o programa, os argumentos e a pasta. No clique é só conferir e criar o processo.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use windows::core::{Interface, GUID, HSTRING, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SHOW_WINDOW_CMD, SW_SHOWNORMAL};

#[derive(Debug, PartialEq)]
struct Receita {
    exe: PathBuf,
    /// Como estão no atalho, sem reescrever: cada programa separa os dele do seu jeito.
    args: String,
    pasta: PathBuf,
    mostrar: u16,
    /// A janela fica com o ícone e o grupo do atalho, como o Explorer faz.
    atalho: Option<PathBuf>,
    /// Quando o atalho foi gravado por último: mudou, lê-se de novo.
    gravado: Option<SystemTime>,
}

/// Os atalhos do menu Iniciar, pelo nome em minúsculas.
type Menu = HashMap<String, Vec<PathBuf>>;

/// O que cada caminho abre; `None`: é com o Explorer.
static PRONTAS: Mutex<Option<HashMap<String, Option<Arc<Receita>>>>> = Mutex::new(None);

fn guardada(caminho: &str) -> Option<Option<Arc<Receita>>> {
    PRONTAS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(caminho).cloned()
}

fn guardar(caminho: &str, r: Option<Arc<Receita>>) {
    PRONTAS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(caminho.to_string(), r);
}

/// Deixa estes prontos para abrir. Chamada das threads que leem as listas, nunca no clique. O que já está
/// pronto e não mudou não é lido de novo.
pub fn preparar(caminhos: impl Iterator<Item = String>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let mut menu = None;
    for c in caminhos {
        if !matches!(guardada(&c), Some(Some(r)) if em_dia(&r)) {
            let r = unsafe { receita(&c, &mut menu) };
            guardar(&c, r.map(Arc::new));
        }
    }
}

/// O atalho é o mesmo de quando foi lido, e o programa não passou a ter a marca da internet.
fn em_dia(r: &Receita) -> bool {
    r.atalho.as_deref().is_none_or(|a| gravado(a).is_some_and(|g| Some(g) == r.gravado)) && !marcado(&r.exe)
}

fn gravado(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).ok()?.modified().ok()
}

/// O que abrir agora. Só lê o disco se este caminho ainda não estava pronto, ou mudou.
unsafe fn pronta(caminho: &str) -> Option<Arc<Receita>> {
    match guardada(caminho) {
        Some(None) => return None,
        Some(Some(r)) if em_dia(&r) => return Some(r),
        _ => {}
    }
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let r = receita(caminho, &mut None).map(Arc::new);
    // Um arquivo qualquer, aberto uma vez, não fica aqui para sempre.
    if caminho.starts_with("shell:") || tem_extensao(Path::new(caminho), "lnk") {
        guardar(caminho, r.clone());
    }
    r
}

/// Abre `caminho` (programa, atalho ou `shell:AppsFolder\...`). `false`: não é caso para este caminho,
/// ou o Windows recusou, e nada foi aberto.
pub fn abrir(caminho: &str, tela: isize) -> bool {
    unsafe {
        pronta(caminho).is_some_and(|r| lancar(&r, tela))
    }
}

/// O programa que este arquivo abre, em minúsculas; `None` se quem decide é o Windows.
pub fn programa_de(caminho: &str) -> Option<String> {
    unsafe { pronta(caminho) }.map(|r| r.exe.to_string_lossy().to_lowercase())
}

/// O mesmo para um programa com argumentos, que a pessoa escreveu (ver `executar`). `pasta`: a de trabalho.
pub fn abrir_com(exe: &Path, args: &str, pasta: &Path, tela: isize) -> bool {
    do_programa(exe.to_path_buf(), args.to_string(), Some(pasta.to_path_buf()), SW_SHOWNORMAL, None).is_some_and(|r| unsafe { lancar(&r, tela) })
}

unsafe fn lancar(r: &Receita, tela: isize) -> bool {
    let Some(token) = crate::elevacao::token_comum() else { return false };
    match criar(r, &token, lugar_na(tela)) {
        Ok(p) => {
            // Ele nasceu pelo serviço do Windows, e não daqui: sem isto a janela abriria atrás.
            let _ = AllowSetForegroundWindow(p.dwProcessId);
            let _ = CloseHandle(p.hThread);
            let _ = CloseHandle(p.hProcess);
            true
        }
        // O que pede administrador cai aqui (740), e o Explorer faz a pergunta de sempre.
        Err(e) => {
            eprintln!("abrir direto: {e}; vai pelo Explorer");
            false
        }
    }
}

unsafe fn receita(caminho: &str, menu: &mut Option<Menu>) -> Option<Receita> {
    if let Some(id) = caminho.strip_prefix(r"shell:AppsFolder\") {
        // Com `!` é um app da Loja: quem o abre é o ativador do Windows.
        if id.contains('!') {
            return None;
        }
        return do_menu(&SHCreateItemFromParsingName(&HSTRING::from(caminho), None).ok()?, menu);
    }
    let p = Path::new(caminho);
    if !p.is_absolute() {
        return None;
    }
    if tem_extensao(p, "lnk") {
        return do_atalho(p);
    }
    do_programa(p.to_path_buf(), String::new(), None, SW_SHOWNORMAL, None)
}

/// Um app do menu Iniciar. O Windows diz o programa e os argumentos dele, e não a pasta nem se é para abrir
/// como administrador: isso está no atalho de onde ele veio, que tem o nome do app. Sem achar o atalho certo,
/// quem abre é o Explorer.
unsafe fn do_menu(item: &IShellItem2, menu: &mut Option<Menu>) -> Option<Receita> {
    // As mesmas de `iniciar_apps::instalados`.
    const ALVO: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };
    const ARGUMENTOS: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x436f2667_14e2_4feb_b30a_146c53b5b674), pid: 100 };
    use windows::Win32::System::Com::CoTaskMemFree;
    let tomar = |p: PWSTR| {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        s
    };
    let exe = tomar(item.GetString(&ALVO).ok()?);
    if !tem_extensao(Path::new(&exe), "exe") {
        return None;
    }
    let args = expandir(&item.GetString(&ARGUMENTOS).map(tomar).unwrap_or_default());
    let nome = tomar(item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?);
    let menu = menu.get_or_insert_with(|| {
        let mut m = Menu::new();
        for f in [FOLDERID_Programs, FOLDERID_CommonPrograms] {
            if let Ok(p) = SHGetKnownFolderPath(&f, KF_FLAG_DEFAULT, None) {
                atalhos(Path::new(&tomar(p)), 0, &mut m);
            }
        }
        m
    });
    menu.get(&nome.to_lowercase())?.iter().filter_map(|a| do_atalho(a)).find(|r| r.exe.to_string_lossy().eq_ignore_ascii_case(&exe) && r.args == args)
}

fn atalhos(pasta: &Path, fundo: u32, menu: &mut Menu) {
    for e in std::fs::read_dir(pasta).into_iter().flatten().flatten() {
        let p = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            if fundo < 6 {
                atalhos(&p, fundo + 1, menu);
            }
        } else if let Some(n) = p.file_stem().filter(|_| tem_extensao(&p, "lnk")).map(|n| n.to_string_lossy().to_lowercase()) {
            menu.entry(n).or_default().push(p);
        }
    }
}

unsafe fn do_atalho(p: &Path) -> Option<Receita> {
    if de_fora(p) {
        return None;
    }
    let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
    l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(p.as_os_str()), STGM_READ).ok()?;
    let marcas = l.cast::<IShellLinkDataList>().ok()?.GetFlags().ok()?;
    if marcas & (SLDF_RUNAS_USER.0 | SLDF_HAS_DARWINID.0) as u32 != 0 {
        return None;
    }
    let mut b = vec![0u16; 32768];
    l.GetPath(&mut b, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).ok()?;
    let exe = PathBuf::from(expandir(&texto(&b)));
    b.fill(0);
    l.GetArguments(&mut b).ok()?;
    let args = expandir(&texto(&b));
    b.fill(0);
    l.GetWorkingDirectory(&mut b).ok()?;
    let pasta = Some(texto(&b)).filter(|p| !p.is_empty()).map(|p| PathBuf::from(expandir(&p)));
    do_programa(exe, args, pasta, l.GetShowCmd().ok()?, Some(p))
}

fn do_programa(exe: PathBuf, args: String, pasta: Option<PathBuf>, mostrar: SHOW_WINDOW_CMD, atalho: Option<&Path>) -> Option<Receita> {
    let da_loja = exe.components().any(|c| c.as_os_str().eq_ignore_ascii_case("WindowsApps"));
    if !exe.is_absolute() || !tem_extensao(&exe, "exe") || da_loja || !exe.is_file() || de_fora(&exe) {
        return None;
    }
    // Sem pasta, ou com uma que não existe mais, a do programa.
    let pasta = pasta.filter(|p| p.is_dir()).or_else(|| exe.parent().map(Path::to_path_buf))?;
    Some(Receita { exe, args, pasta, mostrar: mostrar.0 as u16, atalho: atalho.map(Path::to_path_buf), gravado: atalho.and_then(gravado) })
}

fn tem_extensao(p: &Path, qual: &str) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case(qual))
}

/// Veio da internet ou está na rede: quem avisa a pessoa antes de abrir é o Explorer.
fn de_fora(p: &Path) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    const REMOTO: u32 = 4;
    let s = p.to_string_lossy();
    if s.starts_with(r"\\") || unsafe { GetDriveTypeW(&HSTRING::from(s.chars().take(3).collect::<String>())) } == REMOTO {
        return true;
    }
    marcado(p)
}

fn marcado(p: &Path) -> bool {
    match std::fs::read(format!("{}:Zone.Identifier", p.to_string_lossy())) {
        // Marca que não se entende conta como de fora.
        Ok(b) => String::from_utf8_lossy(&b).lines().find_map(|l| l.trim().strip_prefix("ZoneId=")?.trim().parse::<u32>().ok()).is_none_or(|z| z >= 3),
        Err(_) => false,
    }
}

fn texto(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}

fn expandir(s: &str) -> String {
    use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
    if !s.contains('%') {
        return s.to_string();
    }
    let s = HSTRING::from(s);
    unsafe {
        let mut b = vec![0u16; ExpandEnvironmentStringsW(&s, None) as usize + 1];
        ExpandEnvironmentStringsW(&s, Some(&mut b));
        texto(&b)
    }
}

/// O que o programa registrou para somar ao PATH dele (`App Paths`), que o Explorer também soma.
fn soma_ao_path(exe: &Path) -> Option<String> {
    use windows::Win32::System::Registry::*;
    let chave = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{}", exe.file_name()?.to_string_lossy()));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|raiz| unsafe {
        let mut b = vec![0u16; 8192];
        let mut n = (b.len() * 2) as u32;
        RegGetValueW(raiz, &chave, &HSTRING::from("Path"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).ok().ok()?;
        Some(texto(&b)).filter(|s| !s.is_empty())
    })
}

/// O Windows monta o bloco em ordem, e uma variável que cita outra ainda não lida fica com o `%NOME%` escrito
/// (o `PSModulePath` cita `%ProgramFiles%`). Aqui todas já são conhecidas. A que não existe fica como está.
fn traduzir<'a>(linha: &'a [u16], todas: &[&[u16]]) -> std::borrow::Cow<'a, [u16]> {
    const POR_CENTO: u16 = b'%' as u16;
    if !linha.contains(&POR_CENTO) {
        return linha.into();
    }
    let valor = |nome: &[u16]| {
        let nome = String::from_utf16_lossy(nome).to_lowercase();
        // As do Windows, como `=C:`, começam com o igual.
        todas.iter().find_map(|l| {
            let i = l.iter().skip(1).position(|c| *c == b'=' as u16)? + 1;
            (String::from_utf16_lossy(&l[..i]).to_lowercase() == nome).then(|| &l[i + 1..])
        })
    };
    let (mut saida, mut resto) = (Vec::with_capacity(linha.len() + 64), linha);
    while let Some(a) = resto.iter().position(|c| *c == POR_CENTO) {
        saida.extend_from_slice(&resto[..a]);
        resto = &resto[a..];
        let achado = resto[1..].iter().position(|c| *c == POR_CENTO).and_then(|n| Some((n, valor(&resto[1..=n])?)));
        match achado {
            Some((n, v)) => {
                saida.extend_from_slice(v);
                resto = &resto[n + 2..];
            }
            None => {
                saida.push(POR_CENTO);
                resto = &resto[1..];
            }
        }
    }
    saida.extend_from_slice(resto);
    saida.into()
}

/// As variáveis da pessoa, lidas agora (e não as deste processo, que podem ser de horas atrás).
unsafe fn ambiente(token: HANDLE, soma: Option<String>) -> Option<Vec<u16>> {
    use windows::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
    let mut p = std::ptr::null_mut();
    CreateEnvironmentBlock(&mut p, token, false).ok()?;
    let mut de = p as *const u16;
    let mut linhas = Vec::with_capacity(64);
    while *de != 0 {
        let mut n = 0;
        while *de.add(n) != 0 {
            n += 1;
        }
        linhas.push(std::slice::from_raw_parts(de, n));
        de = de.add(n + 1);
    }
    let mut saida = Vec::with_capacity(8192);
    for linha in &linhas {
        let linha = traduzir(linha, &linhas);
        match &soma {
            Some(s) if String::from_utf16_lossy(&linha[..linha.len().min(5)]).eq_ignore_ascii_case("path=") => {
                saida.extend_from_slice(&linha[..5]);
                saida.extend(s.trim_end_matches(';').encode_utf16().chain([b';' as u16]));
                saida.extend_from_slice(&linha[5..]);
            }
            _ => saida.extend_from_slice(&linha),
        }
        saida.push(0);
    }
    saida.push(0);
    let _ = DestroyEnvironmentBlock(p);
    Some(saida)
}

/// Onde a janela nasce. Com uma tela só não há o que escolher: o Windows decide, como sempre.
fn lugar_na(tela: isize) -> Option<RECT> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static VEZ: AtomicU32 = AtomicU32::new(0);
    let telas = crate::encaixe::telas();
    let t = telas.iter().find(|t| t.alca == tela).filter(|_| telas.len() > 1)?;
    Some(lugar(t.livre, VEZ.fetch_add(1, Ordering::Relaxed)))
}

/// Três quartos da área livre, cada uma um degrau abaixo da outra: a cascata do Windows, nesta tela.
fn lugar(livre: RECT, vez: u32) -> RECT {
    let (w, h) = (livre.right - livre.left, livre.bottom - livre.top);
    let degrau = (vez % 8) as i32;
    let (left, top) = (livre.left + w * (4 + 2 * degrau) / 100, livre.top + h * (4 + 2 * degrau) / 100);
    RECT { left, top, right: left + w * 3 / 4, bottom: top + h * 3 / 4 }
}

/// Documento ou link, direto pelo programa que atende o tipo dele: o Windows diz a linha de comando registrada, e
/// o processo nasce aqui, sem carregar a casca noutro processo. `false`: é com `abrir_comum`.
pub fn pelo_registro(o_que: &str, pasta: &str, tela: isize) -> bool {
    unsafe {
        let Some(r) = do_registro(o_que, pasta) else { return false };
        let Some(token) = crate::elevacao::token_comum() else { return false };
        let Ok(p) = criar(&r, &token, lugar_na(tela)).inspect_err(|e| eprintln!("abrir pelo registro: {e}")) else { return false };
        let _ = AllowSetForegroundWindow(p.dwProcessId);
        let _ = CloseHandle(p.hThread);
        let _ = CloseHandle(p.hProcess);
        true
    }
}

/// Só o caso simples, em que a linha registrada é tudo: um programa comum e o lugar do nome. App da Loja, quem
/// atende por código próprio (COM, DDE), arquivo que é programa, da internet ou da rede ficam com a casca.
unsafe fn do_registro(o_que: &str, pasta: &str) -> Option<Receita> {
    let p = Path::new(o_que);
    // Uma aspa no nome sairia do lugar dela na linha de comando e viraria outro argumento.
    if o_que.contains(['"', '\0', '\r', '\n']) { return None; }
    let (tipo, marcas) = if p.is_absolute() {
        let e = format!(".{}", p.extension()?.to_str()?);
        if !p.is_file() || de_fora(p) || AssocIsDangerous(&HSTRING::from(&e)).as_bool() { return None; }
        (e, ASSOCF_NOTRUNCATE | ASSOCF_INIT_IGNOREUNKNOWN)
    } else if crate::launch::e_endereco(o_que) {
        (o_que.split_once(':')?.0.to_string(), ASSOCF_NOTRUNCATE | ASSOCF_IS_PROTOCOL)
    } else {
        return None;
    };
    let tipo = HSTRING::from(tipo);
    let diz = |qual: ASSOCSTR| {
        let mut b = vec![0u16; 2048];
        let mut n = b.len() as u32;
        AssocQueryStringW(marcas, qual, &tipo, None, PWSTR(b.as_mut_ptr()), &mut n).is_ok().then(|| texto(&b)).filter(|s| !s.is_empty())
    };
    if [ASSOCSTR_DELEGATEEXECUTE, ASSOCSTR_DROPTARGET, ASSOCSTR_DDECOMMAND].into_iter().any(|q| diz(q).is_some()) { return None; }
    let exe = PathBuf::from(diz(ASSOCSTR_EXECUTABLE)?);
    let args = argumentos(&expandir(&diz(ASSOCSTR_COMMAND)?), &exe, o_que)?;
    do_programa(exe, args, Some(PathBuf::from(pasta)).filter(|p| p.is_absolute()), SW_SHOWNORMAL, None)
}

/// Os argumentos da linha registrada, com o nome no lugar. `None`: há nela algo que só a casca sabe trocar, ou
/// não diz onde o nome vai.
fn argumentos(linha: &str, exe: &Path, o_que: &str) -> Option<String> {
    let linha = linha.trim();
    let resto = if let Some(l) = linha.strip_prefix('"') {
        l.split_once('"')?.1
    } else {
        // Sem aspas, o caminho pode ter espaços; ou é só o nome do programa.
        let inteiro = exe.to_str()?;
        match linha.get(..inteiro.len()) {
            Some(c) if c.eq_ignore_ascii_case(inteiro) => &linha[inteiro.len()..],
            _ => {
                let (c, r) = linha.split_once(' ')?;
                let nome = |p: &Path| p.file_stem().map(|n| n.to_string_lossy().to_lowercase());
                if nome(Path::new(c)) != nome(exe) { return None; }
                r
            }
        }
    };
    let (mut saida, mut resto, mut posto) = (String::new(), resto.trim(), false);
    while let Some(i) = resto.find('%') {
        saida.push_str(&resto[..i]);
        match resto[i + 1..].chars().next()? {
            '1' | 'l' | 'L' => { saida.push_str(o_que); posto = true; }
            '*' => {}
            _ => return None,
        }
        resto = &resto[i + 2..];
    }
    saida.push_str(resto);
    posto.then(|| saida.trim_end().to_string())
}

/// O próprio Matrix noutro processo, sem o administrador, com as variáveis de agora da pessoa e sem janela
/// (ver `abrir_comum`). Já com licença de passar a frente ao que ele abrir.
pub fn ajudante(eu: &Path, args: &[std::ffi::OsString]) -> Option<crate::elevacao::Fecha> {
    unsafe {
        let token = crate::elevacao::token_comum()?;
        let mut linha = crate::elevacao::linha_de_comando(eu, args);
        let mut area: Vec<u16> = "winsta0\\Default".encode_utf16().chain([0]).collect();
        let i = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(area.as_mut_ptr()), dwFlags: STARTF_FORCEOFFFEEDBACK, ..Default::default() };
        let ambiente = ambiente(token.0, None)?;
        // A pasta da pessoa, e não a do Matrix: o programa aberto a herda, e a do Matrix ficaria presa numa atualização.
        let pasta = std::env::var_os("USERPROFILE").map(PathBuf::from).filter(|p| p.is_dir()).or_else(|| eu.parent().map(Path::to_path_buf))?;
        let mut feito = PROCESS_INFORMATION::default();
        // Parado até ter a licença: ele é rápido, e abriria a janela atrás.
        CreateProcessWithTokenW(token.0, CREATE_PROCESS_LOGON_FLAGS(0), &HSTRING::from(eu), PWSTR(linha.as_mut_ptr()), CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW | CREATE_SUSPENDED,
            Some(ambiente.as_ptr().cast()), &HSTRING::from(pasta.as_os_str()), &i, &mut feito).inspect_err(|e| eprintln!("abrir comum: {e}")).ok()?;
        let _ = AllowSetForegroundWindow(feito.dwProcessId);
        ResumeThread(feito.hThread);
        let _ = CloseHandle(feito.hThread);
        Some(crate::elevacao::Fecha(feito.hProcess))
    }
}

unsafe fn criar(r: &Receita, token: &crate::elevacao::Fecha, lugar: Option<RECT>) -> windows::core::Result<PROCESS_INFORMATION> {
    // Sem espaço sobrando no fim: há programa que o conta como mais um argumento.
    let linha = if r.args.is_empty() { format!("\"{}\"", r.exe.display()) } else { format!("\"{}\" {}", r.exe.display(), r.args) };
    let mut linha: Vec<u16> = linha.encode_utf16().chain([0]).collect();
    let mut area: Vec<u16> = format!("winsta0\\{}", crate::area_da_pessoa::desta_thread().unwrap_or_else(|| "Default".into())).encode_utf16().chain([0]).collect();
    let mut titulo: Vec<u16> = r.atalho.iter().flat_map(|a| a.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect::<Vec<_>>()).collect();
    let mut i = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(area.as_mut_ptr()), dwFlags: STARTF_USESHOWWINDOW, wShowWindow: r.mostrar, ..Default::default() };
    if !titulo.is_empty() {
        i.lpTitle = PWSTR(titulo.as_mut_ptr());
        i.dwFlags |= STARTF_TITLEISLINKNAME;
    }
    if let Some(l) = lugar {
        (i.dwX, i.dwY, i.dwXSize, i.dwYSize) = (l.left as u32, l.top as u32, (l.right - l.left) as u32, (l.bottom - l.top) as u32);
        i.dwFlags |= STARTF_USEPOSITION | STARTF_USESIZE;
    }
    let ambiente = ambiente(token.0, soma_ao_path(&r.exe)).ok_or_else(|| windows::core::Error::from(E_FAIL))?;
    let mut feito = PROCESS_INFORMATION::default();
    CreateProcessWithTokenW(token.0, CREATE_PROCESS_LOGON_FLAGS(0), &HSTRING::from(r.exe.as_os_str()), PWSTR(linha.as_mut_ptr()), CREATE_UNICODE_ENVIRONMENT | CREATE_NEW_CONSOLE | CREATE_DEFAULT_ERROR_MODE | CREATE_SUSPENDED,
        Some(ambiente.as_ptr().cast()), &HSTRING::from(r.pasta.as_os_str()), &i, &mut feito)?;
    // Parado, antes da primeira linha dele: a tela em que ele nasce já está combinada quando a primeira janela vier.
    crate::nascer::e_este(feito.dwProcessId);
    ResumeThread(feito.hThread);
    Ok(feito)
}

#[cfg(test)]
#[path = "abrir_direto_testes.rs"]
mod testes;

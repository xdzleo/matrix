//! QUAL JOGO ESTÁ NO EMULADOR QUE A PESSOA ABRIU POR FORA.
//!
//! O jogo de console aberto pelo Matrix tem o alvo dele (`vitrine-emu:`), e é por ele que o
//! tempo jogado, a capa e o vigia das conquistas acham o jogo. Aberto direto no RetroArch, no
//! Xenia ou no PCSX2, a sessão só via o executável do emulador. Aqui a ROM é descoberta pelo
//! que o próprio emulador mostra, da prova mais forte para a mais fraca:
//!
//! 1. o arquivo que ele tem aberto agora (o ISO, o CHD, o cartucho do Switch);
//! 2. o histórico do RetroArch, quando foi escrito por este processo (o cartucho pequeno é lido
//!    inteiro e fechado, e aí nenhum arquivo fica aberto);
//! 3. o código do jogo no título da janela (Xenia, RPCS3, Ryujinx);
//! 4. a linha de comando, que é só com o que ele abriu: a pessoa pode ter trocado depois.
//!
//! Só leitura, e só em processo de emulador conhecido. Nenhuma prova, nenhum jogo inventado.
use crate::emulators::{self, System};
use std::{
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};
use windows::Win32::{Foundation::*, Storage::FileSystem::*, System::Threading::*};

/// O jogo achado: o alvo e o nome, como na Biblioteca.
#[derive(Clone, Debug, PartialEq)]
pub struct Achado { pub alvo: String, pub nome: String }

fn e_retroarch(exe: &Path) -> bool {
    let nome = exe.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    nome.starts_with("retroarch") && nome.ends_with(".exe")
}

/// O executável é de um emulador que o Matrix conhece? O RetroArch serve a vários consoles, e
/// qualquer um deles diz o mesmo a quem só precisa saber qual registro ler.
pub fn sistema(exe: &Path) -> Option<System> {
    if e_retroarch(exe) { return Some(System::Nes); }
    emulators::profile(exe)
}

/// Os consoles que este executável abre.
fn consoles(exe: &Path) -> Vec<System> {
    if e_retroarch(exe) { return System::ALL.into_iter().filter(|s| s.is_retro()).collect(); }
    emulators::profile(exe).into_iter().collect()
}

/* ------------------------------------------------------- casar com a lista */

/// Um jogo da lista: a ROM (como `emulators::chave` a escreve), o caminho e o que devolver.
struct Conhecido { chave: String, rom: PathBuf, achado: Achado }

fn conhecidos(exe: &Path) -> Vec<Conhecido> {
    let meus = consoles(exe);
    emulators::com_as_roms().into_iter()
        .filter(|(j, _, _)| emulators::system_of(&j.target).is_some_and(|s| meus.contains(&s)))
        .map(|(j, rom, _)| Conhecido { chave: emulators::chave(&rom), rom, achado: Achado { alvo: j.target, nome: j.name } })
        .collect()
}

/// A pasta do jogo que não é um arquivo só: a do `default.xex` e a que contém o `PS3_GAME` (ou o
/// `USRDIR`, no jogo instalado).
fn pasta_do_jogo(rom: &Path) -> Option<&Path> {
    let nome = rom.file_name()?.to_string_lossy().to_ascii_lowercase();
    match nome.as_str() {
        "default.xex" => rom.parent(),
        "eboot.bin" => {
            let game = rom.parent()?.parent()?;
            if game.file_name().is_some_and(|n| n.eq_ignore_ascii_case("PS3_GAME")) { game.parent() } else { Some(game) }
        }
        _ => None,
    }
}

/// Este arquivo é deste jogo? Além da própria ROM: o disco de um `.cue`, `.m3u` ou `.gdi`, os
/// dados ao lado do cabeçalho do Xbox 360 e os arquivos da pasta do jogo.
fn e_dele(arquivo: &Path, chave: &str, jogo: &Conhecido) -> bool {
    if chave == jogo.chave { return true; }
    if chave.strip_prefix(&jogo.chave).is_some_and(|resto| resto.starts_with(".data\\")) { return true; }
    if let Some(pasta) = pasta_do_jogo(&jogo.rom) {
        let pasta = format!("{}\\", emulators::chave(pasta));
        // Uma pasta que é a raiz do disco não diz nada.
        return pasta.len() > 4 && chave.starts_with(&pasta);
    }
    let Some(dela) = jogo.rom.parent().map(emulators::chave) else { return false };
    if !chave.starts_with(&dela) { return false; }
    match jogo.rom.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase().as_str() {
        "cue" => crate::retro::cue_files(&jogo.rom).iter().any(|f| emulators::chave(f) == chave),
        "m3u" => crate::retro::m3u_files(&jogo.rom).iter().any(|disco| {
            emulators::chave(disco) == chave
                || disco.extension().is_some_and(|e| e.eq_ignore_ascii_case("cue"))
                    && crate::retro::cue_files(disco).iter().any(|f| emulators::chave(f) == chave)
        }),
        // As faixas do GDI moram ao lado dele, uma pasta por jogo.
        "gdi" => arquivo.parent().map(emulators::chave) == Some(dela)
            && arquivo.extension().is_some_and(|e| ["bin", "raw", "iso"].iter().any(|x| e.eq_ignore_ascii_case(x))),
        _ => false,
    }
}

/// O jogo da lista a que estes arquivos pertencem. Dois jogos diferentes: não se sabe qual.
fn casar(arquivos: &[PathBuf], lista: &[Conhecido]) -> Option<Achado> {
    let mut achado: Option<&Conhecido> = None;
    for arquivo in arquivos {
        let chave = emulators::chave(arquivo);
        for jogo in lista.iter().filter(|j| e_dele(arquivo, &chave, j)) {
            if achado.is_some_and(|a| a.chave != jogo.chave) { return None; }
            achado = Some(jogo);
        }
    }
    achado.map(|j| j.achado.clone())
}

/// Um jogo fora da lista: a pessoa o abriu de uma pasta que o Matrix não procura. `explicito`:
/// o caminho veio de um lugar que só tem ROM (o histórico, a linha de comando); nos arquivos
/// abertos só vale o que se prova, porque ali há de tudo.
fn avulso(arquivo: &Path, exe: &Path, nucleo: Option<&str>, explicito: bool) -> Option<Achado> {
    if !arquivo.is_file() { return None; }
    let mut meus = consoles(exe);
    // O núcleo diz o console melhor do que a extensão (o `.bin` e o `.cue` são de vários).
    if let Some(n) = nucleo {
        meus.retain(|&s| crate::retro::info(s).is_some_and(|r| n == format!("{}_libretro.dll", r.core)));
    }
    // O console que se prova primeiro; sem prova, a palavra da pessoa, que pôs o jogo ali.
    let console = meus.iter().copied().find(|&s| emulators::is_rom(s, arquivo, false))
        .or_else(|| meus.iter().copied().find(|&s| explicito && emulators::is_rom(s, arquivo, true)))?;
    let jogo = emulators::de_arquivo(console, arquivo);
    Some(Achado { alvo: jogo.target, nome: jogo.name })
}

/* -------------------------------------------------------------- as provas */

/// O que na linha de comando pode ser o jogo, e o núcleo do RetroArch.
fn roms_da_linha(argumentos: &[String], pasta: &Path) -> (Vec<PathBuf>, Option<String>) {
    let (mut roms, mut nucleo, mut i) = (Vec::new(), None, 1);
    while let Some(a) = argumentos.get(i) {
        i += 1;
        // `-L núcleo`, `-c config`: o valor é um arquivo que existe e não é o jogo.
        if matches!(a.as_str(), "-L" | "--libretro") {
            nucleo = argumentos.get(i).and_then(|n| nome_do_nucleo(n));
            i += 1;
            continue;
        }
        if let Some(n) = a.strip_prefix("--libretro=") { nucleo = nome_do_nucleo(n); continue; }
        if matches!(a.as_str(), "-c" | "--config" | "--appendconfig" | "-S" | "-s" | "--log-file") { i += 1; continue; }
        if a.starts_with('-') { continue; }
        let p = PathBuf::from(a.replace('/', "\\"));
        roms.push(if p.is_absolute() { p } else { pasta.join(p) });
    }
    (roms, nucleo)
}

fn nome_do_nucleo(caminho: &str) -> Option<String> {
    let nome = caminho.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    if nome.is_empty() || nome == "detect" { return None; }
    Some(if nome.ends_with(".dll") { nome } else { format!("{nome}_libretro.dll") })
}

/// O item mais novo do histórico do RetroArch: a ROM e o núcleo.
fn do_historico(texto: &str) -> Option<(PathBuf, Option<String>)> {
    let v: serde_json::Value = serde_json::from_str(texto).ok()?;
    let item = v.get("items")?.get(0)?;
    let caminho = item.get("path")?.as_str().filter(|p| !p.is_empty())?;
    Some((sem_o_de_dentro(caminho), item.get("core_path").and_then(|c| c.as_str()).and_then(nome_do_nucleo)))
}

/// `jogo.zip#jogo.nes` é o RetroArch dizendo o que abriu dentro do .zip: o jogo é o .zip.
fn sem_o_de_dentro(caminho: &str) -> PathBuf {
    let minusculo = caminho.to_ascii_lowercase();
    let fim = [".zip#", ".7z#"].iter().filter_map(|m| minusculo.find(m).map(|i| i + m.len() - 1)).min();
    PathBuf::from(caminho.get(..fim.unwrap_or(caminho.len())).unwrap_or(caminho).replace('/', "\\"))
}

/// Onde este RetroArch escreve o histórico: ao lado dele, na pasta das listas (as versões novas)
/// ou onde a configuração manda.
fn historicos(exe: &Path) -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = exe.parent().map(Path::to_path_buf).into_iter().collect();
    if let Some(a) = std::env::var_os("APPDATA") { bases.push(PathBuf::from(a).join("RetroArch")); }
    let mut out = Vec::new();
    for base in bases {
        if let Ok(cfg) = crate::update_store::read_bounded(&base.join("retroarch.cfg"), 4 * 1024 * 1024) {
            for linha in String::from_utf8_lossy(&cfg).lines() {
                let Some((k, v)) = linha.split_once('=') else { continue };
                if k.trim() != "content_history_path" { continue; }
                let v = v.trim().trim_matches('"');
                // `:\` é a pasta do RetroArch, na escrita dele.
                let v = v.strip_prefix(":\\").or_else(|| v.strip_prefix(":/")).map_or_else(|| PathBuf::from(v), |r| base.join(r));
                if v.is_absolute() { out.push(v); }
            }
        }
        out.push(base.join("content_history.lpl"));
        out.push(base.join("playlists").join("builtin").join("content_history.lpl"));
    }
    out
}

/// Os códigos de jogo que um título de janela mostra: `4E4D0856` (Xenia), `BLUS30443` (RPCS3) e
/// `010093801237C000` (Ryujinx).
fn codigos(titulo: &str) -> Vec<String> {
    titulo.split(|c: char| !c.is_ascii_alphanumeric()).filter(|p| {
        let b = p.as_bytes();
        let hex = b.iter().all(u8::is_ascii_hexdigit);
        match b.len() {
            8 => hex && b.iter().any(u8::is_ascii_digit),
            16 => hex && (p.starts_with("01") || p.starts_with("04")),
            9 => b[..4].iter().all(u8::is_ascii_uppercase) && b[4..].iter().all(u8::is_ascii_digit),
            _ => false,
        }
    }).map(str::to_ascii_lowercase).collect()
}

/// O jogo que tem este código: no caminho da ROM ou no PARAM.SFO dele.
fn pelo_codigo(codigos: &[String], lista: &[Conhecido]) -> Option<Achado> {
    for codigo in codigos {
        let mut deles = lista.iter().filter(|j| {
            j.chave.split(|c: char| !c.is_ascii_alphanumeric()).any(|p| p == codigo)
                || codigo.len() == 9 && j.rom.parent().and_then(Path::parent)
                    .and_then(|d| crate::classic_art::sfo_campo(&d.join("PARAM.SFO"), b"TITLE_ID"))
                    .is_some_and(|id| id.eq_ignore_ascii_case(codigo))
        });
        // Dois discos do mesmo jogo têm o mesmo código: não se sabe qual está aberto.
        if let (Some(j), None) = (deles.next(), deles.next()) { return Some(j.achado.clone()); }
    }
    None
}

/// O que o processo mostrou.
#[derive(Default, Debug, PartialEq, Clone)]
struct Provas {
    abertos: Vec<PathBuf>,
    historico: Option<(PathBuf, Option<String>)>,
    titulos: Vec<String>,
    linha: Vec<PathBuf>,
    nucleo: Option<String>,
}

/// O que ele tem agora, sem a linha de comando.
fn de_agora(p: &Provas, exe: &Path, lista: &[Conhecido]) -> Option<Achado> {
    if let Some(j) = casar(&p.abertos, lista) { return Some(j); }
    if let Some((rom, nucleo)) = &p.historico {
        let j = casar(std::slice::from_ref(rom), lista).or_else(|| avulso(rom, exe, nucleo.as_deref(), true));
        if j.is_some() { return j; }
    }
    let codigos: Vec<String> = p.titulos.iter().flat_map(|t| codigos(t)).collect();
    pelo_codigo(&codigos, lista).or_else(|| p.abertos.iter().find_map(|a| avulso(a, exe, None, false)))
}

/// Com o que ele abriu: vale enquanto nada mais novo apareceu.
fn da_abertura(p: &Provas, exe: &Path, lista: &[Conhecido]) -> Option<Achado> {
    casar(&p.linha, lista).or_else(|| p.linha.iter().find_map(|a| avulso(a, exe, p.nucleo.as_deref(), true)))
}

/* ------------------------------------------------------------- o processo */

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(processo: HANDLE, classe: u32, dados: *mut core::ffi::c_void, tamanho: u32, volta: *mut u32) -> i32;
}
const LINHA_DE_COMANDO: u32 = 60;
const ARQUIVOS: u32 = 51;

/// Uma pergunta ao Windows sobre o processo, com o espaço crescendo até caber.
fn perguntar(processo: HANDLE, classe: u32) -> Option<Vec<u64>> {
    let mut dados = vec![0u64; 8 * 1024];
    for _ in 0..8 {
        let (cabe, mut volta) = (dados.len() * 8, 0u32);
        let r = unsafe { NtQueryInformationProcess(processo, classe, dados.as_mut_ptr().cast(), cabe as u32, &mut volta) };
        if r >= 0 { return Some(dados); }
        // Só "não coube" tem conserto.
        if !matches!(r as u32, 0xC000_0004 | 0xC000_0023 | 0x8000_0005) || cabe >= 16 * 1024 * 1024 { return None; }
        dados = vec![0u64; (volta as usize).clamp(cabe, 16 * 1024 * 1024) * 2 / 8];
    }
    None
}

fn linha_de_comando(processo: HANDLE) -> Vec<String> {
    let Some(dados) = perguntar(processo, LINHA_DE_COMANDO) else { return Vec::new() };
    // Um `UNICODE_STRING` (tamanho em bytes, folga, ponteiro) e o texto logo depois dele.
    let bytes = (dados[0] & 0xFFFF) as usize;
    let (inicio, ponteiro) = (dados.as_ptr() as usize, dados[1] as usize);
    if bytes == 0 || ponteiro % 2 != 0 || ponteiro < inicio + 16 || ponteiro.saturating_add(bytes) > inicio + dados.len() * 8 { return Vec::new(); }
    let mut texto: Vec<u16> = unsafe { std::slice::from_raw_parts(ponteiro as *const u16, bytes / 2) }.to_vec();
    texto.push(0);
    unsafe {
        let mut n = 0;
        let v = windows::Win32::UI::Shell::CommandLineToArgvW(windows::core::PCWSTR(texto.as_ptr()), &mut n);
        if v.is_null() { return Vec::new(); }
        let out = (0..n.max(0) as usize).map(|i| String::from_utf16_lossy((*v.add(i)).as_wide())).collect();
        let _ = LocalFree(HLOCAL(v.cast()));
        out
    }
}

/// Uma linha de `PROCESS_HANDLE_TABLE_ENTRY_INFO`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Aberto { valor: usize, _contagem: [usize; 2], acesso: u32, tipo: u32, _resto: [u32; 2] }

fn tabela(processo: HANDLE) -> Vec<Aberto> {
    let Some(dados) = perguntar(processo, ARQUIVOS) else { return Vec::new() };
    let cabem = (dados.len() * 8 - 16) / std::mem::size_of::<Aberto>();
    let n = (dados[0] as usize).min(cabem);
    unsafe { std::slice::from_raw_parts(dados.as_ptr().add(2).cast::<Aberto>(), n) }.to_vec()
}

/// O número com que este Windows chama "arquivo" na tabela: o de um arquivo que nós abrimos.
fn tipo_arquivo() -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    static TIPO: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *TIPO.get_or_init(|| {
        let meu = std::fs::File::open(std::env::current_exe().ok()?).ok()?;
        let valor = meu.as_raw_handle() as usize;
        tabela(unsafe { GetCurrentProcess() }).iter().find(|a| a.valor == valor).map(|a| a.tipo)
    })
}

/// Lê o conteúdo e não escreve: é como uma ROM é aberta. Fora o ruído, isto deixa de fora os
/// canos e os soquetes, em que perguntar o tipo pode esperar para sempre por uma leitura do dono.
fn so_leitura(acesso: u32) -> bool {
    const LER: u32 = 0x1;
    const ESCREVER: u32 = 0x2 | 0x4 | 0x100;
    acesso & LER != 0 && acesso & ESCREVER == 0
}

fn arquivos_abertos(pid: u32) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let Some(tipo) = tipo_arquivo() else { return out };
    unsafe {
        let Ok(processo) = OpenProcess(PROCESS_DUP_HANDLE | PROCESS_QUERY_INFORMATION, false, pid) else { return out };
        for a in tabela(processo).iter().filter(|a| a.tipo == tipo && so_leitura(a.acesso)) {
            let mut meu = HANDLE::default();
            if DuplicateHandle(processo, HANDLE(a.valor as *mut _), GetCurrentProcess(), &mut meu, 0, false, DUPLICATE_SAME_ACCESS).is_err() { continue; }
            if GetFileType(meu) == FILE_TYPE_DISK {
                let mut nome = [0u16; 2048];
                let n = GetFinalPathNameByHandleW(meu, &mut nome, FILE_NAME_NORMALIZED) as usize;
                if n > 0 && n < nome.len() { out.push(PathBuf::from(String::from_utf16_lossy(&nome[..n]))); }
            }
            let _ = CloseHandle(meu);
        }
        let _ = CloseHandle(processo);
    }
    out.sort();
    out.dedup();
    out
}

fn titulos(pid: u32) -> Vec<String> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    struct Visita { pid: u32, titulos: Vec<String> }
    unsafe extern "system" fn visitar(hwnd: HWND, dado: LPARAM) -> BOOL {
        let v = &mut *(dado.0 as *mut Visita);
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == v.pid && IsWindowVisible(hwnd).as_bool() {
            let mut t = [0u16; 512];
            // Para janela de outro processo o Windows lê o título guardado: não espera por ela.
            let n = GetWindowTextW(hwnd, &mut t).max(0) as usize;
            if n > 0 { v.titulos.push(String::from_utf16_lossy(&t[..n])); }
        }
        BOOL(1)
    }
    let mut v = Visita { pid, titulos: Vec::new() };
    unsafe { let _ = EnumWindows(Some(visitar), LPARAM(&mut v as *mut _ as isize)); }
    v.titulos
}

/// Quando o processo nasceu, para saber se o histórico é dele ou da vez passada.
fn nasceu(processo: HANDLE) -> Option<SystemTime> {
    let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetProcessTimes(processo, &mut c, &mut e, &mut k, &mut u).ok()?; }
    let t = (c.dwHighDateTime as u64) << 32 | c.dwLowDateTime as u64;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_nanos(t.checked_sub(116_444_736_000_000_000)?.checked_mul(100)?))
}

fn provas(pid: u32, exe: &Path) -> Option<Provas> {
    let processo = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid).ok()? };
    let vivo = unsafe { WaitForSingleObject(processo, 0) } == WAIT_TIMEOUT;
    let (linha, nucleo) = roms_da_linha(&linha_de_comando(processo), exe.parent().unwrap_or(Path::new(".")));
    let historico = nasceu(processo).filter(|_| e_retroarch(exe)).and_then(|desde| {
        historicos(exe).into_iter()
            .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
            .filter(|(quando, _)| *quando >= desde)
            .max_by_key(|(quando, _)| *quando)
            .and_then(|(_, p)| crate::update_store::read_bounded(&p, 8 * 1024 * 1024).ok())
            .and_then(|b| do_historico(&String::from_utf8_lossy(&b)))
    });
    unsafe { let _ = CloseHandle(processo); }
    // O número de um processo que acabou pode ser de outro em seguida.
    vivo.then(|| Provas { abertos: arquivos_abertos(pid), historico, titulos: titulos(pid), linha, nucleo })
}

/* ----------------------------------------------------------------- o vigia */

/// O que o vigia já sabe.
#[derive(Clone, Debug, PartialEq)]
pub enum Resposta { Procurando, Nenhum, Jogo(Achado) }

/// O que se sabe de uma volta para a outra: a lista (lida de novo só quando muda no disco) e as
/// últimas provas.
#[derive(Default)]
struct Olhar { lista: Option<(Option<SystemTime>, Vec<Conhecido>)>, antes: Option<Provas>, trocou: bool }

impl Olhar {
    /// `None`: nada mudou desde a última volta.
    fn volta(&mut self, agora: Provas, exe: &Path, quando: Option<SystemTime>, ler: impl Fn() -> Vec<Conhecido>) -> Option<Option<Achado>> {
        let nova = self.lista.as_ref().is_none_or(|(q, _)| *q != quando);
        if nova { self.lista = Some((quando, ler())); }
        if !nova && self.antes.as_ref() == Some(&agora) { return None; }
        let lista = &self.lista.as_ref()?.1;
        let achado = de_agora(&agora, exe, lista);
        /* A LINHA DE COMANDO ENVELHECE: visto um jogo pelo que está aberto, ela não vale mais. Sem
         * isto, fechar o segundo jogo no menu do emulador fazia o primeiro "voltar". */
        self.trocou |= achado.is_some();
        let achado = achado.or_else(|| if self.trocou { None } else { da_abertura(&agora, exe, lista) });
        self.antes = Some(agora);
        Some(achado)
    }
}

/// Olha o emulador de tempos em tempos numa linha só dele: a sessão nunca espera por isto. Trocar
/// de jogo pelo menu do próprio emulador também aparece aqui.
pub struct Vigia { pub pid: u32, resposta: Arc<Mutex<Resposta>>, parar: Arc<AtomicBool>, linha: Option<std::thread::Thread>, desde: Instant }

impl Vigia {
    pub fn novo(pid: u32, exe: PathBuf) -> Self {
        let (resposta, parar) = (Arc::new(Mutex::new(Resposta::Procurando)), Arc::new(AtomicBool::new(false)));
        let (diz, para) = (resposta.clone(), parar.clone());
        let linha = std::thread::Builder::new().name("vitrine-emulador-aberto".into()).spawn(move || {
            let mut olhar = Olhar::default();
            let arquivo_da_lista = emulators::directory().join("classics.json");
            while !para.load(Ordering::Relaxed) {
                let Some(agora) = provas(pid, &exe) else { break };
                let quando = arquivo_da_lista.metadata().and_then(|m| m.modified()).ok();
                if let Some(achado) = olhar.volta(agora, &exe, quando, || conhecidos(&exe)) {
                    let mut r = diz.lock().unwrap_or_else(|e| e.into_inner());
                    match achado {
                        Some(j) => *r = Resposta::Jogo(j),
                        // Sem prova agora, vale o último que se provou: o jogo não some por isso.
                        None if *r == Resposta::Procurando => *r = Resposta::Nenhum,
                        None => {}
                    }
                }
                // Dorme os três segundos de uma vez; quem larga o vigia o acorda.
                let ate = Instant::now() + Duration::from_secs(3);
                while let Some(falta) = ate.checked_duration_since(Instant::now()).filter(|f| !f.is_zero()) {
                    if para.load(Ordering::Acquire) { return; }
                    std::thread::park_timeout(falta);
                }
            }
        }).ok().map(|l| l.thread().clone());
        Self { pid, resposta, parar, linha, desde: Instant::now() }
    }
    pub fn resposta(&self) -> Resposta {
        let r = self.resposta.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // Uma leitura presa não segura a sessão: ela segue como sem prova.
        if r == Resposta::Procurando && self.desde.elapsed() > Duration::from_secs(6) { Resposta::Nenhum } else { r }
    }
}
impl Drop for Vigia { fn drop(&mut self) { self.parar.store(true, Ordering::Release); if let Some(l) = &self.linha { l.unpark(); } } }

/// O vigia deste processo, começando um se ainda não há.
pub fn vigiar<'a>(vigias: &'a mut Vec<Vigia>, pid: u32, exe: &Path) -> &'a Vigia {
    let i = vigias.iter().position(|v| v.pid == pid).unwrap_or_else(|| {
        vigias.push(Vigia::novo(pid, exe.to_path_buf()));
        vigias.len() - 1
    });
    &vigias[i]
}

#[cfg(test)]
mod testes {
    use super::*;

    fn jogo(rom: &str) -> Conhecido {
        let rom = PathBuf::from(rom);
        Conhecido { chave: emulators::chave(&rom), achado: Achado { alvo: rom.display().to_string(), nome: String::new() }, rom }
    }
    fn alvo(a: Option<Achado>) -> String { a.map(|a| a.alvo).unwrap_or_default() }

    #[test]
    fn o_arquivo_aberto_diz_o_jogo() {
        let lista = [jogo(r"C:\Jogos\Halo 3.iso"), jogo(r"D:\360\4E4D0856\00007000\85475918"), jogo(r"D:\PS3\Uncharted\PS3_GAME\USRDIR\EBOOT.BIN"), jogo(r"D:\XBLA\Braid\default.xex")];
        let a = |p: &str| alvo(casar(&[PathBuf::from(p)], &lista));
        assert_eq!(a(r"\\?\C:\jogos\HALO 3.ISO"), r"C:\Jogos\Halo 3.iso", "o Windows devolve outra escrita do mesmo caminho");
        assert_eq!(a(r"\\?\D:\360\4E4D0856\00007000\85475918.data\Data0003"), r"D:\360\4E4D0856\00007000\85475918");
        assert_eq!(a(r"D:\PS3\Uncharted\PS3_GAME\USRDIR\build\main.psarc"), r"D:\PS3\Uncharted\PS3_GAME\USRDIR\EBOOT.BIN");
        assert_eq!(a(r"D:\XBLA\Braid\data\w.pak"), r"D:\XBLA\Braid\default.xex");
        assert_eq!(a(r"D:\XBLA\Braid 2\data\w.pak"), "", "a pasta de nome parecido é outra");
        assert_eq!(a(r"C:\Emu\shaders.bin"), "");
        assert!(casar(&[r"C:\Jogos\Halo 3.iso".into(), r"D:\XBLA\Braid\default.xex".into()], &lista).is_none(), "dois jogos: não se sabe qual");
    }

    #[test]
    fn o_disco_aberto_e_do_cue_e_do_m3u() {
        let d = std::env::temp_dir().join(format!("matrix-emuab-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("FF7 (Disc 2).cue"), "FILE \"FF7 (Disc 2).bin\" BINARY\n").unwrap();
        std::fs::write(d.join("FF7.m3u"), "FF7 (Disc 1).cue\nFF7 (Disc 2).cue\n").unwrap();
        std::fs::write(d.join("Crash.cue"), "FILE \"Crash.bin\" BINARY\n").unwrap();
        let lista = [jogo(d.join("FF7.m3u").to_str().unwrap()), jogo(d.join("Crash.cue").to_str().unwrap())];
        assert!(alvo(casar(&[d.join("FF7 (Disc 2).bin")], &lista)).ends_with("FF7.m3u"));
        assert!(alvo(casar(&[d.join("Crash.bin")], &lista)).ends_with("Crash.cue"));
        assert!(casar(&[d.join("Outro.bin")], &lista).is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_linha_de_comando_separa_o_jogo_das_opcoes() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let (roms, nucleo) = roms_da_linha(&args(&["retroarch.exe", "-L", r"cores\snes9x_libretro.dll", "-c", r"C:\a.cfg", "-f", r"D:\roms\Zelda.sfc"]), Path::new(r"C:\RA"));
        assert_eq!((roms, nucleo.as_deref()), (vec![PathBuf::from(r"D:\roms\Zelda.sfc")], Some("snes9x_libretro.dll")));
        let (roms, _) = roms_da_linha(&args(&["xenia.exe", "--fullscreen=true", "jogos/a.iso"]), Path::new(r"C:\X"));
        assert_eq!(roms, [PathBuf::from(r"C:\X\jogos\a.iso")]);
        assert!(roms_da_linha(&args(&["pcsx2-qt.exe"]), Path::new(r"C:\X")).0.is_empty());
    }

    #[test]
    fn o_historico_do_retroarch_diz_o_ultimo() {
        let (rom, nucleo) = do_historico(r#"{"version":"1.5","items":[{"path":"D:\\roms\\Mario.zip#Mario.nes","label":"","core_path":"C:\\RA\\cores\\mesen_libretro.dll","core_name":"Mesen"},{"path":"D:\\roms\\b.nes"}]}"#).unwrap();
        assert_eq!((rom, nucleo.as_deref()), (PathBuf::from(r"D:\roms\Mario.zip"), Some("mesen_libretro.dll")));
        assert!(do_historico(r#"{"items":[]}"#).is_none());
        assert!(do_historico("lixo").is_none());
    }

    #[test]
    fn o_codigo_do_titulo_acha_o_jogo() {
        let lista = [jogo(r"D:\360\4E4D0856\00007000\85475918"), jogo(r"D:\Switch\Metroid [010093801237C000][v0].xci")];
        let a = |t: &str| alvo(pelo_codigo(&codigos(t), &lista));
        assert!(a("Xenia-canary (canary_experimental@6c22e1e36 on Mar 24 2026) | [4E4D0856 v1.0] DBZ Budokai HD <Direct3D 12>").contains("4E4D0856"));
        assert!(a("Ryujinx 1.2.86 - Metroid Dread v2.1.0 (010093801237C000) (64-bit)").contains("Metroid"));
        assert_eq!(a("PCSX2 v2.2.0"), "");
        assert_eq!(codigos("FPS: 60.00 | Vulkan | 0.0.34 | Demon's Souls [BLUS30443]"), ["blus30443"]);
    }

    /// A linha de comando é do que ele abriu; o que ele tem agora manda mais.
    #[test]
    fn o_que_esta_aberto_agora_vale_mais_que_a_linha() {
        let ler = || vec![jogo(r"C:\J\um.iso"), jogo(r"C:\J\dois.iso")];
        let exe = Path::new(r"C:\Emu\xenia.exe");
        let abriu = Provas { linha: vec![r"C:\J\um.iso".into()], ..Default::default() };
        let trocou = Provas { abertos: vec![r"C:\J\dois.iso".into()], ..abriu.clone() };
        let mut o = Olhar::default();
        assert_eq!(alvo(o.volta(abriu.clone(), exe, None, ler).unwrap()), r"C:\J\um.iso");
        assert_eq!(o.volta(abriu.clone(), exe, None, ler), None, "nada mudou");
        assert_eq!(alvo(o.volta(trocou, exe, None, ler).unwrap()), r"C:\J\dois.iso");
        assert_eq!(o.volta(abriu.clone(), exe, None, ler), Some(None), "fechou o segundo: o primeiro não volta sozinho");
        let menu = Provas { historico: Some((r"C:\J\dois.iso".into(), None)), ..abriu };
        assert_eq!(alvo(Olhar::default().volta(menu, Path::new(r"C:\Emu\retroarch.exe"), None, ler).unwrap()), r"C:\J\dois.iso", "trocou de jogo pelo menu");
        assert_eq!(Olhar::default().volta(Provas::default(), exe, None, ler), Some(None), "só o menu aberto: nenhum jogo inventado");
    }

    /// Fora da lista: o histórico é a palavra da pessoa, e o núcleo diz o console.
    #[test]
    fn a_rom_fora_da_lista_tambem_vale() {
        let d = std::env::temp_dir().join(format!("matrix-emuavulso-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let rom = d.join("Meu Jogo.nes");
        std::fs::write(&rom, [b"NES\x1a\x01\x01".as_slice(), &[0; 32]].concat()).unwrap();
        let p = Provas { historico: Some((rom.clone(), Some("mesen_libretro.dll".into()))), ..Default::default() };
        let a = de_agora(&p, Path::new(r"C:\RA\retroarch.exe"), &[]).expect("o jogo do histórico");
        assert_eq!(a.nome, "Meu Jogo");
        assert_eq!((emulators::system_of(&a.alvo), emulators::rom_of(&a.alvo)), (Some(System::Nes), Some(rom.clone())));
        assert!(avulso(&rom, Path::new(r"C:\RA\retroarch.exe"), Some("snes9x_libretro.dll"), true).is_none(), "o núcleo é de outro console");
        assert!(avulso(&d.join("sumiu.nes"), Path::new(r"C:\RA\retroarch.exe"), None, true).is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Com um processo de verdade segurando o arquivo, e com canos abertos junto.
    #[test]
    fn le_a_linha_e_os_arquivos_de_outro_processo() {
        use std::io::Read;
        use std::os::windows::process::CommandExt;
        let d = std::env::temp_dir().join(format!("matrix-emuproc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let rom = d.join("Jogo com acentuação.iso");
        std::fs::write(&rom, b"disco").unwrap();
        let mut filho = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", "$f=[IO.File]::Open($env:ROM,'Open','Read','Read');[Console]::Out.WriteLine('pronto');[Console]::Out.Flush();[Console]::In.ReadLine()"])
            .env("ROM", &rom).creation_flags(0x0800_0000)
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
        filho.stdout.as_mut().unwrap().read_exact(&mut [0u8; 6]).unwrap();
        let antes = Instant::now();
        let abertos = arquivos_abertos(filho.id());
        let levou = antes.elapsed();
        let processo = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, filho.id()).unwrap() };
        let (linha, idade) = (linha_de_comando(processo), nasceu(processo).unwrap().elapsed().unwrap());
        unsafe { let _ = CloseHandle(processo); }
        let _ = filho.kill();
        let _ = filho.wait();
        println!("{} arquivos em {levou:?}", abertos.len());
        assert!(abertos.iter().any(|a| emulators::chave(a) == emulators::chave(&std::fs::canonicalize(&rom).unwrap())), "{abertos:?}");
        assert_eq!(linha.get(1).map(String::as_str), Some("-NoProfile"), "{linha:?}");
        assert!(idade < Duration::from_secs(60), "{idade:?}");
        assert!(levou < Duration::from_secs(2), "{levou:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// O emulador de verdade aberto agora: `EMU_PID` e `EMU_EXE`.
    #[test]
    #[ignore]
    fn o_que_o_emulador_aberto_mostra() {
        let pid: u32 = std::env::var("EMU_PID").unwrap().parse().unwrap();
        let exe = PathBuf::from(std::env::var("EMU_EXE").unwrap());
        let p = provas(pid, &exe).unwrap();
        println!("{p:#?}\n{:?}", Olhar::default().volta(p.clone(), &exe, None, || conhecidos(&exe)));
    }
}

#[cfg(test)]
#[path = "medida_emulador.rs"]
mod medida;

//! QUICK RESUME (experimental): ao trocar de jogo, o anterior vai inteiro para o SSD (RAM e memória
//! da placa) e volta de onde parou.
//!
//! O trabalho é de duas peças de `native/retomar`: uma que mora no jogo e um condutor de fora. Aqui
//! ficam as decisões: em que jogo a peça entra, quais estão guardados, e o que fazer quando dá errado.
//!
//! DOIS JEITOS. O completo, com a peça: a memória e a placa ficam livres de verdade. E o LEVE, para todo jogo em que a
//! peça não entra ou não conseguiu (32 bits, aberto por fora, outra placa, um que não parou): o Windows pausa os
//! processos dele e manda a memória para o arquivo de paginação; a da placa sai quando o jogo da frente precisar.
//! Nada entra no jogo. De fora ficam só os online e os com proteção contra trapaça: pausado, um cai do servidor, e o
//! outro toma a pausa por trapaça.
//!
//! O JOGO GUARDADO VAI INTEIRO PARA O SSD, e nada dele fica na placa nem na RAM. O que muda é quando:
//! - Ele e o próximo cabem juntos: ele só pausa (0,2 s), o próximo já entra, e ele vai para o SSD logo atrás, sozinho.
//! - Não cabem: ele vai antes (8 a 14 s numa placa cheia), porque o próximo precisa do lugar.
//! QUENTE é o que ainda não foi: escolhido de novo nesse meio-tempo, ele volta na hora.
//!
//! O PROCESSO DO JOGO CONTINUA ABERTO, parado e vazio: os objetos dele no Windows e no driver não cabem em arquivo.
//! Por isso DESLIGAR COM JOGO GUARDADO É HIBERNAR: a energia é cortada do mesmo jeito, e ele volta com o PC. Reiniciar
//! fecha os guardados, e quem reinicia pelo Matrix é avisado antes.
use crate::{bridge_model::Target, session_store::Active};
use serde::{Deserialize, Serialize};
use std::{io::Read, os::windows::process::CommandExt, path::{Path, PathBuf}, process::{Child, Command, Stdio}, sync::{atomic::{AtomicBool, AtomicUsize, Ordering::*}, Mutex}, time::{Duration, Instant}};
use windows::{core::PCWSTR, Win32::{Foundation::*, System::{Memory::*, SystemInformation::*, Threading::*}}};

#[path = "../native/retomar/src/ponte.rs"]
mod ponte;

static LIGADO: AtomicBool = AtomicBool::new(true);
pub fn ligar(sim: bool) { LIGADO.store(sim, Release); }
pub fn ligado() -> bool { LIGADO.load(Acquire) }

/// Os números de `erro`, em `native/retomar/src/condutor/main.rs`.
const PERDIDO: i32 = 20;
const NAO_GUARDADO: i32 = 17;
/// Do `soltar`: a memória dele está no arquivo.
const NO_SSD: i32 = 13;
/// O condutor não chegou a rodar, ou foi cortado.
const SEM_CONDUTOR: i32 = -1;

/* O DIÁRIO. Tudo o que o quick resume fez ou recusou, com a hora: o Matrix abre sem console, e o que ia para a saída
 * de erros se perdia. Só nomes de executável e motivos; nada do que há no jogo. */
fn diario() -> Option<PathBuf> { Some(pasta()?.join("quick-resume.log")) }
fn anotar(o_que: &str) {
    use std::io::Write;
    eprintln!("quick resume: {o_que}");
    if cfg!(test) { return; }
    let Some(p) = diario() else { return };
    // Meio MB chega para semanas; o de antes fica ao lado.
    if p.metadata().is_ok_and(|m| m.len() > 512 << 10) { let _ = std::fs::rename(&p, p.with_extension("antes")); }
    let _ = std::fs::create_dir_all(p.parent().unwrap_or(&p));
    let t = unsafe { GetLocalTime() };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{:02}/{:02} {:02}:{:02}:{:02} {o_que}", t.wDay, t.wMonth, t.wHour, t.wMinute, t.wSecond);
    }
}
fn porque(codigo: i32) -> &'static str {
    match codigo {
        10 => "falta memória RAM livre",
        11 => "falta espaço no disco",
        12 => "por enquanto só funciona com placa NVIDIA",
        31 => "ele não está desenhando nada agora",
        32 => "a placa de vídeo não parou de trabalhar para ele",
        33 | 34 => "este jogo não deixa",
        _ => "ele não respondeu",
    }
}
/// Quanto o Windows ainda precisa poder prometer de memória para abrir outro jogo: a de cada
/// guardado continua reservada, mesmo com o conteúdo no SSD.
const RESERVA: u64 = 16 << 30;

/// Só foi provado nas placas NVIDIA: sem uma no PC, a peça nem entra nos jogos.
fn placa_serve() -> bool {
    // Na prova da sessão, para ela passar pelo jeito leve.
    if cfg!(test) && std::env::var_os("MATRIX_RETOMAR_LEVE").is_some() { return false; }
    use windows::Win32::Graphics::Dxgi::*;
    static SERVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SERVE.get_or_init(|| std::env::var_os("MATRIX_RETOMAR_TESTE").is_some() || unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }.is_ok_and(|f|
        (0..).map_while(|i| unsafe { f.EnumAdapters1(i) }.ok()).any(|a| unsafe { a.GetDesc1() }.is_ok_and(|d| d.VendorId == 0x10DE))))
}
/// Por que este jogo não tem a peça, para quem pediu para guardá-lo.
pub fn sem_peca(pecas: &Pecas) -> &'static str {
    if !ligado() { "O quick resume está desligado nas Configurações." }
    else { pecas.porque.unwrap_or("Ele ainda está abrindo: tente de novo em alguns segundos.") }
}
fn pasta() -> Option<PathBuf> { Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Vitrine").join("guardados")) }
fn condutor() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|p| p.join("media/retomar/matrix_retomar_host.exe")).filter(|p| p.is_file())
}
/// A peça que os jogos carregam: uma cópia com o conteúdo no nome, fora da instalação. Um jogo
/// guardado a segura por horas, e a atualização do Matrix não conseguiria trocar a original.
fn peca() -> Option<&'static Path> {
    use sha2::Digest;
    static PECA: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    PECA.get_or_init(|| {
        let dados = std::fs::read(condutor()?.with_file_name("matrix_retomar.dll")).ok()?;
        let nome: String = sha2::Sha256::digest(&dados).iter().take(8).map(|b| format!("{b:02x}")).collect();
        let (dir, alvo) = (pasta()?, pasta()?.join(format!("peca-{nome}.dll")));
        if alvo.metadata().map(|m| m.len()).ok() != Some(dados.len() as u64) {
            std::fs::create_dir_all(&dir).ok()?;
            let parcial = alvo.with_extension("parcial");
            std::fs::write(&parcial, &dados).ok()?;
            std::fs::rename(&parcial, &alvo).ok()?;
        }
        // As de outras versões: a que um jogo ainda usa o Windows não deixa apagar, e fica.
        for a in std::fs::read_dir(&dir).ok()?.flatten().map(|a| a.path()) {
            if a != alvo && a.file_name().is_some_and(|n| n.to_string_lossy().starts_with("peca-")) { let _ = std::fs::remove_file(a); }
        }
        Some(alvo)
    }).as_deref()
}
/// Um arquivo por jogo: o da próxima vez aproveita o que não mudou.
fn arquivo(alvo: &str) -> Option<PathBuf> {
    let h = alvo.to_lowercase().bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
    Some(pasta()?.join(format!("{h:016x}.mem")))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Guardado {
    pub jogo: Active,
    /// O processo que tem a peça: os outros da sessão ficam abertos como estão.
    pub pid: u32,
    pub nasceu: u64,
    /// MB que ele tinha, e quando foi guardado (segundos desde 1970).
    pub mb: u64,
    pub quando: u64,
    /// Guardado do jeito leve: as janelas que foram minimizadas, para voltarem.
    #[serde(default)]
    pub leve: Option<Vec<isize>>,
    /// Só pausado, com a placa e a RAM no lugar.
    #[serde(default)]
    pub quente: bool,
    /// MB dele que continuam na placa, e quanto ele precisa dela e da RAM para andar.
    #[serde(default)]
    pub na_placa: u64,
    #[serde(default)]
    pub precisa: (u64, u64),
}
/// Um condutor por vez: quem guarda, traz de volta ou esfria segura isto até acabar.
static OBRA: Mutex<()> = Mutex::new(());
fn obra() -> std::sync::MutexGuard<'static, ()> { OBRA.lock().unwrap_or_else(|e| e.into_inner()) }
static LISTA: Mutex<Vec<Guardado>> = Mutex::new(Vec::new());
/// A tela pergunta a cada quadro: sem jogo guardado, nem pega a tranca.
static QUANTOS: AtomicUsize = AtomicUsize::new(0);
fn com_lista<T>(f: impl FnOnce(&mut Vec<Guardado>) -> T) -> T {
    let mut l = LISTA.lock().unwrap_or_else(|e| e.into_inner());
    let r = f(&mut l);
    QUANTOS.store(l.len(), Release);
    r
}
pub fn quantos() -> usize { QUANTOS.load(Acquire) }
/// Do mais novo para o mais antigo.
pub fn lista() -> Vec<Guardado> {
    if quantos() == 0 { return Vec::new(); }
    com_lista(|l| l.iter().rev().cloned().collect())
}
pub fn guardado(alvo: &str) -> bool { quantos() != 0 && com_lista(|l| l.iter().any(|g| g.jogo.target.eq_ignore_ascii_case(alvo))) }
/// O processo é de um jogo guardado: a sessão não o adota.
pub fn e_guardado(pid: u32) -> bool { quantos() != 0 && com_lista(|l| l.iter().any(|g| g.jogo.processes.iter().any(|p| p.pid == pid))) }

fn salvar() {
    let Some(p) = pasta() else { return };
    let texto = com_lista(|l| serde_json::to_vec(&*l)).unwrap_or_default();
    let _ = std::fs::create_dir_all(&p);
    let novo = p.join("guardados.json.novo");
    if std::fs::write(&novo, texto).is_ok() { let _ = std::fs::rename(novo, p.join("guardados.json")); }
}
/// Os que o Matrix de antes começou a guardar, e desde quando se espera por eles.
static A_CAMINHO: Mutex<Vec<(Guardado, Instant)>> = Mutex::new(Vec::new());
/// O jogo está parado agora? `None`: acabou, ou não tem a peça.
fn parado(g: &Guardado) -> Option<bool> { if g.leve.is_some() { return vivo(g.pid, g.nasceu).then_some(true); } ponte_de(g.pid, g.nasceu, |p| p.parado.load(Acquire) != 0) }
/// Os que terminaram de parar entram na lista; os que seguiram andando, ou acabaram, saem da espera.
fn chegaram() -> bool {
    let mut v = A_CAMINHO.lock().unwrap_or_else(|e| e.into_inner());
    let antes = quantos();
    // Dos três primeiros instantes em diante, o condutor já teve de pará-lo; até lá, não se decide nada.
    v.retain(|(g, desde)| match parado(g) {
        Some(true) if ponte_de(g.pid, g.nasceu, |p| p.condutor.load(Acquire) == 0) == Some(true) && desde.elapsed() > Duration::from_secs(5) => {
            anotar(&format!("{}: parou, e voltou para a lista", g.jogo.name));
            com_lista(|l| if !l.iter().any(|o| o.pid == g.pid) { l.push(g.clone()) });
            false
        }
        Some(_) => desde.elapsed() < Duration::from_secs(900),
        None => false,
    });
    quantos() != antes
}

/// Ao abrir o Matrix: os que continuam parados na memória voltam para a lista; o resto é lixo.
pub fn carregar() {
    // O que o primeiro jogo esperaria: qual é a placa, a cópia da peça, e o nome dos aparelhos (ver `native/retomar/src/aparelhos.rs`).
    if !cfg!(test) && ligado() { std::thread::spawn(|| if placa_serve() && peca().is_some() { if let Some(c) = condutor() { let _ = Command::new(c).arg("nomes").creation_flags(0x0800_0000).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status(); } }); }
    let Some(p) = pasta() else { return };
    let l: Vec<Guardado> = std::fs::read(p.join("guardados.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let (l, resto): (Vec<_>, Vec<_>) = l.into_iter().partition(|g| parado(g) == Some(true));
    /* O MATRIX FECHOU COM UM JOGO A CAMINHO DO SSD: o condutor termina sozinho, e o jogo só para daqui a pouco.
     * Tirado da lista agora, ele ficaria parado para sempre, sem ninguém saber dele. */
    let caminho: Vec<_> = resto.into_iter().filter(|g| parado(g) == Some(false)).collect();
    for g in &caminho { anotar(&format!("{}: o Matrix fechou enquanto ele era guardado; espero ele parar", g.jogo.name)); }
    let usados: Vec<_> = l.iter().chain(&caminho).filter_map(|g| arquivo(&g.jogo.target)).collect();
    if !l.is_empty() { anotar(&format!("ao abrir, continuam guardados: {}", l.iter().map(|g| g.jogo.name.as_str()).collect::<Vec<_>>().join(", "))); }
    com_lista(|v| *v = l);
    *A_CAMINHO.lock().unwrap_or_else(|e| e.into_inner()) = caminho.into_iter().map(|g| (g, Instant::now())).collect();
    for e in std::fs::read_dir(&p).into_iter().flatten().flatten() {
        let e = e.path();
        if e.extension().is_some_and(|x| x == "mem") && !usados.contains(&e) { let _ = std::fs::remove_file(e); }
    }
}
/// Lê a memória que a peça divide com o Matrix. `None`: ela não está nesse processo, ou ele acabou.
fn ponte_de<T>(pid: u32, nasceu: u64, f: impl FnOnce(&ponte::Ponte) -> T) -> Option<T> {
    if !vivo(pid, nasceu) { return None; }
    unsafe {
        let h = OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(ponte::nome(pid, nasceu, "").as_ptr())).ok()?;
        let v = MapViewOfFile(h, FILE_MAP_READ, 0, 0, 0);
        let r = (!v.Value.is_null()).then(|| f(&*(v.Value as *const ponte::Ponte)));
        if !v.Value.is_null() { let _ = UnmapViewOfFile(v); }
        let _ = CloseHandle(h);
        r
    }
}
fn com_processo<T>(pid: u32, nasceu: u64, acesso: PROCESS_ACCESS_RIGHTS, f: impl FnOnce(HANDLE) -> T) -> Option<T> {
    unsafe {
        let h = OpenProcess(acesso | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE, false, pid).ok()?;
        let e_ele = ponte::nasceu(h.0) == nasceu && WaitForSingleObject(h, 0) == WAIT_TIMEOUT;
        let r = e_ele.then(|| f(h));
        let _ = CloseHandle(h);
        r
    }
}
fn vivo(pid: u32, nasceu: u64) -> bool { com_processo(pid, nasceu, PROCESS_ACCESS_RIGHTS(0), |_| ()).is_some() }
fn matar(jogo: &Active) {
    for p in &jogo.processes {
        com_processo(p.pid, p.created, PROCESS_TERMINATE, |h| unsafe { let _ = TerminateProcess(h, 0); WaitForSingleObject(h, 5000); });
    }
}

/// Há o que olhar em `podar`?
pub fn ha_o_que_podar() -> bool { quantos() != 0 || !A_CAMINHO.lock().unwrap_or_else(|e| e.into_inner()).is_empty() }
/// Os que fecharam por conta própria (ou pelo Gerenciador de Tarefas) saem da lista.
pub fn podar() {
    // No meio de uma ida ao SSD o jogo pode parecer solto por um instante.
    let _obra = match OBRA.try_lock() { Ok(o) => o, Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(), Err(_) => return };
    if chegaram() { salvar(); }
    if quantos() == 0 { return; }
    // O que voltou a andar por conta própria (o condutor caiu, e a peça o soltou) também sai: ele é um jogo aberto.
    let fora = com_lista(|l| { let (v, m): (Vec<_>, Vec<_>) = std::mem::take(l).into_iter().partition(|g| parado(g) == Some(true)); *l = v; m });
    if fora.is_empty() { return; }
    for g in fora {
        let vive = vivo(g.pid, g.nasceu);
        anotar(&format!("{}: {}", g.jogo.name, if vive { "voltou a andar sozinho" } else { "fechou guardado" }));
        if !vive {
            // Do jeito leve, os outros processos dele (o launcher, o relator de erros) ainda estão pausados.
            if g.leve.is_some() { matar(&g.jogo); }
            esquecer(&g.jogo.target);
        }
    }
    salvar();
}
/// O jogo acabou: o arquivo dele não serve mais.
pub fn esquecer(alvo: &str) {
    if guardado(alvo) { return; }
    if let Some(a) = arquivo(alvo) { let _ = std::fs::remove_file(a); }
}
fn tirar(alvo: &str) -> Option<Guardado> { com_lista(|l| { let i = l.iter().position(|g| g.jogo.target.eq_ignore_ascii_case(alvo))?; Some(l.remove(i)) }) }
/// Fecha um jogo guardado. O que não foi salvo nele se perde.
pub fn descartar(alvo: &str) {
    if let Some(g) = tirar(alvo) { matar(&g.jogo); esquecer(alvo); salvar(); }
}
/// O PC vai desligar. Parados, eles não respondem ao pedido de fechar, e o Windows ficaria esperando.
pub fn encerrar_todos() {
    let todos = com_lista(std::mem::take);
    if todos.is_empty() { return; }
    for g in &todos { matar(&g.jogo); esquecer(&g.jogo.target); }
    salvar();
}
/// O que a confirmação de energia diz a mais. Só reiniciar fecha os guardados: ver `energia`.
pub fn aviso_ao_desligar(reinicia: bool) -> Option<String> {
    let l = lista();
    Some(match (&l[..], reinicia) {
        ([], _) => return None,
        ([g], true) => format!("{} está guardado no quick resume e vai fechar.", g.jogo.name),
        (_, true) => format!("{} jogos guardados no quick resume vão fechar.", l.len()),
        ([g], false) => format!("{} está guardado: o PC hiberna, e ele volta de onde parou.", g.jogo.name),
        (_, false) => format!("{} jogos guardados: o PC hiberna, e eles voltam de onde pararam.", l.len()),
    })
}
/// O texto da confirmação de desligar ou reiniciar.
pub fn nota_ao_desligar(reinicia: bool) -> String {
    match aviso_ao_desligar(reinicia) {
        None => "Salve seu progresso. Os aplicativos receberão o pedido de encerramento.".into(),
        Some(a) if reinicia => format!("{a} O que não foi salvo se perde."),
        Some(a) => a,
    }
}

/// Todo pedido de energia do Matrix passa por aqui. DESLIGAR COM JOGO GUARDADO HIBERNA; se não der, o erro volta para a
/// pessoa e o PC continua ligado: desligar assim mesmo jogaria fora justamente o que ela mandou guardar.
pub fn energia(a: crate::console_model::PowerAction) -> windows::core::Result<()> {
    if a != crate::console_model::PowerAction::Shutdown || quantos() == 0 { return crate::console_power::execute(a); }
    let _obra = obra();
    for g in lista().into_iter().filter(|g| g.quente) { esfriar(&g); }
    use crate::bloqueio::energia::*;
    if !sabe().hibernacao_ligada {
        hibernacao(true).map_err(|e| { anotar(&format!("a hibernação não ligou: {e}")); windows::core::Error::new(E_FAIL, e) })?;
        // Inteiro: o tamanho de sempre (40% da RAM) pode não caber um jogo grande aberto na frente.
        let r = Command::new("powercfg.exe").args(["/hibernate", "/size", "100"]).creation_flags(0x0800_0000).status();
        anotar(&format!("hibernação ligada; tamanho inteiro: {}", r.is_ok_and(|s| s.success())));
    }
    anotar(&format!("desligando com {} guardados: hibernar", quantos()));
    let r = crate::bloqueio::chamar::dormir(Acao::Hibernar);
    if let Err(e) = &r { anotar(&format!("o Windows não hibernou: {e}")); }
    r
}

/* ---------------- a página dele no menu rápido ---------------- */

/// A `chave` da linha que guarda o jogo aberto.
pub const O_ABERTO: &str = "+";
/// Há o que mostrar: está ligado e a placa serve, ou ficou jogo guardado de antes.
pub fn na_tela() -> bool { quantos() > 0 || ligado() }
/// "2 guardados", para o item do menu. Vazio: nenhum.
pub fn resumo() -> String { match quantos() { 0 => String::new(), 1 => "1 guardado".into(), n => format!("{n} guardados") } }
fn ha_quanto(quando: u64) -> String {
    match crate::session_store::now().saturating_sub(quando) / 60 { 0 => "agora".into(), m if m < 60 => format!("há {m} min"), m if m < 48 * 60 => format!("há {} h", m / 60), m => format!("há {} dias", m / 1440) }
}
/// As linhas da página. `armado`: a linha com o "Fechar?" à espera do A.
pub fn vista(aberto: Option<&str>, armado: Option<usize>, recado: &str) -> crate::dlss5::Vista { montar(&lista(), aberto, armado, recado) }
fn montar(guardados: &[Guardado], aberto: Option<&str>, armado: Option<usize>, recado: &str) -> crate::dlss5::Vista {
    use crate::dlss5::{Linha, Textos, Vista};
    let mut linhas = Vec::new();
    if let Some(nome) = aberto {
        linhas.push(Linha::de_fora("Aberto agora".into(), Textos { nome: nome.into(), no_a: "Guardar no SSD", chave: O_ABERTO.into(), no_x: "",
            explica: "Para o jogo onde ele está e leva tudo para o SSD. A placa de vídeo e a memória ficam livres para outro jogo.".into() }));
    }
    for g in guardados {
        let fechar = armado == Some(linhas.len());
        let tamanho = if g.mb >= 1024 { format!(" Eram {} GB de memória.", (g.mb + 512) / 1024) } else { String::new() };
        linhas.push(Linha::de_fora(if fechar { "Fechar?".into() } else { ha_quanto(g.quando) }, Textos {
            nome: g.jogo.name.clone(), chave: g.jogo.target.clone(),
            no_a: if fechar { "Fechar o jogo" } else { "Voltar ao jogo" }, no_x: if fechar { "" } else { "Fechar o jogo" },
            explica: if g.quente && !fechar { "Acabou de pausar, e está indo inteiro para o SSD. A placa e a memória ficam livres em instantes.".into() } else if g.leve.is_some() && !fechar { "Pausado no Windows. A memória dele sai da RAM, e a da placa é liberada quando outro jogo precisar. Ele volta de onde parou.".into() } else if fechar { "O jogo fecha, e o que não foi salvo nele se perde. O B desiste.".into() } else { format!("Guardado no SSD.{tamanho} Ele volta de onde parou.") },
        }));
    }
    // A linha do jogo aberto não se fecha por aqui.
    if linhas.is_empty() {
        linhas.push(Linha::de_fora(String::new(), Textos { nome: "Nenhum jogo guardado".into(),
            explica: "Com um jogo aberto, abra outro: o primeiro vem para cá em vez de fechar, e volta de onde parou.".into(), ..Default::default() }));
    }
    let aviso = if recado.is_empty() { "Experimental: salve antes. Desligar pelo Matrix hiberna o PC, e os guardados voltam. Reiniciar fecha todos." } else { recado };
    Vista { linhas, aviso: aviso.into() }
}
/// Para as fotos e os testes da tela.
pub fn exemplo() -> crate::dlss5::Vista {
    let g = |nome: &str, mb, ha| Guardado { jogo: Active { target: nome.into(), name: nome.into(), steam_id: 0, xbox_id: None, processes: Vec::new(), checkpoint: 0 }, pid: 0, nasceu: 0, mb, quando: crate::session_store::now() - ha, leve: None, quente: false, na_placa: 0, precisa: (0, 0) };
    montar(&[g("Cyberpunk 2077", 19_400, 720), g("The Witcher 3: Wild Hunt - Game of the Year Edition", 9_100, 14_500), g("Hollow Knight", 900, 90_000)], Some("Sekiro: Shadows Die Twice"), None, "")
}

pub enum Falha {
    /// O jogo continua aberto, como estava.
    Fica(String),
    /// O jogo fechou no caminho.
    Fechou(String),
}
const PRAZO: Duration = Duration::from_secs(900);
/// Roda o condutor até o fim. `Err`: o código dele.
fn conduzir(args: &[String]) -> Result<String, i32> {
    let diario = || pasta().and_then(|p| { std::fs::create_dir_all(&p).ok()?; std::fs::OpenOptions::new().create(true).append(true).open(p.join("quick-resume.log")).ok() });
    let mut filho = Command::new(condutor().ok_or(SEM_CONDUTOR)?).args(args).creation_flags(0x0800_0000)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(diario().map_or_else(Stdio::null, Stdio::from)).spawn().map_err(|_| SEM_CONDUTOR)?;
    let inicio = Instant::now();
    let codigo = loop {
        match filho.try_wait() {
            Ok(Some(c)) => break c.code().unwrap_or(-1),
            /* CORTAR AQUI PERDE O JOGO: no meio do caminho a peça não tem como soltá-lo, e o encerra. Cada passo do
             * condutor já tem o prazo dele (90 s); este é só para o que ficou preso de verdade. */
            Ok(None) if inicio.elapsed() > PRAZO => { let _ = filho.kill(); let _ = filho.wait(); break -1; }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => break -1,
        }
    };
    let mut dito = String::new();
    if let Some(mut s) = filho.stdout.take() { let _ = s.read_to_string(&mut dito); }
    anotar(&format!("{} {} -> {codigo} em {:.2} s: {}", args[0], args[1], inicio.elapsed().as_secs_f32(), dito.trim()));
    if codigo == 0 { Ok(dito) } else { Err(codigo) }
}
fn valor(dito: &str, chave: &str) -> u64 {
    dito.split_whitespace().find_map(|p| p.strip_prefix(chave)?.strip_prefix('=')?.split('.').next()?.parse().ok()).unwrap_or(0)
}

/* ---------------- quanto cada jogo ocupa ---------------- */

/// O que se espera de um jogo nunca visto, em MB: um grande. Errar para mais custa uns segundos; para menos, a placa
/// ficaria cheia com o jogo já andando.
const DESCONHECIDO: (u64, u64) = (12_000, 8_000);
/// Do que a placa e a RAM têm, o que fica para o Windows, o Matrix e o que o jogo ainda vai pedir.
const FOLGA: (u64, u64) = (2_000, 3_000);
fn arquivo_do_consumo() -> Option<PathBuf> { Some(pasta()?.join("quanto-ocupam.txt")) }
/// (alvo, placa, RAM), do mais antigo para o mais novo.
fn consumo() -> Vec<(String, u64, u64)> {
    arquivo_do_consumo().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default().lines().filter_map(|l| {
        let mut v = l.rsplitn(3, '\t');
        let (ram, placa) = (v.next()?.parse().ok()?, v.next()?.parse().ok()?);
        Some((v.next()?.to_string(), placa, ram))
    }).collect()
}
/// Vale o maior que já se viu, puxado devagar para o de agora: um menu ocupa menos do que o jogo andando.
fn aprender(alvo: &str, (placa, ram): (u64, u64)) {
    if placa == 0 || alvo.contains(['\t', '\n']) { return; }
    let mut v = consumo();
    let era = v.iter().position(|c| c.0.eq_ignore_ascii_case(alvo)).map(|i| v.remove(i));
    let junta = |era: u64, agora: u64| agora.max((era * 9 + agora) / 10);
    let (p, r) = era.map_or((placa, ram), |e| (junta(e.1, placa), junta(e.2, ram)));
    v.push((alvo.into(), p, r));
    let fora = v.len().saturating_sub(300);
    let texto: String = v[fora..].iter().map(|c| format!("{}\t{}\t{}\n", c.0, c.1, c.2)).collect();
    if let Some(a) = arquivo_do_consumo() { let _ = std::fs::write(a, texto); }
}
/// O que falta à placa e à RAM para este jogo andar: um pausado já tem tudo no lugar.
fn vai_precisar(alvo: &str) -> (u64, u64) {
    if let Some(g) = com_lista(|l| l.iter().find(|g| g.jogo.target.eq_ignore_ascii_case(alvo)).cloned()) {
        if g.quente { return (0, 0); }
        if g.precisa != (0, 0) { return (g.precisa.0.saturating_sub(g.na_placa), g.precisa.1); }
    }
    consumo().into_iter().find(|c| c.0.eq_ignore_ascii_case(alvo)).map_or(DESCONHECIDO, |c| (c.1, c.2))
}
fn ram_livre() -> u64 {
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() { m.ullAvailPhys >> 20 } else { 0 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Jeito { Quente, Frio }
/// `cabem`: o tamanho da placa. `parados`: o que os outros guardados ainda têm nela. Tudo em MB.
fn escolher(cabem: u64, parados: u64, este: u64, proximo: (u64, u64), livre: u64) -> Jeito {
    if cabem == 0 || parados + este + proximo.0 + FOLGA.0 > cabem || livre < proximo.1 + FOLGA.1 { Jeito::Frio } else { Jeito::Quente }
}

/// Leva o jogo para o SSD, ou só o pausa e deixa a ida para `esfriar_os_pausados`. `proximo`: o que vai abrir no lugar.
/// Só volta quando ele está parado, com o lugar livre para o próximo.
pub fn guardar(jogo: Active, pid: u32, nasceu: u64, proximo: Option<&str>) -> Result<(), Falha> {
    let _obra = obra();
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() && m.ullAvailPageFile < RESERVA {
        return Err(Falha::Fica(if quantos() == 0 { "falta memória no Windows para mais um jogo".into() } else { "já há jogos guardados demais: feche um deles".into() }));
    }
    let Some(arq) = arquivo(&jogo.target) else { return Err(Falha::Fica("sem a pasta dos jogos guardados".into())) };
    let arq = arq.to_string_lossy().into_owned();
    /* A ANOTAÇÃO VAI ANTES. Se o Matrix cair no meio, o condutor termina sozinho, e o jogo parado
     * ainda tem quem saiba dele: ver `carregar`. */
    let (alvo, nome) = (jogo.target.clone(), jogo.name.clone());
    // Até se saber que ele foi mesmo para o arquivo, vale o que é: parado com tudo no lugar.
    com_lista(|l| { l.retain(|g| !g.jogo.target.eq_ignore_ascii_case(&alvo)); l.push(Guardado { jogo, pid, nasceu, mb: 0, quando: crate::session_store::now(), leve: None, quente: proximo.is_some(), na_placa: 0, precisa: (0, 0) }); });
    salvar();
    let mudar = |f: &dyn Fn(&mut Guardado)| { com_lista(|l| if let Some(g) = l.iter_mut().find(|g| (g.pid, g.nasceu) == (pid, nasceu)) { f(g) }); salvar(); };
    let quem = [pid.to_string(), nasceu.to_string()];
    let r = (|| {
        let mut jeito = Jeito::Frio;
        if let Some(outro) = proximo {
            let dito = conduzir(&["pausar".into(), quem[0].clone(), quem[1].clone()])?;
            let precisa = (valor(&dito, "vram"), valor(&dito, "ram"));
            aprender(&alvo, precisa);
            mudar(&|g| { (g.na_placa, g.precisa, g.mb) = (precisa.0, precisa, precisa.0 + precisa.1); });
            let (cabem, quer) = (valor(&dito, "cabem"), vai_precisar(outro));
            abrir_lugar(cabem, quer, &[&alvo, outro]);
            let parados = com_lista(|l| l.iter().filter(|g| (g.pid, g.nasceu) != (pid, nasceu)).map(|g| g.na_placa).sum());
            jeito = escolher(cabem, parados, precisa.0, quer, ram_livre());
            anotar(&format!("{nome}: {jeito:?}. Ele tem {} + {} MB, o próximo quer {} + {}, os outros têm {parados}; placa de {cabem}, RAM livre {}", precisa.0, precisa.1, quer.0, quer.1, ram_livre()));
        }
        if jeito == Jeito::Quente { return Ok(()); }
        let dito = conduzir(&["guardar".into(), quem[0].clone(), quem[1].clone(), arq.clone()])?;
        mudar(&|g| {
            g.quente = false;
            g.na_placa = 0;
            let vram = valor(&dito, "vram");
            if g.precisa == (0, 0) { g.precisa = (vram, valor(&dito, "jogo").saturating_sub(vram)); g.mb = valor(&dito, "jogo"); }
        });
        Ok(())
    })();
    match r {
        Ok(()) => Ok(()),
        Err(c) => {
            tirar(&alvo);
            salvar();
            if c == PERDIDO || !vivo(pid, nasceu) { esquecer(&alvo); return Err(Falha::Fechou(porque(c).into())); }
            Err(Falha::Fica(porque(c).into()))
        }
    }
}
/// Os pausados há mais tempo vão para o SSD até o próximo jogo caber. Os dois da troca ficam como estão.
fn abrir_lugar(cabem: u64, quer: (u64, u64), menos: &[&str]) {
    for g in lista().into_iter().rev().filter(|g| g.quente && !menos.iter().any(|m| g.jogo.target.eq_ignore_ascii_case(m))) {
        let na_placa: u64 = com_lista(|l| l.iter().map(|g| g.na_placa).sum());
        if na_placa + quer.0 + FOLGA.0 <= cabem && ram_livre() >= quer.1 + FOLGA.1 { return; }
        esfriar(&g);
    }
}
/// Um pausado vai inteiro para o SSD. Quem chama tem a `obra`.
fn esfriar(g: &Guardado) -> bool {
    let Some(arq) = arquivo(&g.jogo.target) else { return false };
    let r = conduzir(&["guardar".into(), g.pid.to_string(), g.nasceu.to_string(), arq.to_string_lossy().into_owned()]);
    // O Matrix pode ter caído depois de ele ir, e a anotação ainda dizer quente.
    let ja_estava = || parado(g) == Some(true) && ponte_de(g.pid, g.nasceu, |p| p.sem_volta.load(Acquire) != 0) == Some(true);
    let foi = r.is_ok() || r == Err(NO_SSD) && ja_estava();
    if foi {
        anotar(&format!("{}: foi inteiro para o SSD", g.jogo.name));
        com_lista(|l| if let Some(o) = l.iter_mut().find(|o| (o.pid, o.nasceu) == (g.pid, g.nasceu)) { o.quente = false; o.na_placa = 0; });
    } else {
        anotar(&format!("{}: não foi para o SSD ({:?})", g.jogo.name, r.err()));
        // Desfeito, ele voltou a andar atrás do outro: pausa-se de novo, do jeito leve.
        if !vivo(g.pid, g.nasceu) { tirar_este(g); esquecer(&g.jogo.target); }
        else if parado(g) == Some(false) && tirar_este(g) { let _ = guardar_leve(g.jogo.clone(), g.pid, g.nasceu); }
    }
    salvar();
    foi
}
/// Só se ainda for ele: no meio da ida, a pessoa pode tê-lo fechado.
fn tirar_este(g: &Guardado) -> bool { com_lista(|l| { let n = l.len(); l.retain(|o| (o.pid, o.nasceu) != (g.pid, g.nasceu)); l.len() != n }) }

static ESFRIANDO: AtomicBool = AtomicBool::new(false);
/// Depois de uma recusa (pouca RAM livre, quase sempre), quando tentar de novo.
static DE_NOVO: Mutex<Option<Instant>> = Mutex::new(None);
/// OS QUE SÓ PAUSARAM VÃO PARA O SSD, um por vez, com o próximo jogo já na tela. Chamada de tempos em tempos.
pub fn esfriar_os_pausados() {
    let proximo = || lista().into_iter().rev().find(|g| g.quente && ponte_de(g.pid, g.nasceu, |p| p.condutor.load(Acquire) == 0) == Some(true));
    if quantos() == 0 || DE_NOVO.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| Instant::now() < t) { return; }
    if proximo().is_none() || ESFRIANDO.swap(true, AcqRel) { return; }
    std::thread::spawn(move || {
        /* SEM FILA: com a pessoa trocando de jogo, quem espera pela obra é ela. Esperando aqui também, a ida de um jogo ao
         * SSD entrava entre guardar um e trazer o outro, e a troca de 3 s levava 12. Fica para a próxima chamada. */
        if let Ok(_obra) = OBRA.try_lock() {
            if proximo().is_some_and(|g| !esfriar(&g)) { *DE_NOVO.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + Duration::from_secs(20)); }
        }
        ESFRIANDO.store(false, Release);
    });
}

/* ---------------- o jeito leve ---------------- */

#[link(name = "ntdll")]
extern "system" {
    fn NtSuspendProcess(p: HANDLE) -> i32;
    fn NtResumeProcess(p: HANDLE) -> i32;
}
/// As janelas à vista destes processos.
fn janelas_de(pids: &[u32]) -> Vec<isize> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    struct Busca<'a> { pids: &'a [u32], v: Vec<isize> }
    unsafe extern "system" fn ver(h: HWND, l: LPARAM) -> BOOL {
        let b = &mut *(l.0 as *mut Busca);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if b.pids.contains(&pid) && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() && GetWindow(h, GW_OWNER).unwrap_or_default().0.is_null() { b.v.push(h.0 as isize); }
        true.into()
    }
    let mut b = Busca { pids, v: Vec::new() };
    unsafe { let _ = EnumWindows(Some(ver), LPARAM(&mut b as *mut _ as isize)); }
    b.v
}
/// Pausa ou solta os processos do jogo. `false`: nem todos obedeceram.
fn mandar(jogo: &Active, pausa: bool) -> bool {
    jogo.processes.iter().filter(|p| vivo(p.pid, p.created)).all(|p| com_processo(p.pid, p.created, PROCESS_SUSPEND_RESUME | PROCESS_SET_QUOTA, |h| unsafe {
        let r = if pausa { NtSuspendProcess(h) } else { NtResumeProcess(h) };
        // A RAM dele fica para o jogo da frente.
        if pausa && r >= 0 { let _ = windows::Win32::System::ProcessStatus::K32EmptyWorkingSet(h); }
        r >= 0
    }) == Some(true))
}
/// Guarda sem peça nenhuma. `Err`: o jogo continua aberto e andando.
pub fn guardar_leve(jogo: Active, pid: u32, nasceu: u64) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, ShowWindowAsync, SW_MINIMIZE};
    let pids: Vec<u32> = jogo.processes.iter().map(|p| p.pid).collect();
    let janelas = janelas_de(&pids);
    // Antes de pausar: parado, ele não teria como sair da tela, e a cobriria para sempre.
    for h in &janelas { unsafe { let _ = ShowWindowAsync(HWND(*h as *mut _), SW_MINIMIZE); } }
    let ate = Instant::now() + Duration::from_secs(3);
    while Instant::now() < ate && janelas.iter().any(|h| !unsafe { IsIconic(HWND(*h as *mut _)) }.as_bool()) { std::thread::sleep(Duration::from_millis(20)); }
    // Um instante para ele terminar o que a minimizada pede (trocar de modo de tela, soltar o som).
    std::thread::sleep(Duration::from_millis(if janelas.is_empty() { 0 } else { 400 }));
    let (alvo, nome) = (jogo.target.clone(), jogo.name.clone());
    // A anotação vai antes, como no completo: um processo pausado sempre tem quem saiba dele.
    com_lista(|l| { l.retain(|g| !g.jogo.target.eq_ignore_ascii_case(&alvo)); l.push(Guardado { jogo: jogo.clone(), pid, nasceu, mb: 0, quando: crate::session_store::now(), leve: Some(janelas.clone()), quente: false, na_placa: 0, precisa: (0, 0) }); });
    salvar();
    if mandar(&jogo, true) { anotar(&format!("{nome}: guardado do jeito leve ({} processos)", pids.len())); return Ok(()); }
    let _ = mandar(&jogo, false);
    mostrar(&janelas);
    tirar(&alvo);
    salvar();
    anotar(&format!("{nome}: o Windows não deixou pausar"));
    Err("o Windows não deixou pausá-lo".into())
}
fn mostrar(janelas: &[isize]) {
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindowAsync, SW_RESTORE};
    for h in janelas { unsafe { let _ = ShowWindowAsync(HWND(*h as *mut _), SW_RESTORE); } }
}

pub enum Volta {
    Voltou(Guardado),
    /// Não deu agora, e ele continua guardado, inteiro: dá para tentar de novo.
    Continua(String),
    /// Não tem mais volta. Os processos dele foram encerrados.
    Perdido,
}
/// O que fazer depois do condutor, pelo código dele e pelo estado do jogo: `parado`, `None` se ele acabou.
#[derive(Debug, PartialEq)]
enum Depois { Voltou, Continua, Perdido }
fn depois_de_voltar(r: Result<(), i32>, parado: Option<bool>) -> Depois {
    match (r, parado) {
        (Ok(()), _) => Depois::Voltou,
        // Andando, ele está de volta, tenha o condutor dito o que for: o 17 é justamente "não está guardado".
        (Err(_), Some(false)) => Depois::Voltou,
        // O condutor nem mexeu nele: o arquivo e o jogo estão como estavam.
        (Err(SEM_CONDUTOR), Some(true)) => Depois::Continua,
        (Err(_), _) => Depois::Perdido,
    }
}
/// Traz o jogo de volta, andando. ENCERRAR É O ÚLTIMO CASO: ali está o que a pessoa não salvou.
pub fn voltar(alvo: &str) -> Volta {
    // Se ele está a caminho do SSD, termina de ir e volta de lá.
    let _obra = obra();
    let Some(g) = tirar(alvo) else { return Volta::Perdido };
    if let Some(janelas) = g.leve.clone() {
        let andou = mandar(&g.jogo, false);
        mostrar(&janelas);
        anotar(&format!("{}: voltou do jeito leve{}", g.jogo.name, if andou { "" } else { " (algum processo não obedeceu)" }));
        let vive = vivo(g.pid, g.nasceu);
        if !vive { matar(&g.jogo); esquecer(&g.jogo.target); }
        salvar();
        return if vive { Volta::Voltou(g) } else { Volta::Perdido };
    }
    let do_ssd = || arquivo(&g.jogo.target).ok_or(SEM_CONDUTOR)
        .and_then(|a| conduzir(&["voltar".into(), g.pid.to_string(), g.nasceu.to_string(), a.to_string_lossy().into_owned()]));
    let r = if g.quente {
        match conduzir(&["soltar".into(), g.pid.to_string(), g.nasceu.to_string()]) {
            // O Matrix caiu enquanto ele esfriava: a anotação diz quente, e ele já está no SSD.
            Err(NO_SSD) => do_ssd(),
            // Pausado com tudo no lugar, uma recusa não estraga nada: ele continua inteiro.
            Err(c) if c != PERDIDO && c != NAO_GUARDADO => Err(SEM_CONDUTOR),
            r => r,
        }
    } else { do_ssd() };
    let depois = depois_de_voltar(r.map(|_| ()), parado(&g));
    if depois != Depois::Voltou { anotar(&format!("{}: a volta não foi a de sempre ({depois:?})", g.jogo.name)); }
    let volta = match depois {
        Depois::Voltou => Volta::Voltou(g),
        Depois::Continua => {
            let nome = g.jogo.name.clone();
            com_lista(|l| l.push(g));
            Volta::Continua(format!("{nome} não voltou agora, mas continua guardado, inteiro. Tente de novo; se repetir, reabra o Matrix."))
        }
        Depois::Perdido => { matar(&g.jogo); esquecer(&g.jogo.target); Volta::Perdido }
    };
    salvar();
    volta
}

/* A PEÇA ENTRA CEDO OU NÃO ENTRA: ela precisa ver o jogo criar tudo na placa. Um jogo aberto há mais
 * que isto já criou, e guardá-lo não daria certo. */
const RECEM_ABERTO: u64 = 60 * 10_000_000;
struct Entrada { pid: u32, nasceu: u64, exe: String, filho: Option<Child>, quando: Instant, pronta: bool, processo: Option<HANDLE> }
impl Drop for Entrada {
    fn drop(&mut self) {
        let Some(h) = self.processo.take() else { return };
        let mut codigo = 0;
        unsafe {
            if self.pronta && GetExitCodeProcess(h, &mut codigo).is_ok() && crate::jogo_sem_foco::caiu_sozinho(h, codigo, self.quando.elapsed()) { anotar_queda(&self.exe); }
            let _ = CloseHandle(h);
        }
    }
}
fn arquivo_das_quedas() -> Option<PathBuf> { Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Vitrine").join("jogos-quick-resume.txt")) }
/// O jogo caiu logo depois de a peça entrar: nele ela não entra mais.
fn anotar_queda(exe: &str) {
    use std::io::Write;
    anotar(&format!("{exe} caiu logo depois de abrir; a peça não entra mais nele"));
    if let Some(mut f) = arquivo_das_quedas().and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok()) { let _ = writeln!(f, "{exe}"); }
}
fn ja_caiu(exe: &str) -> bool {
    arquivo_das_quedas().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|t| crate::jogo_sem_foco::quedas_em(&t, exe) > 0)
}

const PROTEGIDO: &str = "Ele tem proteção contra trapaça: pausado, seria tomado por trapaça.";
const ONLINE: &str = "Ele é um jogo online: pausado, cairia do servidor.";
/// A peça nos processos da sessão atual.
#[derive(Default)]
pub struct Pecas {
    v: Vec<Entrada>, recusados: Vec<(u32, u64)>,
    /// Por que a peça não está no jogo, para dizer a quem pediu.
    porque: Option<&'static str>,
    /// Nem do jeito leve: online, ou com proteção contra trapaça.
    nunca: bool,
}
/// O que o condutor disse ao não pôr a peça.
fn porque_nao_entrou(codigo: Option<i32>) -> &'static str {
    match codigo {
        Some(4) => "Ele é um jogo de 32 bits, e o quick resume só leva os de 64.",
        Some(5) => "Ele tem proteção contra trapaça, e nesses o quick resume não entra.",
        _ => "Ele não aceitou a peça do quick resume nesta abertura. Feche e abra de novo pelo Matrix.",
    }
}
impl Pecas {
    /// Ainda não entrou em ninguém: vale olhar o jogo mais vezes.
    pub fn com_pressa(&self) -> bool { ligado() && placa_serve() && self.recusados.is_empty() && self.v.iter().all(|e| e.filho.is_some()) }
    /// O jeito leve serve para o jogo desta sessão? Só depois de se saber que ele não é online nem protegido.
    pub fn leve_serve(&self) -> bool { ligado() && !self.nunca && (self.porque.is_some() && !self.recusados.is_empty() || self.v.iter().any(|e| e.filho.is_none())) }
    pub fn pronta(&self, pid: u32, nasceu: u64) -> bool { self.v.iter().any(|e| (e.pid, e.nasceu) == (pid, nasceu) && e.pronta) }
    /// Chamada enquanto o jogo abre, e depois a cada olhada na sessão.
    pub fn cuidar(&mut self, alvo: &Target, raiz: Option<&Path>, origem: &str, steam_id: u32) {
        for e in self.v.iter_mut() {
            let Some(c) = e.filho.as_mut() else { continue };
            match c.try_wait() {
                Ok(None) if e.quando.elapsed() < Duration::from_secs(20) => {}
                Ok(None) => { let _ = c.kill(); let _ = c.wait(); e.filho = None; }
                r => {
                    let codigo = r.ok().flatten().and_then(|s| s.code());
                    e.pronta = codigo == Some(0);
                    self.porque = (!e.pronta).then(|| porque_nao_entrou(codigo));
                    self.nunca |= codigo == Some(5);
                    anotar(&format!("a peça {} em {} ({} ms{})", if e.pronta { "entrou" } else { "não entrou" }, e.exe, e.quando.elapsed().as_millis(), codigo.filter(|c| *c != 0).map_or(String::new(), |c| format!(", código {c}"))));
                    e.filho = None;
                }
            }
        }
        let quem = (alvo.pid, alvo.born);
        if !ligado() || self.recusados.contains(&quem) || self.v.iter().any(|e| (e.pid, e.nasceu) == quem) { return; }
        match self.pode(alvo, origem, steam_id) {
            Err((motivo, nunca)) => {
                self.nunca |= nunca;
                anotar(&format!("a peça não entra em {}: {motivo}", alvo.exe));
                self.porque = Some(motivo);
                self.recusados.push(quem);
                return;
            }
            Ok(false) => { self.porque = Some("A loja ainda não respondeu se ele é um jogo online: tente de novo em alguns segundos."); return; }
            Ok(true) => {}
        }
        let exe = Path::new(&alvo.exe);
        let raiz = raiz.map_or_else(|| crate::tela_cheia::raiz_do_exe(exe), Path::to_path_buf);
        let filho = condutor().zip(peca()).and_then(|(c, peca)| Command::new(c).args(["entrar", &alvo.pid.to_string(), &alvo.born.to_string(), &alvo.exe]).arg(raiz).arg(peca)
            .creation_flags(0x0800_0000).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok());
        if filho.is_none() {
            anotar("sem as peças do quick resume na instalação: só o jeito leve");
            self.porque = Some("As peças do quick resume não estão na instalação do Matrix.");
            self.recusados.push(quem);
            return;
        }
        let processo = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, alvo.pid).ok() };
        self.v.push(Entrada { pid: alvo.pid, nasceu: alvo.born, exe: alvo.exe.clone(), filho, quando: Instant::now(), pronta: false, processo });
    }
    /// `false`: ainda não dá para saber (a loja não respondeu se o jogo é online). `Err`: não, e por quê.
    fn pode(&self, alvo: &Target, origem: &str, steam_id: u32) -> Result<bool, (&'static str, bool)> {
        use crate::{crack_hv::script_do_jogo, jogo_online::{de_loja, parecer, Parecer}, jogo_sem_foco::{arquitetura, protegido}};
        let agora = unsafe { let f = GetSystemTimeAsFileTime(); (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64 };
        let ja_tem = ponte_de(alvo.pid, alvo.born, |p| p.pronta.load(Acquire) == 1) == Some(true);
        if !ja_tem && agora.saturating_sub(alvo.born) > RECEM_ABERTO {  // Aberto por fora, só serve o jeito leve; e online ou protegido, nem ele.
            if protegido(origem) || protegido(&alvo.exe) { return Err((PROTEGIDO, true)); }
            return match parecer(steam_id, de_loja(origem) || de_loja(&alvo.exe)) { Parecer::Pode => Err(("Ele já estava aberto antes de o Matrix cuidar dele.", false)), Parecer::NaoPode => Err((ONLINE, true)), Parecer::Esperando => Ok(false) };
        }
        let exe = Path::new(&alvo.exe);
        if protegido(origem) || protegido(&alvo.exe) { return Err((PROTEGIDO, true)); }
        let online = parecer(steam_id, de_loja(origem) || de_loja(&alvo.exe));
        if matches!(online, Parecer::NaoPode) { return Err((ONLINE, true)); }
        if matches!(online, Parecer::Esperando) { return Ok(false); }
        if !placa_serve() { return Err(("O jeito completo só funciona com placa NVIDIA.", false)); }
        if arquitetura(exe) != Some("x64") { return Err(("Ele é um jogo de 32 bits.", false)); }
        if ja_caiu(&alvo.exe) { return Err(("Ele já caiu ao abrir com a peça do quick resume, e por isso abre sem ela.", false)); }
        if script_do_jogo(Path::new(origem)).is_some() || script_do_jogo(exe).is_some() { return Err(("A proteção deste jogo não deixa a peça do quick resume entrar.", false)); }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_lista_acha_o_jogo_e_avisa_ao_desligar() {
        let g = |alvo: &str, nome: &str, pid| Guardado {
            jogo: Active { target: alvo.into(), name: nome.into(), steam_id: 0, xbox_id: None, processes: vec![crate::session_store::Identity { pid, created: 1, exe: alvo.into() }], checkpoint: 0 },
            pid, nasceu: 1, mb: 0, quando: 0, leve: None, quente: false, na_placa: 0, precisa: (0, 0),
        };
        assert!(!guardado("C:\\A\\a.exe") && aviso_ao_desligar(true).is_none());
        com_lista(|l| l.push(g("C:\\A\\a.exe", "Alfa", 11)));
        assert!(guardado("c:\\a\\A.EXE") && !guardado("C:\\B\\b.exe") && e_guardado(11) && !e_guardado(12));
        assert_eq!(aviso_ao_desligar(true).unwrap(), "Alfa está guardado no quick resume e vai fechar.");
        assert_eq!(nota_ao_desligar(false), "Alfa está guardado: o PC hiberna, e ele volta de onde parou.");
        com_lista(|l| l.push(g("C:\\B\\b.exe", "Beta", 12)));
        assert_eq!(lista().iter().map(|g| g.jogo.name.as_str()).collect::<Vec<_>>(), ["Beta", "Alfa"], "o mais novo primeiro");
        assert!(aviso_ao_desligar(true).unwrap().starts_with("2 jogos"));
        assert_eq!(tirar("c:\\b\\b.exe").unwrap().pid, 12);
        com_lista(|l| l.clear());
        assert!(!e_guardado(11));
    }
    #[test]
    fn a_pagina_guarda_o_aberto_volta_aos_guardados_e_pergunta_antes_de_fechar() {
        let v = exemplo();
        let t = |v: &crate::dlss5::Vista, i: usize| v.linhas[i].textos.clone().unwrap();
        assert_eq!((v.linhas.len(), t(&v, 0).chave.as_str(), t(&v, 0).no_x), (4, O_ABERTO, ""));
        assert_eq!((v.linhas[1].valor.as_str(), t(&v, 1).no_a, t(&v, 1).no_x), ("há 12 min", "Voltar ao jogo", "Fechar o jogo"));
        assert!(t(&v, 1).explica.contains("19 GB") && !t(&v, 3).explica.contains("GB de"));
        let g = Guardado { jogo: Active { target: "a".into(), name: "A".into(), steam_id: 0, xbox_id: None, processes: Vec::new(), checkpoint: 0 }, pid: 0, nasceu: 0, mb: 0, quando: 0, leve: None, quente: false, na_placa: 0, precisa: (0, 0) };
        let v = montar(&[g], None, Some(0), "recado");
        assert_eq!((v.linhas[0].valor.as_str(), t(&v, 0).no_a, v.aviso.as_str()), ("Fechar?", "Fechar o jogo", "recado"));
        let v = montar(&[], None, None, "");
        assert_eq!((v.linhas.len(), t(&v, 0).chave.as_str(), v.linhas[0].dicas().as_str()), (1, "", "[B] Voltar"));
    }
    #[test]
    fn a_temperatura_de_cada_troca() {
        // Os números da 5090 com 32 GB de RAM: dois grandes cabem juntos na placa.
        let livre_ram = 14_000;
        assert_eq!(escolher(32_187, 0, 14_079, (12_000, 8_000), livre_ram), Jeito::Quente);
        assert_eq!(escolher(32_187, 0, 14_079, (14_000, 14_000), livre_ram), Jeito::Frio, "a RAM não dá para os dois");
        assert_eq!(escolher(32_187, 14_000, 14_079, (12_000, 8_000), livre_ram), Jeito::Frio, "um terceiro grande não cabe");
        assert_eq!(escolher(32_187, 14_000, 14_079, (0, 0), livre_ram), Jeito::Quente, "voltar para um que já está na placa");
        assert_eq!(escolher(8_000, 0, 5_000, (4_000, 4_000), livre_ram), Jeito::Frio);
        assert_eq!(escolher(0, 0, 0, (0, 0), livre_ram), Jeito::Frio, "sem os contadores, o caminho certo");
    }

    /// Encerrar um jogo guardado joga fora o que a pessoa não salvou: só quando não há outro jeito.
    #[test]
    fn so_se_encerra_o_que_nao_tem_volta() {
        assert_eq!(depois_de_voltar(Ok(()), Some(false)), Depois::Voltou);
        assert_eq!(depois_de_voltar(Err(NAO_GUARDADO), Some(false)), Depois::Voltou, "já tinha voltado sozinho");
        assert_eq!(depois_de_voltar(Err(SEM_CONDUTOR), Some(true)), Depois::Continua, "o condutor nem rodou");
        assert_eq!(depois_de_voltar(Err(PERDIDO), None), Depois::Perdido);
        assert_eq!(depois_de_voltar(Err(PERDIDO), Some(true)), Depois::Perdido);
        assert_eq!(depois_de_voltar(Err(SEM_CONDUTOR), None), Depois::Perdido, "ele acabou no meio");
    }

    /// Um programa de verdade: pausado ele não anda, e solto continua de onde estava.
    #[test]
    fn o_jeito_leve_pausa_e_solta() {
        use std::os::windows::io::AsRawHandle;
        let mut f = Command::new(r"C:\Windows\System32\ping.exe").args(["-n", "60", "127.0.0.1"]).creation_flags(0x0800_0000).stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap();
        let (pid, nasceu) = (f.id(), unsafe { ponte::nasceu(f.as_raw_handle()) });
        let jogo = Active { target: "leve".into(), name: "leve".into(), steam_id: 0, xbox_id: None, processes: vec![crate::session_store::Identity { pid, created: nasceu, exe: r"C:\Windows\System32\ping.exe".into() }], checkpoint: 0 };
        // Pausado de verdade: outro pedido de pausa soma um, e o contador de uma tarefa solta é zero.
        let paradas = || unsafe {
            use windows::Win32::System::Diagnostics::ToolHelp::*;
            let foto = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
            let mut t = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
            let (mut v, mut ok) = (Vec::new(), Thread32First(foto, &mut t).is_ok());
            while ok {
                if t.th32OwnerProcessID == pid {
                    let h = OpenThread(THREAD_SUSPEND_RESUME, false, t.th32ThreadID).unwrap();
                    v.push(SuspendThread(h));
                    ResumeThread(h);
                    let _ = CloseHandle(h);
                }
                ok = Thread32Next(foto, &mut t).is_ok();
            }
            let _ = CloseHandle(foto);
            v
        };
        std::thread::sleep(Duration::from_millis(300));
        assert!(paradas().iter().all(|n| *n == 0));
        assert!(mandar(&jogo, true) && paradas().iter().all(|n| *n == 1));
        assert!(mandar(&jogo, false) && paradas().iter().all(|n| *n == 0) && f.try_wait().unwrap().is_none());
        let _ = f.kill();
        let _ = f.wait();
        assert!(mandar(&jogo, true), "o que já acabou não atrapalha");
    }

    #[test]
    fn o_que_o_condutor_diz() {
        let d = "OK jogo=17480 gravou=2661 arquivo=9000 total=5.72\n";
        assert_eq!((valor(d, "jogo"), valor(d, "total"), valor(d, "nada")), (17480, 5, 0));
        assert_ne!(arquivo("C:\\A\\a.exe"), arquivo("C:\\B\\a.exe"));
        assert_eq!(arquivo("C:\\A\\a.exe"), arquivo("c:\\a\\A.exe"));
    }
}

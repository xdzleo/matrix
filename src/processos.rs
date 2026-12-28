//! O gerenciador de tarefas do celular: os processos do PC e encerrar o que travou.
//!
//! COMO O DO WINDOWS, AGRUPADO POR PROGRAMA: quarenta `chrome.exe` são uma linha "Google
//! Chrome" com a soma de CPU e memória, e encerrar a linha encerra todos. "Aplicativos" são
//! os que têm janela na barra de tarefas (o título vem dela); o resto é "Em segundo plano".
//! O nome amigável vem da descrição do executável (`FileDescription`), guardada por caminho.
//!
//! CPU EM PORCENTAGEM DO PC INTEIRO: o tempo de CPU de cada processo entre duas leituras,
//! dividido pelo tempo de relógio vezes os núcleos. A primeira leitura não tem com o que
//! comparar e sai zerada; o celular lê de novo a cada 2 s.
//!
//! ENCERRAR TEM GUARDA: o processo é conferido pelo nome e pela hora em que nasceu (o PID pode
//! ter sido reaproveitado desde a leitura), e os que derrubam o Windows, os anti-cheat e o próprio
//! Tungsten ficam de fora — o servidor recusa mesmo que alguém peça direto.
//!
//! QUEM LÊ é `processos_nt`: todos numa pergunta só, sem abrir cada um.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;
use crate::processos_nt::{abrir, tempo, Leitor, Proc, Quem};
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, FILETIME, HWND, LPARAM};
use windows::Win32::System::Threading::*;

/// Processos que derrubam o Windows, a sessão ou o próprio Tungsten se encerrados.
const PROTEGIDOS: &[&str] = &[
    "system", "registry", "idle", "secure system", "memory compression", "smss.exe", "csrss.exe",
    "wininit.exe", "winlogon.exe", "services.exe", "lsass.exe", "lsaiso.exe", "svchost.exe",
    "fontdrvhost.exe", "dwm.exe", "sihost.exe", "ctfmon.exe", "msmpeng.exe", "audiodg.exe",
    "vitrine.exe", "vitrine_shell.exe", "vitrine_sensor.exe", "ui_bridge.exe", "steam_achievements.exe",
    "torrent_host.exe", "xodus-service.exe", "matrix_celular.exe", "matrix_retomar_host.exe", "matrix_bloqueio.exe",
];

pub fn protegido(nome: &str) -> bool {
    let n = nome.to_ascii_lowercase();
    PROTEGIDOS.contains(&n.as_str())
}

/// Os guardas dos jogos: encerrar um deles derruba o jogo, e pode valer como trapaça.
const ANTI_CHEAT: &[&str] = &[
    "easyanticheat", "eaanticheat", "start_protected_game", "battleye", "beservice", "bedaisy", "vgc.exe", "vgtray", "vgk", "faceit",
    "gameguard", "gamemon", "xigncode", "x3.xem", "sguard", "ace-", "punkbuster", "pnkbstr", "esea", "equ8", "nprotect",
    "mhyprot", "hoyokprotect", "wellbia", "uncheater",
];
pub fn anti_cheat(nome: &str) -> bool {
    let n = nome.to_ascii_lowercase();
    ANTI_CHEAT.iter().any(|a| n.starts_with(a)) || n.contains("anticheat") || n.contains("anti-cheat")
}

fn na_pasta(caminho: &str, pasta: &str) -> bool {
    !pasta.is_empty() && caminho.to_lowercase().starts_with(pasta)
}

/// Mora na pasta deste programa: é dele, com qualquer nome.
pub fn da_casa(caminho: &str) -> bool {
    static PASTA: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    na_pasta(caminho, PASTA.get_or_init(|| std::env::current_exe().ok().and_then(|e| Some(format!("{}\\", e.parent()?.display()).to_lowercase())).unwrap_or_default()))
}

/// Mora na pasta do Windows.
pub fn do_windows(caminho: &str) -> bool {
    static PASTA: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    na_pasta(caminho, PASTA.get_or_init(|| std::env::var("SystemRoot").map(|r| format!("{r}\\").to_lowercase()).unwrap_or_default()))
}

/// Este processo não se encerra: derruba o Windows, um jogo ou o próprio Matrix. Na sessão 0 só há serviços:
/// os do Windows entram, os de outros programas não.
pub fn intocavel(p: &Proc) -> bool {
    protegido(&p.nome) || anti_cheat(&p.nome) || anti_cheat(&p.caminho) || da_casa(&p.caminho) || p.sessao == 0 && (p.caminho.is_empty() || do_windows(&p.caminho))
}

/// O Windows para com tela azul se este processo aberto acabar?
unsafe fn critico(h: windows::Win32::Foundation::HANDLE) -> bool {
    let mut sim = BOOL(0);
    // Sem resposta, vale o pior.
    IsProcessCritical(h, &mut sim).is_err() || sim.as_bool()
}

static DESCRICOES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// A descrição do executável ("Google Chrome"), guardada por caminho.
fn descricao(caminho: &str) -> String {
    if caminho.is_empty() { return String::new(); }
    if let Some(d) = DESCRICOES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(caminho).cloned()) {
        return d;
    }
    let d = unsafe { ler_descricao(caminho) }.unwrap_or_default();
    DESCRICOES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(caminho.to_string(), d.clone());
    d
}

unsafe fn ler_descricao(caminho: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let arquivo = HSTRING::from(caminho);
    let tamanho = GetFileVersionInfoSizeW(&arquivo, None);
    if tamanho == 0 || tamanho > 4 * 1024 * 1024 { return None; }
    let mut buf = vec![0u8; tamanho as usize];
    GetFileVersionInfoW(&arquivo, 0, tamanho, buf.as_mut_ptr().cast()).ok()?;
    let mut ptr = std::ptr::null_mut();
    let mut len = 0u32;
    let traducao = if VerQueryValueW(buf.as_ptr().cast(), &HSTRING::from("\\VarFileInfo\\Translation"), &mut ptr, &mut len).as_bool() && len >= 4 {
        let p = ptr as *const u16;
        format!("{:04x}{:04x}", *p, *p.add(1))
    } else {
        "040904b0".to_string()
    };
    for t in [traducao.as_str(), "040904b0", "041604b0", "040904e4"] {
        let chave = HSTRING::from(format!("\\StringFileInfo\\{t}\\FileDescription"));
        if VerQueryValueW(buf.as_ptr().cast(), &chave, &mut ptr, &mut len).as_bool() && len > 1 {
            let s = std::slice::from_raw_parts(ptr as *const u16, len as usize);
            let fim = s.iter().position(|c| *c == 0).unwrap_or(s.len());
            let texto = String::from_utf16_lossy(&s[..fim]).trim().to_string();
            if !texto.is_empty() { return Some(texto); }
        }
    }
    None
}

/// O executável e o nome amigável de um processo ("chrome.exe", "Google Chrome").
pub fn nome_do_pid(pid: u32) -> Option<(String, String)> {
    let caminho = unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        String::from_utf16_lossy(&buf[..n as usize])
    };
    let exe = caminho.rsplit('\\').next()?.to_string();
    let nome = descricao(&caminho);
    let nome = if nome.is_empty() { exe.trim_end_matches(".exe").to_string() } else { nome };
    Some((exe, nome))
}

/// Os PIDs com janela na barra de tarefas, com o título da janela.
fn janelas() -> HashMap<u32, String> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn cada(h: HWND, l: LPARAM) -> BOOL {
        let mapa = &mut *(l.0 as *mut HashMap<u32, String>);
        let estilo = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let dono = GetWindow(h, GW_OWNER).unwrap_or_default();
        if IsWindowVisible(h).as_bool() && dono.0.is_null() && estilo & WS_EX_TOOLWINDOW.0 == 0 {
            let n = GetWindowTextLengthW(h);
            if n > 0 {
                let mut buf = vec![0u16; n as usize + 1];
                let lido = GetWindowTextW(h, &mut buf);
                let mut pid = 0u32;
                GetWindowThreadProcessId(h, Some(&mut pid));
                let titulo = String::from_utf16_lossy(&buf[..lido.max(0) as usize]);
                if pid != 0 && !titulo.trim().is_empty() { mapa.entry(pid).or_insert(titulo); }
            }
        }
        BOOL(1)
    }
    let mut mapa: HashMap<u32, String> = HashMap::new();
    unsafe { let _ = EnumWindows(Some(cada), LPARAM(&mut mapa as *mut _ as isize)); }
    mapa
}

pub fn sistema() -> Option<(u64, u64)> {
    let (mut i, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)).ok()?; }
    // (ocioso, total): o tempo de núcleo já inclui o ocioso.
    Some((tempo(i), tempo(k) + tempo(u)))
}

pub fn memoria_total() -> (u64, u64) {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { if GlobalMemoryStatusEx(&mut m).is_err() { return (0, 0); } }
    (m.ullTotalPhys - m.ullAvailPhys, m.ullTotalPhys)
}

/// Um programa da lista: todos os processos com o mesmo executável juntos.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Programa {
    /// O nome amigável ("Google Chrome"), ou o executável sem o ".exe".
    pub nome: String,
    pub exe: String,
    /// O caminho do executável (o ícone sai dele); vazio quando o Windows não deixa ler.
    pub caminho: String,
    /// O título da janela, quando é um aplicativo.
    pub titulo: String,
    pub pids: Vec<u32>,
    /// Os mesmos, com a hora em que cada um nasceu: é por aqui que se age sobre eles.
    pub quem: Vec<Quem>,
    /// O que é só dele na RAM: somando os processos, o que eles dividem não conta duas vezes.
    pub memoria: u64,
    /// Porcentagem do PC inteiro.
    pub cpu: f32,
    /// Bytes por segundo.
    pub disco: u64,
    /// Tem janela na barra de tarefas.
    pub app: bool,
    /// Do Windows ou do Tungsten: não se encerra daqui.
    pub protegido: bool,
}

/// O PC agora: os programas (aplicativos primeiro, o mais pesado no alto), a CPU e a memória.
#[derive(Clone, Debug, Default)]
pub struct Resumo {
    pub programas: Vec<Programa>,
    pub cpu: f32,
    pub memoria_usada: u64,
    pub memoria_total: u64,
    /// Quantos processos ao todo.
    pub quantos: usize,
}

/// Uma leitura e a anterior: o uso é a diferença entre elas. Cada tela tem o seu, para a de uma não encurtar o
/// intervalo da outra.
pub struct Medidor {
    leitor: Leitor,
    antes: HashMap<Quem, (u64, u64)>,
    sistema: Option<(u64, u64)>,
    quando: Option<Instant>,
}

/// O do celular e da página da dashboard, que não mostram o disco.
static COMUM: Mutex<Option<Medidor>> = Mutex::new(None);

impl Medidor {
    pub fn novo(leitor: Leitor) -> Medidor {
        Medidor { leitor, antes: HashMap::new(), sistema: None, quando: None }
    }

    /// Lê e agrupa, com o mais pesado no alto. `janelas`: o título da janela de cada processo que tem uma.
    pub fn ler(&mut self, janelas: &HashMap<u32, String>) -> (Resumo, Vec<Proc>) {
        let procs = self.leitor.ler();
        let agora = Instant::now();
        let sis = sistema();
        let nucleos = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        let dt = self.quando.map_or(0.0, |q| agora.duration_since(q).as_secs_f64());
        let cpu_total = match (self.sistema, sis) {
            (Some((i0, t0)), Some((i1, t1))) if t1 > t0 => (1.0 - (i1 - i0) as f64 / (t1 - t0) as f64) * 100.0,
            _ => 0.0,
        };
        #[derive(Default)]
        struct Grupo { p: Programa, cpu: f64, disco: f64 }
        let mut grupos: HashMap<String, Grupo> = HashMap::new();
        let eu = std::process::id();
        for p in &procs {
            let g = grupos.entry(p.nome.to_ascii_lowercase()).or_insert_with(|| Grupo { p: Programa { exe: p.nome.to_string(), ..Default::default() }, ..Default::default() });
            if g.p.nome.is_empty() { g.p.nome = descricao(&p.caminho); }
            if g.p.caminho.is_empty() { g.p.caminho = p.caminho.to_string(); }
            if let Some(t) = janelas.get(&p.quem.pid) {
                g.p.app = true;
                if g.p.titulo.is_empty() { g.p.titulo = t.clone(); }
            }
            g.p.pids.push(p.quem.pid);
            g.p.quem.push(p.quem);
            g.p.memoria += p.memoria;
            g.p.protegido |= p.quem.pid == eu || intocavel(p);
            // Quem nasceu entre as duas leituras não tem com o que comparar.
            if let Some((cpu, disco)) = self.antes.get(&p.quem).filter(|_| dt > 0.2) {
                // Tempo de CPU em unidades de 100 ns; o relógio, em segundos.
                g.cpu += p.cpu.saturating_sub(*cpu) as f64 / 1e7 / (dt * nucleos) * 100.0;
                g.disco += p.disco.saturating_sub(*disco) as f64 / dt;
            }
        }
        let decimo = |v: f64| ((v.clamp(0.0, 100.0) * 10.0).round() / 10.0) as f32;
        let mut programas: Vec<Programa> = grupos.into_values().map(|g| {
            let nome = if g.p.nome.is_empty() { g.p.exe.trim_end_matches(".exe").to_string() } else { g.p.nome.clone() };
            Programa { nome, cpu: decimo(g.cpu), disco: g.disco as u64, ..g.p }
        }).collect();
        programas.sort_by(|a, b| b.app.cmp(&a.app).then(b.cpu.total_cmp(&a.cpu)).then(b.memoria.cmp(&a.memoria)));
        self.antes = procs.iter().map(|p| (p.quem, (p.cpu, p.disco))).collect();
        (self.sistema, self.quando) = (sis, Some(agora));
        let (memoria_usada, memoria_total) = memoria_total();
        (Resumo { programas, cpu: decimo(cpu_total), memoria_usada, memoria_total, quantos: procs.len() }, procs)
    }
}

/// A lista agrupada, a mais pesada primeiro, com CPU e memória do PC inteiro.
pub fn resumo() -> Resumo {
    let janelas = janelas();
    COMUM.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| Medidor::novo(Leitor::simples())).ler(&janelas).0
}

/// A lista para o celular (JSON): a mesma de `resumo`.
pub fn listar() -> serde_json::Value {
    let r = resumo();
    let processos: Vec<serde_json::Value> = r.programas.iter().map(|g| serde_json::json!({
        "nome": g.nome, "exe": g.exe, "titulo": g.titulo, "pids": g.pids, "quantos": g.pids.len(),
        "memoria": g.memoria, "cpu": g.cpu, "app": g.app, "protegido": g.protegido,
    })).collect();
    serde_json::json!({
        "processos": processos, "cpu": r.cpu,
        "memoria_usada": r.memoria_usada, "memoria_total": r.memoria_total, "quantos": r.quantos,
    })
}

/// Encerra os processos `pids` que ainda se chamam `exe`. Devolve (encerrados, falhas).
pub fn encerrar(exe: &str, pids: &[u32]) -> Result<(usize, usize), String> {
    if protegido(exe) {
        return Err(format!("{exe} é do Windows ou do Matrix e não pode ser encerrado daqui"));
    }
    let agora = Leitor::simples().ler();
    // O que a pessoa viu na lista: o mesmo PID com outra hora de nascer já é outro processo.
    let vistos: HashMap<u32, Quem> = COMUM.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|m| m.antes.keys().map(|q| (q.pid, *q)).collect()).unwrap_or_default();
    let alvos: Vec<&Proc> = agora.iter()
        .filter(|p| pids.contains(&p.quem.pid) && p.nome.eq_ignore_ascii_case(exe))
        .filter(|p| vistos.get(&p.quem.pid).is_none_or(|q| *q == p.quem))
        .collect();
    let (feitos, falhas) = matar(&alvos);
    if feitos == 0 && falhas == 0 {
        return Err(format!("{exe} já não está aberto"));
    }
    Ok((feitos, falhas))
}

/// Encerra estes, e só estes: cada um é conferido de novo pela hora de nascer, com ele já aberto.
fn matar(alvos: &[&Proc]) -> (usize, usize) {
    let eu = std::process::id();
    let (mut feitos, mut falhas) = (0, 0);
    for p in alvos.iter().filter(|p| p.quem.pid != eu) {
        let ok = !intocavel(p) && abrir(p.quem, PROCESS_TERMINATE).is_some_and(|a| unsafe { !critico(a.0) && TerminateProcess(a.0, 1).is_ok() });
        if ok { feitos += 1 } else { falhas += 1 }
    }
    (feitos, falhas)
}

/// O mesmo, pelos que a pessoa viu na tela. Quem já saiu não conta como falha.
pub fn encerrar_vistos(vistos: &[Quem]) -> (usize, usize) {
    let agora = Leitor::simples().ler();
    matar(&agora.iter().filter(|p| vistos.contains(&p.quem)).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_windows_e_o_tungsten_ficam_de_fora() {
        for n in ["csrss.exe", "LSASS.EXE", "svchost.exe", "dwm.exe", "vitrine.exe", "System"] {
            assert!(protegido(n), "{n}");
            assert!(encerrar(n, &[4]).is_err(), "{n}");
        }
        for n in ["chrome.exe", "explorer.exe", "Steam.exe", "notepad.exe"] {
            assert!(!protegido(n), "{n}");
        }
    }

    #[test]
    fn anti_cheat_servico_do_windows_e_os_auxiliares_ficam_de_fora() {
        let p = |nome: &str, caminho: &str, sessao| Proc { quem: Quem { pid: 9, criado: 1 }, pai: 0, sessao, nome: nome.into(), caminho: caminho.into(), memoria: 0, cpu: 0, disco: 0 };
        let win = std::env::var("SystemRoot").unwrap();
        let casa = std::env::current_exe().unwrap().parent().unwrap().join("qualquer.exe");
        assert!(intocavel(&p("EasyAntiCheat_EOS.exe", r"C:\x\EasyAntiCheat_EOS.exe", 1)));
        assert!(intocavel(&p("BEService.exe", r"C:\x\BEService.exe", 0)) && intocavel(&p("vgc.exe", "", 0)));
        assert!(intocavel(&p("spoolsv.exe", &format!(r"{win}\System32\spoolsv.exe"), 0)), "um serviço do Windows");
        assert!(intocavel(&p("sem-caminho.exe", "", 0)), "o Windows nem deixa olhar");
        assert!(intocavel(&p("qualquer.exe", casa.to_str().unwrap(), 1)), "os auxiliares, com qualquer nome");
        assert!(!intocavel(&p("notepad.exe", &format!(r"{win}\System32\notepad.exe"), 1)));
        assert!(!intocavel(&p("chrome.exe", r"C:\Program Files\Google\chrome.exe", 1)) && !intocavel(&p("acendedor.exe", r"C:\x\acendedor.exe", 1)));
    }

    /// Um processo de mentira, fora da pasta deste: com a hora de nascer errada nada acontece; com a certa, acaba.
    #[test]
    fn encerrar_confere_a_hora_de_nascer() {
        let f = crate::processo_de_mentira::Filho::novo("encerrar", "dorme");
        let quem = f.quem();
        assert_eq!(encerrar_vistos(&[Quem { criado: quem.criado + 1, ..quem }]), (0, 0));
        assert!(f.vivo());
        assert_eq!(encerrar_vistos(&[quem]), (1, 0));
        assert!(f.morreu_em(5000));
        assert_eq!(encerrar_vistos(&[quem]), (0, 0), "já saiu");
    }

    /// Com as janelas e o agrupamento.
    #[test]
    #[ignore = "mede uma leitura inteira"]
    fn mede_a_leitura() {
        for (nome, l) in [("completa", Leitor::default()), ("simples", Leitor::simples())] {
            let mut m = Medidor::novo(l);
            m.ler(&janelas());
            let mut v: Vec<f64> = (0..100).map(|_| { std::thread::sleep(std::time::Duration::from_millis(20)); let t = Instant::now(); m.ler(&janelas()); t.elapsed().as_secs_f64() * 1e3 }).collect();
            v.sort_by(f64::total_cmp);
            println!("{nome}: mediana {:.2} ms, pior {:.2}", v[50], v[99]);
        }
    }

    #[test]
    fn encerrar_confere_o_nome_do_pid() {
        // O PID deste teste não se chama notepad.exe: nada é encerrado.
        assert!(encerrar("notepad.exe", &[std::process::id()]).is_err());
    }

    #[test]
    #[ignore = "lê os processos deste PC"]
    fn lista_os_processos_deste_pc() {
        let _ = listar();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let v = listar();
        let p = v["processos"].as_array().unwrap();
        println!("{} grupos, {} processos, CPU {}%, memória {}/{} MB", p.len(), v["quantos"], v["cpu"],
            v["memoria_usada"].as_u64().unwrap() / 1_000_000, v["memoria_total"].as_u64().unwrap() / 1_000_000);
        for g in p.iter().take(12) { println!("  {} | {} | {} x{} | {:.1}% | {} MB | app={} prot={}", g["nome"], g["titulo"], g["exe"], g["quantos"], g["cpu"].as_f64().unwrap(), g["memoria"].as_u64().unwrap() / 1_000_000, g["app"], g["protegido"]); }
        assert!(p.len() > 10);
        assert!(p.iter().any(|g| g["exe"].as_str().is_some_and(|e| e.eq_ignore_ascii_case("explorer.exe"))));
    }
}

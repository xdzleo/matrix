//! O MODO JOGO: com um jogo aberto, os programas da pessoa que ficam gastando processador sem ninguém olhar
//! passam ao modo econômico do Windows (EcoQoS) e, quando o jogo fecha, voltam a ser exatamente o que eram.
//! Desligado de fábrica.
//!
//! O QUE MUDA NO PROGRAMA é uma marca só ("pode rodar devagar"). Nada é suspenso, fechado, preso a núcleos, nem
//! tem a prioridade mexida: medido, baixar também a prioridade ajuda um pouco mais com o processador lotado, mas
//! todo programa aberto por um de prioridade baixa nasce com ela, e aí não haveria como devolver tudo como estava.
//!
//! QUANDO AJUDA: medido com carga de mentira, só com o processador lotado. Folgado, não muda nada.
//!
//! QUEM ENTRA é o que sobra de uma peneira que, na dúvida, deixa quieto (`escolher`): não entra o jogo, o que está
//! na frente ou à vista em outra tela, quem toca ou grava som, quem lê ou grava muito no disco, o que é do Windows
//! e uma lista de programas que não podem atrasar (`FORA`).
//!
//! A VOLTA NÃO DEPENDE DE NINGUÉM. Antes de mexer, o estado de cada um vai para um arquivo. Se o Matrix cair no meio,
//! a próxima abertura lê o arquivo e devolve, conferindo o PID e a hora em que o processo nasceu. Quem mudou a
//! própria marca nesse tempo fica com a que escolheu.
use crate::processos_nt::{abrir, Leitor, Proc, Quem};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const VELOCIDADE: u32 = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
/// De quanto em quanto se lê, e a partir de quanto é gastar: 2% de um núcleo, em duas leituras seguidas.
const CADA: Duration = Duration::from_secs(5);
const GASTA: f64 = 0.02;
/// Bytes por segundo: um download, uma cópia, uma instalação.
const TRABALHA: f64 = 512. * 1024.;

/// O começo do nome de quem nunca entra, mesmo parado no fundo.
const FORA: &[&str] = &[
    // Launchers e lojas.
    "steam", "epic", "eossdk", "eadesktop", "eabackground", "ealauncher", "origin", "ubisoft", "upc", "uplay", "galaxy", "gog", "battle.net", "agent",
    "riot", "rockstar", "launcher", "xbox", "gaming", "gamebar", "playnite", "heroic", "legendary", "itch", "amazon games", "bethesda", "minecraft",
    // Voz, chamada e mensagem com chamada.
    "discord", "teams", "ms-teams", "zoom", "skype", "slack", "whatsapp", "telegram", "signal", "session", "teamspeak", "ts3", "mumble", "ventrilo",
    "guilded", "webex", "facetime", "element", "viber", "line",
    // Sobreposições, medidores e a placa de vídeo.
    "rtss", "msiafterburner", "nvidia", "nvcontainer", "nvsp", "nvoa", "nvcpl", "geforce", "radeon", "amdr", "amdo", "amdn", "cncmd", "igcc", "intel", "overwolf", "medal", "capframex", "presentmon", "lossless",
    "hwinfo", "fpsm", "reshade", "special", "skif", "wallpaper",
    // Gravação, transmissão e acesso remoto.
    "obs", "streamlabs", "xsplit", "twitch", "parsec", "sunshine", "moonlight", "apollo", "lowlat", "rustdesk", "anydesk", "teamviewer", "vnc", "vncv", "tvnserver", "winvnc", "action",
    "bandicam", "ffmpeg", "nvstream", "virtualdesktop", "oculus", "vrserver", "vrmonitor", "vrcompositor", "vrdashboard", "alvr",
    // Som.
    "voicemeeter", "vban", "equalizerapo", "peace", "sonar", "nahimic", "dolby", "dts", "realtek", "rtkau", "rtkng", "ravcpl", "spotify", "music", "foobar", "aimp", "vlc", "mpv",
    // Controles, periféricos, luzes e ventoinhas.
    "ds4windows", "dsx", "dualsense", "joytokey", "rewasd", "antimicro", "xpadder", "8bitdo", "vigem", "hidhide", "betterjoy", "razer", "rzs", "rzc", "synapse",
    "lghub", "logi", "lcore", "corsair", "icue", "steelseries", "hyperx", "ngenuity", "armoury", "asus", "aura", "rog", "roglive", "msicenter", "msi.", "dragon", "gigabyte", "rgbs", "rgbf",
    "openrgb", "signalrgb", "nzxt", "cam", "lian", "l-connect", "aqua", "fancontrol", "fanctrl", "argus", "wooting", "roccat", "elgato", "streamdeck", "touch", "wacom", "tablet",
    "autohotkey", "xmouse", "powertoys", "smooth",
    // Quem o dono pôs para cuidar do próprio PC enquanto joga.
    "timerres", "settimerres", "islc", "intelligent standby", "processlasso", "processgovernor", "bitsum", "throttlestop", "cpumetrics", "tabtip",
    // Antivírus e rede.
    "msmpeng", "avast", "avg", "avp", "kasper", "bdagent", "bdserv", "bdredline", "bitdefender", "mbam", "malwarebytes", "norton", "mcafee", "ekrn", "egui", "eset", "sophos",
    "tailscale", "zerotier", "wireguard", "openvpn", "nordvpn", "protonvpn", "expressvpn", "mullvad", "radmin", "hamachi", "cloudflare", "warp",
    // Compilações e o que roda programas: não dá para saber se é trabalho.
    "cargo", "rustc", "rust-analyzer", "cl", "link", "lld", "clang", "gcc", "g++", "cc1", "ld", "msbuild", "ninja", "cmake", "make", "devenv", "vctip", "dotnet",
    "node", "bun", "deno", "npm", "java", "gradle", "kotlin", "python", "go", "tsc", "esbuild", "docker", "vmmem", "wsl", "vmware", "virtualbox", "qemu",
    "git", "bash", "sh", "powershell", "pwsh", "cmd", "conhost", "windowsterminal", "openconsole", "ssh", "code", "cursor", "codex", "claude", "t3 code", "blender",
    "handbrake", "resolve", "premiere", "afterfx", "adobe media", "unity", "unreal", "ue4", "ue5",
    // Downloads, instalações e cópias.
    "qbittorrent", "utorrent", "bittorrent", "transmission", "deluge", "aria2", "idman", "jdownloader", "fdm", "hydra", "wget", "curl", "setup", "install",
    "unins", "msiexec", "winget", "7z", "winrar", "unrar", "rar", "7zfm", "7zg", "robocopy", "teracopy", "fastcopy", "onedrive", "dropbox", "googledrive", "megasync",
    "update",
];

fn de_fora(nome: &str) -> bool {
    let n = nome.to_lowercase();
    let n = n.strip_suffix(".exe").unwrap_or(&n);
    // Os curtos só valem inteiros: "go" não pode levar junto o "gomplayer".
    FORA.iter().any(|f| if f.len() <= 3 { n == *f || n.strip_prefix(f).is_some_and(|r| r.starts_with(|c: char| !c.is_alphabetic())) } else { n.starts_with(f) })
        || ["launcher", "overlay", "anticheat", "driver", "service", "setup", "install", "update"].iter().any(|p| n.contains(p))
}

/* ---------------- a marca, e o caderno do que foi mexido ---------------- */

/// A marca de economia de um processo: o que ele decidiu por conta própria, e o quê.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Marca {
    decide: u32,
    valor: u32,
}

const TAMANHO: u32 = std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32;

unsafe fn ler_marca(h: HANDLE) -> Option<Marca> {
    let mut e = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ..Default::default() };
    GetProcessInformation(h, ProcessPowerThrottling, &mut e as *mut _ as *mut _, TAMANHO).ok()?;
    Some(Marca { decide: e.ControlMask, valor: e.StateMask })
}

unsafe fn por_marca(h: HANDLE, m: Marca) -> bool {
    let e = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: m.decide, StateMask: m.valor };
    SetProcessInformation(h, ProcessPowerThrottling, &e as *const _ as *const _, TAMANHO).is_ok()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Mexido {
    pid: u32,
    criado: u64,
    nome: String,
    antes: Marca,
    depois: Marca,
}

impl Mexido {
    fn quem(&self) -> Quem {
        Quem { pid: self.pid, criado: self.criado }
    }
    /// `false`: ele está vivo e o Windows não deixou; fica para a próxima.
    fn devolver(&self) -> bool {
        let Some(a) = abrir(self.quem(), PROCESS_SET_INFORMATION) else {
            return abrir(self.quem(), PROCESS_QUERY_LIMITED_INFORMATION).is_none();
        };
        unsafe {
            match ler_marca(a.0) {
                Some(m) if m == self.depois => por_marca(a.0, self.antes),
                // Ele mesmo mudou: a escolha é dele.
                Some(_) => true,
                None => false,
            }
        }
    }
}

struct Caderno {
    arquivo: PathBuf,
    mexidos: Vec<Mexido>,
}

impl Caderno {
    fn abrir(arquivo: PathBuf) -> Caderno {
        let mexidos = std::fs::read(&arquivo).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Caderno { arquivo, mexidos }
    }

    fn gravar(&self) -> bool {
        if self.mexidos.is_empty() {
            return match std::fs::remove_file(&self.arquivo) {
                Ok(()) => true,
                Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            };
        }
        serde_json::to_vec(&self.mexidos).is_ok_and(|b| crate::update_store::atomic(&self.arquivo, &b).is_ok())
    }

    /// Põe estes no modo econômico. Quem já decidiu a própria marca, ou não a deixa ler, fica como está. O arquivo
    /// vem antes: sem ele no disco, ninguém é mexido.
    fn economizar(&mut self, quais: &[(Quem, String)]) {
        let havia = self.mexidos.len();
        let mut abertos = Vec::new();
        for (q, nome) in quais.iter().filter(|(q, _)| !self.mexidos.iter().any(|m| m.quem() == *q)).collect::<Vec<_>>() {
            let Some(a) = abrir(*q, PROCESS_SET_INFORMATION) else { continue };
            let Some(antes) = (unsafe { ler_marca(a.0) }) else { continue };
            if antes.decide & VELOCIDADE != 0 {
                continue;
            }
            let depois = Marca { decide: antes.decide | VELOCIDADE, valor: antes.valor | VELOCIDADE };
            self.mexidos.push(Mexido { pid: q.pid, criado: q.criado, nome: nome.clone(), antes, depois });
            abertos.push((a, antes, depois));
        }
        if abertos.is_empty() {
            return;
        }
        if !self.gravar() {
            self.mexidos.truncate(havia);
            return;
        }
        for (a, antes, depois) in abertos {
            unsafe {
                if ler_marca(a.0) == Some(antes) {
                    por_marca(a.0, depois);
                }
            }
        }
    }

    /// Devolve os escolhidos e os tira do caderno.
    fn devolver(&mut self, quais: impl Fn(&Mexido) -> bool) {
        let havia = self.mexidos.len();
        self.mexidos.retain(|m| !(quais(m) && m.devolver()));
        if self.mexidos.len() != havia {
            self.gravar();
        }
    }
}

fn arquivo() -> PathBuf {
    crate::session_store::directory().join("modo-jogo.json")
}

/* ---------------- quem entra ---------------- */

/// O jogo aberto.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Jogo {
    pub pid: u32,
    pub janela: usize,
    /// Onde os jogos moram.
    pub pastas: Vec<String>,
}

struct Cena<'a> {
    procs: &'a [Proc],
    eu: Quem,
    jogo: &'a Jogo,
    frente: u32,
    /// Quem toca ou grava som agora.
    som: &'a HashSet<u32>,
    /// Quem tem janela à vista fora da tela do jogo.
    a_vista: &'a HashSet<u32>,
    /// Bytes por segundo no disco.
    disco: &'a HashMap<Quem, f64>,
}

/// Os que podem ir para o modo econômico, gastando ou não.
fn escolher(c: &Cena) -> Vec<Quem> {
    let por_pid: HashMap<u32, &Proc> = c.procs.iter().map(|p| (p.quem.pid, p)).collect();
    let sessao = por_pid.get(&c.eu.pid).map(|p| p.sessao);
    let pastas: Vec<String> = c.jogo.pastas.iter().map(|p| format!("{}\\", p.trim_end_matches('\\').to_lowercase())).collect();
    // Um motivo para ficar de fora vale para o programa inteiro e para o que ele abriu.
    let motivo = |p: &Proc| {
        let caminho = p.caminho.to_lowercase();
        p.quem.pid == c.jogo.pid
            || p.quem.pid == c.frente
            || c.som.contains(&p.quem.pid)
            || c.a_vista.contains(&p.quem.pid)
            || c.disco.get(&p.quem).is_some_and(|d| *d >= TRABALHA)
            || de_fora(&p.nome)
            || crate::processos::anti_cheat(&p.nome)
            || pastas.iter().any(|d| caminho.starts_with(d.as_str()))
    };
    let fora: HashSet<Quem> = c.procs.iter().filter(|p| motivo(p)).map(|p| p.quem).collect();
    let nomes: HashSet<String> = c.procs.iter().filter(|p| fora.contains(&p.quem)).map(|p| p.nome.to_lowercase()).collect();
    let do_windows = |p: &Proc| crate::processos::do_windows(&p.caminho);
    let abertos_por_um_de_fora = |p: &Proc| {
        let mut filho = p;
        for _ in 0..32 {
            // Um pai mais novo que o filho é outro processo no mesmo PID. E o Explorer abre tudo: o motivo dele não
            // passa para ninguém.
            let Some(pai) = por_pid.get(&filho.pai).filter(|a| a.quem.criado <= filho.quem.criado && a.quem != filho.quem) else { return false };
            if fora.contains(&pai.quem) && !do_windows(pai) {
                return true;
            }
            filho = pai;
        }
        true
    };
    c.procs
        .iter()
        .filter(|p| Some(p.sessao) == sessao && p.sessao != 0 && !p.caminho.is_empty() && p.quem.pid != c.eu.pid)
        .filter(|p| !do_windows(p) && !crate::processos::intocavel(p))
        .filter(|p| !nomes.contains(&p.nome.to_lowercase()) && !abertos_por_um_de_fora(p))
        .map(|p| p.quem)
        .collect()
}

/// Quem toca ou grava som agora, em qualquer saída ou microfone. `None`: não deu para saber.
unsafe fn com_som() -> Option<HashSet<u32>> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
    let aparelhos = e.EnumAudioEndpoints(eAll, DEVICE_STATE_ACTIVE).ok()?;
    let mut v = HashSet::new();
    for i in 0..aparelhos.GetCount().ok()? {
        // Um aparelho que saiu no meio não toca mais nada.
        let Ok(m) = aparelhos.Item(i).and_then(|a| a.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)) else { continue };
        let sessoes = m.GetSessionEnumerator().ok()?;
        for s in 0..sessoes.GetCount().ok()? {
            let Ok(s) = sessoes.GetSession(s) else { continue };
            if s.GetState() == Ok(AudioSessionStateActive) {
                v.insert(s.cast::<IAudioSessionControl2>().ok()?.GetProcessId().ok()?);
            }
        }
    }
    Some(v)
}

/// Quem tem janela à vista em outra tela, ou em volta de um jogo que não cobre a dele.
unsafe fn com_janela_a_vista(jogo: HWND) -> HashSet<u32> {
    let tela = crate::monitors::of_window(jogo).0 as isize;
    let mut r = RECT::default();
    let cobre = GetWindowRect(jogo, &mut r).is_ok()
        && crate::monitors::rect_of_id(tela).is_some_and(|t| r.left <= t.left && r.top <= t.top && r.right >= t.right && r.bottom >= t.bottom);
    let mut v = HashSet::new();
    for (pid, janelas) in crate::alternar::janelas_por_processo() {
        let vista = |h: &(usize, String)| {
            let h = HWND(h.0 as *mut _);
            !IsIconic(h).as_bool() && (!cobre || crate::monitors::of_window(h).0 as isize != tela)
        };
        if janelas.iter().any(vista) {
            v.insert(pid);
        }
    }
    v
}

unsafe fn na_frente() -> u32 {
    let mut pid = 0;
    GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
    pid
}

/* ---------------- a volta ---------------- */

/// O que se mede de uma leitura para a outra.
#[derive(Default)]
struct Ritmo {
    antes: HashMap<Quem, (u64, u64)>,
    em: Option<Instant>,
    /// Os programas que já gastavam na leitura passada.
    gastavam: HashSet<String>,
}

impl Ritmo {
    /// O disco de cada processo, e os programas que gastam há duas leituras.
    fn anotar(&mut self, procs: &[Proc]) -> (HashMap<Quem, f64>, HashSet<String>) {
        let agora = Instant::now();
        let dt = self.em.replace(agora).map_or(0., |e| (agora - e).as_secs_f64());
        let (mut disco, mut cpu) = (HashMap::new(), HashMap::<String, f64>::new());
        for p in procs {
            if let Some((c, d)) = self.antes.get(&p.quem).filter(|_| dt > 0.1) {
                disco.insert(p.quem, p.disco.saturating_sub(*d) as f64 / dt);
                *cpu.entry(p.nome.to_lowercase()).or_default() += p.cpu.saturating_sub(*c) as f64 / 1e7 / dt;
            }
        }
        self.antes = procs.iter().map(|p| (p.quem, (p.cpu, p.disco))).collect();
        let gastam: HashSet<String> = cpu.into_iter().filter(|c| c.1 >= GASTA).map(|c| c.0).collect();
        let firmes = gastam.intersection(&self.gastavam).cloned().collect();
        self.gastavam = gastam;
        (disco, firmes)
    }
}

/// Uma leitura: devolve quem deixou de poder, e põe quem gasta à toa.
fn volta(c: &mut Caderno, l: &mut Leitor, r: &mut Ritmo, jogo: &Jogo) {
    let procs = l.ler();
    let (disco, gastam) = r.anotar(&procs);
    let Some(eu) = procs.iter().find(|p| p.quem.pid == std::process::id()).map(|p| p.quem) else { return };
    let (som, a_vista, frente) = unsafe { (com_som(), com_janela_a_vista(HWND(jogo.janela as *mut _)), na_frente()) };
    // Sem saber quem toca, ninguém entra e quem está volta.
    let podem: HashSet<Quem> = match &som {
        Some(som) => escolher(&Cena { procs: &procs, eu, jogo, frente, som, a_vista: &a_vista, disco: &disco }).into_iter().collect(),
        None => HashSet::new(),
    };
    c.devolver(|m| !podem.contains(&m.quem()));
    let novos: Vec<(Quem, String)> = procs.iter().filter(|p| podem.contains(&p.quem) && gastam.contains(&p.nome.to_lowercase())).map(|p| (p.quem, p.nome.to_string())).collect();
    c.economizar(&novos);
}

struct Servico {
    quer: Option<Jogo>,
    linha: Option<std::thread::JoinHandle<()>>,
}
static SERVICO: Mutex<Servico> = Mutex::new(Servico { quer: None, linha: None });
static MUDOU: Condvar = Condvar::new();
/// Um de cada vez no arquivo: a volta do que sobrou e o serviço.
static CADERNO: Mutex<()> = Mutex::new(());

/// O jogo aberto, ou `None` sem jogo ou com a opção desligada. Chamar à vontade: só age na mudança.
pub fn acertar(jogo: Option<Jogo>) {
    let mut s = SERVICO.lock().unwrap_or_else(|e| e.into_inner());
    if s.quer == jogo {
        return;
    }
    s.quer = jogo;
    MUDOU.notify_all();
    if s.quer.is_some() && s.linha.as_ref().is_none_or(|l| l.is_finished()) {
        s.linha = std::thread::Builder::new().name("matrix-modo-jogo".into()).spawn(servir).ok();
    }
}

fn servir() {
    crate::covers::init_com();
    crate::prioridade::abaixo_da_tela();
    let _um = CADERNO.lock().unwrap_or_else(|e| e.into_inner());
    let mut c = Caderno::abrir(arquivo());
    c.devolver(|_| true);
    let (mut l, mut r) = (Leitor::simples(), Ritmo::default());
    let (mut em, mut frente) = (None::<Instant>, 0);
    let mut s = SERVICO.lock().unwrap_or_else(|e| e.into_inner());
    while let Some(jogo) = s.quer.clone() {
        drop(s);
        // Quem veio para a frente volta na hora, e não na próxima leitura.
        let agora = unsafe { na_frente() };
        if std::mem::replace(&mut frente, agora) != agora {
            if let Some(nome) = c.mexidos.iter().find(|m| m.pid == agora).map(|m| m.nome.clone()) {
                c.devolver(|m| m.nome == nome);
            }
        }
        if em.is_none_or(|e| e.elapsed() >= CADA) {
            em = Some(Instant::now());
            volta(&mut c, &mut l, &mut r, &jogo);
        }
        s = SERVICO.lock().unwrap_or_else(|e| e.into_inner());
        if s.quer.is_some() {
            s = MUDOU.wait_timeout(s, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
    // Ainda com a fechadura: um jogo que abra agora espera a devolução, e não perde a linha que o serviria.
    c.devolver(|_| true);
    s.linha = None;
}

/// O Matrix está saindo: só volta quando tudo estiver devolvido.
pub fn encerrar() {
    acertar(None);
    let linha = SERVICO.lock().unwrap_or_else(|e| e.into_inner()).linha.take();
    if let Some(l) = linha {
        let _ = l.join();
    }
}

/// Na abertura: o que um Matrix que caiu deixou no modo econômico volta agora, com a opção ligada ou não.
pub fn recuperar() {
    if arquivo().exists() {
        let _ = std::thread::Builder::new().name("matrix-modo-jogo".into()).spawn(|| {
            let _um = CADERNO.lock().unwrap_or_else(|e| e.into_inner());
            Caderno::abrir(arquivo()).devolver(|_| true);
        });
    }
}

#[cfg(test)]
#[path = "modo_jogo_testes.rs"]
mod tests;

//! AS CONFIGURAÇÕES DO BLOQUEIO E DA ENERGIA, dentro do Matrix.
//!
//! As linhas saem prontas daqui (`montar`): o texto diz o valor de agora, e apertar passa ao próximo.
//! Ler e mudar ficam fora da thread do desenho; a tela recebe um `Painel` novo quando algo mudou.
use super::ajustes::{Ajustes, Entrada, Tema};
use super::chamar;
use super::energia::{self, Acao, Botao, Despertador, Regra, Sabe, Valor};
use super::senha;
use crate::settings_screen::End;
use crate::system_icons as icon;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Faz {
    Ligar,
    Agora,
    Testar,
    Entrada,
    Pin,
    Login,
    Minutos,
    AoDormir,
    NaTampa,
    AbrirMatrix,
    Tema,
    Desfoque,
    Animar,
    Musica,
    RedeEBateria,
    Botoes,
    Suspender,
    Hibernar,
    Acordar,
    /// A regra, e se é a que vale na bateria.
    Regra(Regra, bool),
    Hibernacao,
    ReiniciarAForca,
    Restaurar,
}

#[derive(Clone)]
pub struct Linha {
    pub faz: Faz,
    pub titulo: String,
    pub detalhe: String,
    pub glifo: char,
    pub fim: End,
}

#[derive(Clone)]
pub struct Painel {
    pub bloqueio: Vec<Linha>,
    pub energia: Vec<Linha>,
    /// Como cada seção está, e o que isso quer dizer: bloqueio e energia.
    pub estados: [(String, String); 2],
    pub recado: String,
}

impl Default for Painel {
    fn default() -> Self {
        montar(&Dados::default())
    }
}

/// O que foi lido do PC.
#[derive(Clone, Default)]
struct Dados {
    lido: bool,
    a: Ajustes,
    tem_pin: bool,
    /// O programa que tranca veio com este Matrix.
    tem_programa: bool,
    no_login: bool,
    sabe: Sabe,
    regras: BTreeMap<Regra, Valor>,
    /// O Matrix mudou alguma regra do plano de energia.
    mudou: bool,
    /// Quando o PC vai acordar sozinho.
    acorda: Option<(u32, String)>,
    /// Quanto o arquivo da hibernação ocupa, em GB.
    hibernacao_gb: u64,
    armado: Option<Faz>,
    recado: String,
}

const MINUTOS: [u32; 8] = [0, 1, 2, 3, 5, 10, 15, 30];
const DESFOQUES: [u8; 5] = [0, 30, 60, 80, 100];
const ACORDAR_EM: [u32; 7] = [0, 1, 2, 4, 6, 8, 12];

/// O valor depois de `v`; um que não está na lista vai para o primeiro maior que ele.
fn proximo<T: Copy + PartialOrd>(lista: &[T], v: T) -> T {
    lista.iter().copied().find(|x| *x > v).unwrap_or(lista[0])
}

/// Os botões e a tampa não estão em ordem de tamanho: o próximo é o do lado.
fn proximo_da_lista(lista: &[u32], v: u32) -> u32 {
    match lista.iter().position(|x| *x == v) {
        Some(i) => lista[(i + 1) % lista.len()],
        None => proximo(lista, v),
    }
}

fn tempo(s: u32) -> String {
    match s {
        0 => "nunca".into(),
        3600 => "1 hora".into(),
        s if s % 3600 == 0 => format!("{} horas", s / 3600),
        60 => "1 minuto".into(),
        s if s % 60 == 0 => format!("{} minutos", s / 60),
        s => format!("{s} segundos"),
    }
}

/// Os valores por que uma regra passa, na ordem. Só os que este PC cumpre.
fn valores(r: Regra, s: &Sabe) -> Vec<u32> {
    let botao = |tela: bool| {
        [(Botao::Nada, true), (Botao::Dormir, s.suspende()), (Botao::Hibernar, s.hibernacao_ligada), (Botao::Desligar, true), (Botao::ApagarTela, tela)]
            .iter()
            .filter(|b| b.1)
            .map(|b| b.0 as u32)
            .collect()
    };
    match r {
        Regra::ApagarTela => vec![0, 60, 120, 180, 300, 600, 900, 1800, 3600],
        Regra::Dormir => vec![0, 300, 600, 900, 1800, 3600, 7200, 18000],
        Regra::Hibernar => vec![0, 1800, 3600, 7200, 14400, 28800],
        Regra::Hibrido => vec![0, 1],
        Regra::Despertadores => vec![0, 1, 2],
        Regra::BotaoLigar => botao(true),
        Regra::BotaoDormir | Regra::Tampa => botao(false),
    }
}

/// A linha de uma regra: o título com o valor, o que ela é e o ícone.
fn da_regra(r: Regra, v: u32) -> (String, &'static str, char) {
    let botao = |v| match v {
        1 => "suspender",
        2 => "hibernar",
        3 => "desligar",
        4 => "apagar a tela",
        _ => "nada",
    };
    match r {
        Regra::ApagarTela => (format!("Apagar a tela: {}", tempo(v)), "Sem ninguém mexer", icon::MONITOR),
        Regra::Dormir => (format!("Suspender sozinho: {}", tempo(v)), "Sem ninguém mexer", icon::CLOCK),
        Regra::Hibernar => (format!("Hibernar sozinho: {}", tempo(v)), "Guarda tudo no disco e desliga de vez", icon::CLOCK),
        Regra::Hibrido => ("Suspensão híbrida".into(), "Dorme com uma cópia no disco: sem luz, nada se perde", icon::FOLDER),
        Regra::Despertadores => (
            format!("Acordar por despertador: {}", ["ninguém", "qualquer programa", "só os importantes"][v.min(2) as usize]),
            "Quem pode tirar o PC do sono na hora marcada",
            icon::CALENDAR,
        ),
        Regra::BotaoLigar => (format!("Botão de ligar: {}", botao(v)), "O botão do gabinete, com o PC ligado", icon::POWER),
        Regra::BotaoDormir => (format!("Botão de dormir: {}", botao(v)), "A tecla de suspender do teclado", icon::POWER),
        Regra::Tampa => (format!("Fechar a tampa: {}", botao(v)), "O que o notebook faz ao fechar", icon::MONITOR),
    }
}

fn linha(faz: Faz, glifo: char, fim: End, titulo: impl Into<String>, detalhe: impl Into<String>) -> Linha {
    Linha { faz, titulo: titulo.into(), detalhe: detalhe.into(), glifo, fim }
}
fn mudar(t: &str) -> String {
    format!("{t} · aperte para mudar")
}

fn do_bloqueio(d: &Dados) -> Vec<Linha> {
    let a = &d.a;
    let liga = |faz, glifo, sim, titulo: &str, detalhe: &str| linha(faz, glifo, End::Toggle(sim), titulo, detalhe);
    let abre = |faz, glifo, titulo: String, detalhe: String| linha(faz, glifo, End::Arrow, titulo, detalhe);
    let (com, porque) = match a.entrada {
        Entrada::Pin if !d.tem_pin => ("PIN", "Ainda não há um: crie na linha de baixo"),
        Entrada::Pin => ("PIN", "Números, pelo teclado ou pelo controle"),
        Entrada::Windows => ("senha do Windows", "A da sua conta, pelo teclado ou pelo controle"),
        Entrada::Livre => ("qualquer botão", "Só um descanso de tela: qualquer pessoa entra"),
    };
    let no_login = match (d.no_login, d.armado == Some(Faz::Login)) {
        (true, true) => "Aperte de novo para voltar ao login do Windows.",
        (true, false) => "Ao ligar o PC, no Win+L e ao acordar. O login do Windows continua atrás.",
        (false, true) => "Aperte de novo: a senha fica guardada no PC, e um administrador consegue ler.",
        (false, false) => "Põe esta tela ao ligar o PC e no Win+L. Pede administrador e a senha do Windows.",
    };
    let cores = match a.tema {
        Tema::Auto => ("automáticas", "Seguem o papel de parede"),
        Tema::Escuro => ("escuras", "Sempre as mesmas"),
        Tema::Claro => ("claras", "Sempre as mesmas"),
    };
    let mut v = vec![
        liga(Faz::Ligar, icon::KEY, a.ligado, "Bloqueio do Matrix", "A tela de bloqueio daqui, com relógio e música. O PIN é opcional. Ctrl+Alt+L tranca na hora."),
        abre(Faz::Agora, icon::KEY, "Bloquear agora".into(), "Tranca o PC já.".into()),
        abre(Faz::Testar, icon::PLAY, "Testar por 20 segundos".into(), "Tranca de verdade e abre sozinho no fim, mesmo sem a senha.".into()),
        abre(Faz::Entrada, icon::ACCOUNT, format!("Entrar com: {com}"), mudar(porque)),
        abre(
            Faz::Pin,
            icon::KEY,
            if d.tem_pin { "Trocar o PIN" } else { "Criar o PIN" }.into(),
            if d.tem_pin { "Pede o de agora antes." } else { "De 4 a 12 números, guardado só neste PC." }.into(),
        ),
        liga(Faz::Login, icon::HOME, d.no_login, "No login do Windows também", no_login),
        abre(Faz::Minutos, icon::CLOCK, format!("Bloquear sozinho: {}", tempo(a.minutos * 60)), mudar("Sem ninguém mexer. Com jogo ou vídeo na tela, não bloqueia")),
        liga(Faz::AoDormir, icon::POWER, a.ao_dormir, "Bloquear antes de suspender", "O PC acorda trancado."),
    ];
    if d.sabe.tampa {
        v.push(liga(Faz::NaTampa, icon::MONITOR, a.na_tampa, "Bloquear ao fechar a tampa", "Mesmo que o notebook continue ligado."));
    }
    v.extend([
        liga(Faz::AbrirMatrix, icon::HOME, a.abrir_matrix, "Abrir o Matrix ao entrar", "Em vez de voltar para onde estava."),
        abre(Faz::Tema, icon::APPS, format!("Cores da tela: {}", cores.0), mudar(cores.1)),
        abre(Faz::Desfoque, icon::APPS, format!("Fundo borrado: {}%", a.desfoque), mudar("Quanto o papel de parede embaça ao pedir a senha")),
        liga(Faz::Animar, icon::SPEED, a.animar, "Animações do bloqueio", "A entrada, a saída e o movimento dos botões."),
        liga(Faz::Musica, icon::VOLUME, a.musica, "Música na tela", "O que está tocando, com pausar e trocar de faixa."),
        liga(Faz::RedeEBateria, icon::WIFI, a.rede || a.bateria, if d.sabe.bateria { "Rede e bateria" } else { "Rede" }, "O estado de agora, no canto da tela."),
        liga(Faz::Botoes, icon::POWER, a.botoes, "Botões de energia", "Suspender, reiniciar e desligar sem entrar."),
    ]);
    v
}

fn da_energia(d: &Dados) -> Vec<Linha> {
    let s = &d.sabe;
    let mut v = Vec::new();
    if s.suspende() {
        let detalhe = if d.a.ligado && d.a.ao_dormir { "Bloqueia e dorme." } else { "Tudo continua de onde estava." };
        v.push(linha(Faz::Suspender, icon::POWER, End::Arrow, "Suspender agora", detalhe));
    }
    if s.hibernacao_ligada {
        v.push(linha(Faz::Hibernar, icon::POWER, End::Arrow, "Hibernar agora", "Guarda tudo no disco e desliga."));
    }
    if s.despertar && s.suspende() {
        let (titulo, detalhe) = match &d.acorda {
            Some((_, hora)) => (format!("Acordar sozinho: às {hora}"), "Com o Matrix aberto e o PC suspenso"),
            None => ("Acordar sozinho: desligado".into(), "Marca uma hora para o PC sair do sono"),
        };
        v.push(linha(Faz::Acordar, icon::CALENDAR, End::Arrow, titulo, mudar(detalhe)));
    }
    for (r, valor) in &d.regras {
        for (na_bateria, n) in [(false, valor.tomada), (true, valor.bateria)] {
            if na_bateria && !s.bateria {
                continue;
            }
            let (titulo, detalhe, glifo) = da_regra(*r, n);
            let onde = match (s.bateria, na_bateria) {
                (true, true) => "Na bateria · ",
                (true, false) => "Na tomada · ",
                _ => "",
            };
            let detalhe = format!("{onde}{detalhe}");
            let faz = Faz::Regra(*r, na_bateria);
            v.push(if *r == Regra::Hibrido { linha(faz, glifo, End::Toggle(n != 0), titulo, detalhe) } else { linha(faz, glifo, End::Arrow, titulo, mudar(&detalhe)) });
        }
    }
    if s.hibernar {
        let detalhe = if s.hibernacao_ligada {
            "Desligar apaga o arquivo dela do disco do Windows.".into()
        } else {
            format!("Ligar cria um arquivo de uns {} GB no disco do Windows.", d.hibernacao_gb)
        };
        v.push(linha(Faz::Hibernacao, icon::FOLDER, End::Toggle(s.hibernacao_ligada), "Hibernação", detalhe));
    }
    let detalhe = if d.armado == Some(Faz::ReiniciarAForca) {
        "Aperte de novo: fecha tudo sem perguntar, e o que não foi salvo se perde."
    } else {
        "Para quando um programa travado não deixa reiniciar."
    };
    v.push(linha(Faz::ReiniciarAForca, icon::REFRESH, End::Exit, "Reiniciar à força", detalhe));
    if d.mudou {
        v.push(linha(Faz::Restaurar, icon::BACK, End::Arrow, "Voltar a energia ao que era", "Devolve cada valor que estava antes de o Matrix mexer."));
    }
    v
}

fn montar(d: &Dados) -> Painel {
    let s = &d.sabe;
    let bloqueio = match (d.a.ligado, d.no_login) {
        (true, true) => "Ligado, e no login do Windows",
        (true, false) => "Ligado",
        (false, true) => "Só no login do Windows",
        (false, false) => "Desligado",
    };
    let energia = match (s.moderno, s.dormir, s.hibernacao_ligada) {
        (true, _, true) => "Repouso moderno e hibernação",
        (true, _, false) => "Repouso moderno",
        (_, true, true) => "Suspender e hibernar",
        (_, true, false) => "Suspender",
        (_, _, true) => "Só hibernar",
        _ => "Este PC não suspende",
    };
    let estado = |agora: &str, quer_dizer: &str| if d.lido { (agora.to_string(), quer_dizer.to_string()) } else { ("Lendo o estado…".into(), String::new()) };
    Painel {
        bloqueio: do_bloqueio(d),
        energia: da_energia(d),
        estados: [
            estado(bloqueio, "O Ctrl+Alt+Del continua sendo do Windows."),
            estado(energia, "Aparece só o que este PC sabe fazer. As mudanças valem para o PC inteiro."),
        ],
        recado: d.recado.clone(),
    }
}

// ---- o que roda por fora -------------------------------------------------------------------------

struct Miolo {
    dados: Dados,
    versao: u64,
    ocupado: bool,
    desperta: Option<Despertador>,
}

/// Lê e muda, uma coisa de cada vez.
#[derive(Clone)]
pub struct Servico {
    m: Arc<Mutex<Miolo>>,
    /// Só mexe na memória: as fotos e os testes de tela.
    de_conta: bool,
    visto: u64,
}

fn pegar(m: &Mutex<Miolo>) -> MutexGuard<'_, Miolo> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// O `matrix_bloqueio.exe` desta versão. Em `media`, como o serviço do celular (ver `celular_servico`).
fn programa() -> Option<PathBuf> {
    let pasta = std::env::current_exe().ok()?.parent()?.to_owned();
    ["media\\bloqueio\\matrix_bloqueio.exe", "matrix_bloqueio.exe"].iter().map(|p| pasta.join(p)).find(|p| p.is_file())
}

/// O login do Windows já é o nosso? A mesma chave de `entrada::instalada`.
fn no_login() -> bool {
    use windows::Win32::System::Registry::*;
    let k = windows::core::w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\Credential Providers\{6D617472-6978-4B1E-9D2A-E27A0B10C0E1}");
    let mut n = 0;
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, k, None, RRF_RT_REG_SZ, None, None, Some(&mut n)) }.is_ok()
}

/// Hora e minuto daqui a `horas`.
fn daqui_a(horas: u32) -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:02}:{:02}", (t.wHour as u32 + horas) % 24, t.wMinute)
}

fn ler(antes: &Dados) -> Dados {
    let sabe = energia::sabe();
    Dados {
        lido: true,
        a: Ajustes::ler(),
        tem_pin: senha::tem_pin(),
        tem_programa: programa().is_some(),
        no_login: no_login(),
        sabe,
        regras: Regra::TODAS.into_iter().filter(|r| r.existe(&sabe)).filter_map(|r| Some((r, energia::ler(r).ok()?))).collect(),
        mudou: energia::mudou_algo(),
        hibernacao_gb: energia::espaco_da_hibernacao().map_or(0, |e| e.0 >> 30),
        ..antes.clone()
    }
}

/// Fecha o processo daqui; se for para esperar, só depois que ele acabar, com o código dele.
fn largar(h: windows::Win32::Foundation::HANDLE, espera: bool) -> Option<i32> {
    use windows::Win32::System::Threading::*;
    let mut c = 0;
    unsafe {
        if espera {
            WaitForSingleObject(h, INFINITE);
            let _ = GetExitCodeProcess(h, &mut c);
        }
        let _ = windows::Win32::Foundation::CloseHandle(h);
    }
    Some(c as i32)
}

/// Roda o programa do bloqueio com os direitos comuns da pessoa.
fn rodar(args: &[&str], espera: bool) -> Option<i32> {
    use std::os::windows::process::CommandExt;
    let exe = programa()?;
    let pasta = exe.parent()?;
    let mut args: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
    args.extend(["--shell".into(), crate::update_store::helper().into_os_string()]);
    if crate::elevacao::elevado() {
        if let Some(h) = crate::elevacao::abrir_comum(&exe, &args, pasta) {
            return largar(h, espera);
        }
    }
    let mut f = std::process::Command::new(&exe).args(args).current_dir(pasta).creation_flags(0x0800_0000).spawn().ok()?;
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(f.id());
    }
    if espera { f.wait().ok()?.code() } else { Some(0) }
}

/// O mesmo, como administrador, e espera acabar. Com o Matrix já administrador, o Windows não pergunta.
fn rodar_elevado(arg: &str) -> Option<i32> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::*;
    let (exe, arg) = (HSTRING::from(programa()?.as_path()), HSTRING::from(arg));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI,
        lpVerb: if crate::elevacao::elevado() { w!("open") } else { w!("runas") },
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(arg.as_ptr()),
        nShow: 1,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut i) }.ok()?;
    largar(i.hProcess, true)
}

/// Os códigos de saída da tela (`tela::ENTROU`, `tela::DESISTIU`).
const FEITO: i32 = 0x4d58;
const DESISTIU: i32 = 0x4d59;

/// O residente no ar, na versão deste Matrix, ou fora dele.
fn residente(ligado: bool) {
    let Some(exe) = programa().filter(|_| ligado) else {
        return chamar::tirar_do_ar();
    };
    let instalado = crate::elevacao::em_program_files(&exe);
    if instalado {
        chamar::com_o_windows(Some(&format!("\"{}\" --residente --shell \"{}\"", exe.display(), crate::update_store::helper().display())));
    }
    if let Some(h) = chamar::residente() {
        let mut t = [0u16; 64];
        let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(h, &mut t) }.max(0) as usize;
        // O da pasta de desenvolvimento não derruba o do instalado.
        if String::from_utf16_lossy(&t[..n]) == env!("CARGO_PKG_VERSION") || !instalado {
            return;
        }
        chamar::fechar();
    }
    rodar(&["--residente"], false);
}

impl Servico {
    pub fn new(de_conta: bool) -> Self {
        let m = Miolo { dados: Dados::default(), versao: 1, ocupado: false, desperta: None };
        Self { m: Arc::new(Mutex::new(m)), de_conta, visto: 0 }
    }

    /// Ao abrir o Matrix: o residente no ar, se o bloqueio está ligado. Não lê mais nada.
    pub fn comecar(&self) {
        if !self.de_conta {
            let _ = std::thread::Builder::new().name("matrix-bloqueio".into()).spawn(|| {
                if Ajustes::ler().ligado {
                    residente(true)
                }
                /* A TELA DE ENTRADA DESISTE DEPOIS DE TRÊS QUEDAS SEGUIDAS, e fica só a do Windows. O PC que perde a
                 * energia com ela aberta também conta como queda, e três dessas a apagavam para sempre. Quem entrou e está
                 * usando o PC há um minuto prova que nada ali prende ninguém: a conta recomeça. */
                if no_login() && crate::elevacao::elevado() {
                    std::thread::sleep(Duration::from_secs(60));
                    if let Some(p) = std::env::var_os("ProgramData").map(|p| std::path::PathBuf::from(p).join("MatrixEntrada").join("quedas.txt")) {
                        if std::fs::read_to_string(&p).is_ok_and(|t| t.trim() != "0") { let _ = std::fs::write(p, "0"); }
                    }
                }
            });
        }
    }

    /// Lê de novo: a pessoa abriu a seção.
    pub fn atualizar(&self) {
        self.por_fora(|_, d| d.armado = None);
    }

    /// O painel, se mudou desde a última vez.
    pub fn tomar(&mut self) -> Option<Painel> {
        let m = pegar(&self.m);
        if m.versao == self.visto {
            return None;
        }
        self.visto = m.versao;
        Some(montar(&m.dados))
    }

    fn por_fora(&self, f: impl FnOnce(&Servico, &mut Dados) + Send + 'static) {
        {
            let mut m = pegar(&self.m);
            if m.ocupado {
                return;
            }
            m.ocupado = true;
        }
        let eu = self.clone();
        let _ = std::thread::Builder::new().name("matrix-bloqueio".into()).spawn(move || {
            let mut d = pegar(&eu.m).dados.clone();
            d.recado.clear();
            f(&eu, &mut d);
            // Os testes de tela mudam só a memória: ler de novo desfaria.
            let novo = if eu.de_conta && d.lido { d } else { ler(&d) };
            let mut m = pegar(&eu.m);
            (m.dados, m.ocupado) = (novo, false);
            m.versao += 1;
        });
    }

    /// A pessoa apertou uma linha.
    pub fn apertar(&self, faz: Faz) {
        self.por_fora(move |eu, d| {
            let armado = d.armado.take() == Some(faz);
            if matches!(faz, Faz::Login | Faz::ReiniciarAForca) && !armado {
                d.armado = Some(faz);
            } else if eu.de_conta {
                de_conta(d, faz);
            } else if let Err(e) = eu.executar(d, faz) {
                d.recado = e;
            }
        });
    }

    fn executar(&self, d: &mut Dados, faz: Faz) -> Result<(), String> {
        *d = ler(d);
        if matches!(faz, Faz::Ligar | Faz::Agora | Faz::Testar | Faz::Pin | Faz::Login) && !d.tem_programa {
            return Err("O programa do bloqueio não veio com esta versão. Repare a instalação do Matrix.".into());
        }
        let recusa = |e: windows::core::Error| format!("O Windows recusou: {}", e.message());
        const NAO_ABRIU: &str = "Não deu para abrir a tela de bloqueio.";
        match faz {
            Faz::Ligar => {
                // Quem não criou um PIN não é obrigado a ter um, nem a escrever a senha do Windows.
                if !d.a.ligado && d.a.entrada == Entrada::Pin && !d.tem_pin {
                    d.a.entrada = Entrada::Livre;
                    d.recado = "Ligado sem PIN: qualquer botão abre. Para trancar de verdade, crie um PIN.".into();
                }
                d.a.ligado = !d.a.ligado;
            }
            Faz::Agora => {
                if !chamar::trancar(chamar::Depois::Nada) {
                    rodar(&["--bloquear"], false).ok_or(NAO_ABRIU)?;
                }
                return Ok(());
            }
            Faz::Testar => return rodar(&["--teste", "20"], false).map(|_| ()).ok_or(NAO_ABRIU.into()),
            Faz::Pin => {
                if !criar_pin(d)? {
                    return Ok(());
                }
                d.a.entrada = Entrada::Pin;
                d.recado = "PIN guardado.".into();
            }
            Faz::Login => {
                let tirar = d.no_login;
                match rodar_elevado(if tirar { "--tirar-entrada" } else { "--instalar-entrada" }) {
                    Some(FEITO | 0) => d.recado = if tirar { "O login voltou a ser o do Windows." } else { "Pronto: vale no próximo Win+L e ao ligar o PC." }.into(),
                    Some(DESISTIU) => {}
                    None => return Err("Sem a permissão de administrador, nada mudou.".into()),
                    Some(_) => return Err("Não deu certo, e o login continua o do Windows.".into()),
                }
                return Ok(());
            }
            Faz::Suspender => return chamar::dormir(Acao::Suspender).map_err(recusa),
            Faz::Hibernar => return chamar::dormir(Acao::Hibernar).map_err(recusa),
            Faz::ReiniciarAForca => return energia::fazer(Acao::Reiniciar, true).map_err(recusa),
            Faz::Acordar => {
                let horas = proximo(&ACORDAR_EM, d.acorda.as_ref().map_or(0, |a| a.0));
                let novo = if horas == 0 { None } else { Some(Despertador::em(Duration::from_secs(horas as u64 * 3600)).map_err(recusa)?) };
                d.acorda = novo.is_some().then(|| (horas, daqui_a(horas)));
                pegar(&self.m).desperta = novo;
                return Ok(());
            }
            Faz::Regra(r, na_bateria) => {
                let mut v = energia::ler(r).map_err(recusa)?;
                let campo = if na_bateria { &mut v.bateria } else { &mut v.tomada };
                *campo = proximo_da_lista(&valores(r, &d.sabe), *campo);
                return energia::mudar(r, v);
            }
            Faz::Hibernacao => return energia::hibernacao(!d.sabe.hibernacao_ligada),
            Faz::Restaurar => {
                energia::restaurar()?;
                d.recado = "A energia voltou ao que era.".into();
                return Ok(());
            }
            _ => escolher(&mut d.a, faz),
        }
        d.a.gravar().map_err(|e| format!("Não deu para guardar: {e}"))?;
        if faz == Faz::Ligar {
            residente(d.a.ligado);
        }
        // A tela do login usa uma cópia dos ajustes, que só um administrador escreve.
        if d.no_login {
            let foi = crate::elevacao::elevado() && matches!(rodar_elevado("--atualizar-entrada"), Some(FEITO | 0));
            // Um PIN trocado que não chega lá deixaria o antigo abrindo o PC, sem ninguém saber.
            if !foi && matches!(faz, Faz::Pin | Faz::Entrada) { return Err("Mudou no Matrix, mas NÃO na entrada do Windows: lá ainda vale o de antes. Tire e ponha de novo a entrada do Windows.".into()); }
        }
        Ok(())
    }
}

fn criar_pin(d: &mut Dados) -> Result<bool, String> {
    match rodar(&["--criar-pin"], true) {
        Some(FEITO) => {
            d.tem_pin = true;
            Ok(true)
        }
        Some(DESISTIU) => Ok(false),
        _ => Err("Não deu para abrir a tela do PIN.".into()),
    }
}

/// As escolhas que são só um valor nos ajustes.
fn escolher(a: &mut Ajustes, faz: Faz) {
    match faz {
        Faz::Entrada => {
            a.entrada = match a.entrada {
                Entrada::Pin => Entrada::Windows,
                Entrada::Windows => Entrada::Livre,
                Entrada::Livre => Entrada::Pin,
            }
        }
        Faz::Tema => {
            a.tema = match a.tema {
                Tema::Auto => Tema::Escuro,
                Tema::Escuro => Tema::Claro,
                Tema::Claro => Tema::Auto,
            }
        }
        Faz::Minutos => a.minutos = proximo(&MINUTOS, a.minutos),
        Faz::Desfoque => a.desfoque = proximo(&DESFOQUES, a.desfoque),
        Faz::AoDormir => a.ao_dormir = !a.ao_dormir,
        Faz::NaTampa => a.na_tampa = !a.na_tampa,
        Faz::AbrirMatrix => a.abrir_matrix = !a.abrir_matrix,
        Faz::Animar => a.animar = !a.animar,
        Faz::Musica => a.musica = !a.musica,
        Faz::RedeEBateria => {
            let liga = !(a.rede || a.bateria);
            (a.rede, a.bateria) = (liga, liga);
        }
        Faz::Botoes => a.botoes = !a.botoes,
        _ => {}
    }
}

fn de_conta(d: &mut Dados, faz: Faz) {
    match faz {
        Faz::Ligar => d.a.ligado = !d.a.ligado,
        Faz::Login => d.no_login = !d.no_login,
        Faz::Pin => (d.tem_pin, d.a.entrada) = (true, Entrada::Pin),
        Faz::Acordar => {
            let h = proximo(&ACORDAR_EM, d.acorda.as_ref().map_or(0, |a| a.0));
            d.acorda = (h > 0).then(|| (h, daqui_a(h)));
        }
        Faz::Regra(r, na_bateria) => {
            let lista = valores(r, &d.sabe);
            if let Some(v) = d.regras.get_mut(&r) {
                let campo = if na_bateria { &mut v.bateria } else { &mut v.tomada };
                *campo = proximo_da_lista(&lista, *campo);
                d.mudou = true;
            }
        }
        Faz::Restaurar => d.mudou = false,
        _ => escolher(&mut d.a, faz),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note() -> Dados {
        let sabe = Sabe { moderno: true, hibernar: true, hibernacao_ligada: true, tampa: true, bateria: true, botao_ligar: true, botao_dormir: true, despertar: true, ..Default::default() };
        Dados { lido: true, sabe, regras: Regra::TODAS.into_iter().filter(|r| r.existe(&sabe)).map(|r| (r, Valor::default())).collect(), mudou: true, ..Default::default() }
    }

    #[test]
    fn cada_pc_ve_so_as_linhas_que_servem_nele() {
        let tem = |p: &Painel, f: Faz| p.energia.iter().chain(&p.bloqueio).any(|l| l.faz == f);
        let n = montar(&note());
        assert!([Faz::NaTampa, Faz::Hibernar, Faz::Regra(Regra::Tampa, true), Faz::Restaurar, Faz::Acordar].into_iter().all(|f| tem(&n, f)));
        assert!(!tem(&n, Faz::Regra(Regra::Hibrido, false)), "o repouso moderno não tem híbrido");
        let sabe = Sabe { dormir: true, hibernar: true, ..Default::default() };
        let mesa = montar(&Dados { lido: true, sabe, regras: [(Regra::Dormir, Valor::default())].into(), ..Default::default() });
        assert!(tem(&mesa, Faz::Hibernacao) && tem(&mesa, Faz::Regra(Regra::Dormir, false)));
        assert!(![Faz::NaTampa, Faz::Hibernar, Faz::Regra(Regra::Dormir, true), Faz::Restaurar].into_iter().any(|f| tem(&mesa, f)));
        // Antes de ler já há linhas: o foco nunca cai no vazio.
        assert!(!Painel::default().bloqueio.is_empty() && !Painel::default().energia.is_empty());
        for v in [&n.bloqueio, &n.energia] {
            for (i, l) in v.iter().enumerate() {
                assert!(!l.titulo.is_empty() && !l.detalhe.is_empty() && v[i + 1..].iter().all(|o| o.faz != l.faz), "{}", l.titulo);
            }
        }
    }

    /// TRANCA A TELA de quem roda, e espera alguém abrir. Só com uma pasta de ajustes à parte.
    #[test]
    #[ignore = "tranca o PC de verdade"]
    fn ao_vivo_do_ajuste_ate_a_tranca() {
        assert!(super::super::ajustes::pasta().to_string_lossy().contains("vivo-casa"));
        let area = |quer: &str| {
            for _ in 0..1500 {
                if chamar::area_na_frente().is_some_and(|a| a.starts_with(quer)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("não chegou em {quer}");
        };
        let mut s = Servico::new(false);
        let mut aperta = |f| {
            s.tomar();
            s.apertar(f);
            loop {
                if let Some(p) = s.tomar() {
                    return p;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let p = aperta(Faz::Ligar);
        println!("ligou: {:?}", p.estados[0]);
        assert_eq!((Ajustes::ler().ligado, Ajustes::ler().entrada), (true, Entrada::Livre));
        for f in [Faz::Agora, Faz::Testar] {
            std::thread::sleep(Duration::from_millis(1500));
            assert!(chamar::residente().is_some());
            aperta(f);
            area("MatrixBloqueio");
            assert!(chamar::coberto(), "o controle fica de fora");
            area("Default");
            println!("{f:?}: trancou e abriu");
        }
        aperta(Faz::Ligar);
        assert!(!Ajustes::ler().ligado && chamar::residente().is_none());
    }

    #[test]
    fn apertar_da_a_volta_e_um_valor_de_fora_entra_na_lista() {
        assert_eq!((proximo(&MINUTOS, 5), proximo(&MINUTOS, 30), proximo(&MINUTOS, 7)), (10, 0, 10));
        for r in Regra::TODAS {
            let lista = valores(r, &note().sabe);
            let mut v = lista[0];
            for _ in 0..lista.len() {
                v = proximo_da_lista(&lista, v);
            }
            assert_eq!(v, lista[0], "{r:?}");
            assert!(lista.contains(&proximo_da_lista(&lista, 12345)));
            assert!(lista.iter().all(|v| !da_regra(r, *v).0.is_empty()));
        }
        // Sem hibernação, nenhum botão a oferece.
        assert!(!valores(Regra::BotaoLigar, &Sabe { dormir: true, ..Default::default() }).contains(&2));
        assert_eq!([0, 60, 90, 300, 3600, 7200].map(tempo), ["nunca", "1 minuto", "90 segundos", "5 minutos", "1 hora", "2 horas"].map(String::from));
    }

    #[test]
    fn o_perigoso_pede_dois_apertos_e_o_de_conta_nao_toca_no_pc() {
        let mut s = Servico::new(true);
        fn esperar(s: &mut Servico) -> Painel {
            loop {
                if let Some(p) = s.tomar() {
                    return p;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        esperar(&mut s);
        s.atualizar();
        let p = esperar(&mut s);
        assert_ne!(p.estados[0].0, "Lendo o estado…");
        let ligado = |p: &Painel, f: Faz| p.bloqueio.iter().find(|l| l.faz == f).map(|l| matches!(l.fim, End::Toggle(true))).unwrap();
        let antes = (ligado(&p, Faz::Login), ligado(&p, Faz::Ligar), Ajustes::ler());
        let mut aperta = |f| {
            s.apertar(f);
            esperar(&mut s)
        };
        assert_eq!(ligado(&aperta(Faz::Login), Faz::Login), antes.0, "o primeiro só arma");
        assert_ne!(ligado(&aperta(Faz::Ligar), Faz::Ligar), antes.1);
        assert_eq!(ligado(&aperta(Faz::Login), Faz::Login), antes.0, "outra linha desarma");
        assert_ne!(ligado(&aperta(Faz::Login), Faz::Login), antes.0);
        assert_eq!(Ajustes::ler(), antes.2, "nada foi gravado");
    }
}

//! O QUE O MENU INICIAR DO MATRIX MOSTRA: os apps instalados, os fixados, os recentes e o que a
//! busca acha. Nada aqui desenha.
//!
//! OS APPS são os da pasta `shell:AppsFolder`, a mesma lista do menu do Windows (a leitura é a do
//! Smooth). Ela é lida numa thread: leva de dezenas a centenas de milissegundos, e o menu não
//! espera por ela.
//!
//! OS RECENTES saem do registro em que o próprio Windows anota cada programa aberto (o
//! `UserAssist`, de onde o menu dele tira os dele), mais o que foi aberto por aqui. Já vêm certos
//! na primeira vez. Só se lê, e nada sai deste PC.
//!
//! OS FIXADOS começam pelos da barra e pelos mais usados. O Windows 11 guarda os do menu dele num
//! arquivo fechado, que não se lê. Fixou ou tirou um, a lista passa a ser a da pessoa, em
//! `iniciar.json`.
use crate::barra_console::Jogo;
use crate::janelas_vivas::Fixado;
use crate::smooth::busca::score;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use windows::core::{Interface, GUID, HSTRING, PWSTR};

/// Quantos fixados o menu tem antes de a pessoa mexer neles.
const DE_FABRICA: usize = 12;

/// A janela dos arquivos do Matrix, que o menu mostra como um app.
pub const ARQUIVOS: &str = "matrix:arquivos";
/// A lista para desinstalar programas, também.
pub const PROGRAMAS: &str = "matrix:programas";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    /// O nome dele em `shell:AppsFolder`.
    pub id: String,
    pub nome: String,
    /// O executável por trás do atalho, em minúsculas; vazio nos da Loja.
    pub alvo: String,
    /// O executável é um dos que vêm na pasta do Windows, menos os que todo mundo usa.
    pub do_windows: bool,
}

/// O que o Windows anotou de um programa.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Uso {
    pub vezes: u32,
    /// A última vez, em segundos desde 1970.
    pub quando: u64,
}

#[derive(Default)]
pub struct Retrato {
    pub apps: Vec<App>,
    /// O uso de cada app, na mesma ordem.
    pub uso: Vec<Uso>,
}

/// O que é da pessoa: sobrevive ao fechar.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Escolhas {
    /// Os fixados por ela; `None` enquanto ela não mexeu.
    pub fixados: Option<Vec<String>>,
    /// Quando cada app abriu por último, por aqui ou por qualquer lado (ver `viu`).
    pub abertos: HashMap<String, u64>,
}

/// Um item do menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Entrada {
    App(App),
    Jogo(Jogo),
    /// Um arquivo ou uma pasta do PC, só na busca.
    Arquivo(crate::indice_arquivos::Achado),
}

impl Entrada {
    pub fn nome(&self) -> &str {
        match self {
            Entrada::App(a) => &a.nome,
            Entrada::Jogo(j) => &j.nome,
            Entrada::Arquivo(a) => &a.nome,
        }
    }
    pub fn chave(&self) -> String {
        match self {
            Entrada::App(a) => format!("app|{}", a.id),
            Entrada::Jogo(j) => format!("jogo|{}", j.alvo),
            Entrada::Arquivo(a) => format!("arquivo|{}", a.caminho.to_string_lossy()),
        }
    }
    pub fn icone(&self) -> String {
        match self {
            Entrada::App(a) => crate::barra_icones::do_app(&a.id),
            Entrada::Jogo(j) if j.capa.is_empty() => String::new(),
            Entrada::Jogo(j) => crate::barra_icones::da_capa(&j.capa),
            Entrada::Arquivo(a) => crate::barra_icones::do_achado(std::path::Path::new(&a.caminho), a.pasta),
        }
    }
}

fn igual(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn agora() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/* ---------------- o que é da pessoa ---------------- */

fn arquivo() -> std::path::PathBuf {
    crate::emulators::directory().join("iniciar.json")
}

impl Escolhas {
    pub fn ler() -> Escolhas {
        if cfg!(test) {
            return Escolhas::default();
        }
        crate::update_store::read_bounded(&arquivo(), 1 << 20).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Grava por um arquivo ao lado: uma queda no meio não leva os fixados.
    fn gravar(&self) {
        if cfg!(test) {
            return;
        }
        let Ok(corpo) = serde_json::to_vec_pretty(self) else { return };
        let (destino, novo) = (arquivo(), arquivo().with_extension("json.novo"));
        let feito = destino.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&novo, corpo)).and_then(|_| std::fs::rename(&novo, &destino));
        if let Err(e) = feito {
            eprintln!("iniciar: os fixados não foram gravados ({e})");
        }
    }

    pub fn abriu(&mut self, id: &str) {
        self.viu(&[id.to_string()]);
    }

    /// Estes apps acabaram de abrir, o mais recente primeiro. O Windows só anota o que abre pelo
    /// menu e pela barra dele, e há quem desligue até isso: aqui vale toda janela que aparece.
    pub fn viu(&mut self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        for (n, id) in ids.iter().enumerate() {
            self.abertos.insert(id.clone(), agora().saturating_sub(n as u64));
        }
        // Um ano de aberturas não pode virar um arquivo sem fim.
        while self.abertos.len() > 200 {
            let Some(velho) = self.abertos.iter().min_by_key(|a| *a.1).map(|a| a.0.clone()) else { break };
            self.abertos.remove(&velho);
        }
        self.gravar();
    }

    /// Fixa, ou tira se já estava. `agora`: os fixados à vista, que passam a ser os dela.
    pub fn trocar(&mut self, id: &str, agora: &[App]) {
        let lista = self.fixados.get_or_insert_with(|| agora.iter().map(|a| a.id.clone()).collect());
        match lista.iter().position(|f| igual(f, id)) {
            Some(i) => drop(lista.remove(i)),
            None => lista.push(id.to_string()),
        }
        self.gravar();
    }
}

/* ---------------- as três listas ---------------- */

/// Quando um app foi aberto por último, por aqui ou por qualquer lado.
fn quando(r: &Retrato, e: &Escolhas, i: usize) -> u64 {
    r.uso.get(i).map_or(0, |u| u.quando).max(e.abertos.get(&r.apps[i].id).copied().unwrap_or(0))
}

/// O app de um programa: pelo nome dele no Windows, ou pelo executável. Vários podem ser do mesmo
/// executável; o de nome igual vence.
pub fn do_programa<'a>(r: &'a Retrato, exe: &str, aumid: &str, nome: &str) -> Option<&'a App> {
    let dele = |a: &&App| !exe.is_empty() && a.alvo == exe;
    r.apps.iter().find(|a| !aumid.is_empty() && igual(&a.id, aumid)).or_else(|| r.apps.iter().filter(dele).find(|a| igual(&a.nome, nome))).or_else(|| r.apps.iter().find(dele))
}

pub fn fixados(r: &Retrato, e: &Escolhas, da_barra: &[Fixado]) -> Vec<App> {
    if let Some(ids) = &e.fixados {
        return ids.iter().filter_map(|id| r.apps.iter().find(|a| igual(&a.id, id)).cloned()).collect();
    }
    let mut v: Vec<App> = Vec::new();
    let mut por = |a: &App| {
        if v.len() < DE_FABRICA && !v.iter().any(|f| f.id == a.id) {
            v.push(a.clone());
        }
    };
    for f in da_barra {
        do_programa(r, &f.exe, &f.aumid, &f.nome).into_iter().for_each(&mut por);
    }
    let mut ordem: Vec<usize> = (0..r.apps.len()).filter(|&i| r.uso.get(i).is_some_and(|u| u.vezes > 1)).collect();
    ordem.sort_by_key(|&i| std::cmp::Reverse(r.uso[i].vezes));
    ordem.into_iter().for_each(|i| por(&r.apps[i]));
    v
}

/// Os jogos guardados no quick resume e, depois, os apps abertos por último que não estão fixados.
pub fn recentes(r: &Retrato, e: &Escolhas, fixados: &[App], jogos: &[Jogo], cabem: usize) -> Vec<Entrada> {
    let mut v: Vec<Entrada> = jogos.iter().filter(|j| j.guardado).take(cabem / 2).cloned().map(Entrada::Jogo).collect();
    let mut ordem: Vec<(u64, usize)> = (0..r.apps.len()).map(|i| (quando(r, e, i), i)).filter(|(q, i)| *q > 0 && !fixados.iter().any(|f| f.id == r.apps[*i].id)).collect();
    ordem.sort_by_key(|(q, i)| (std::cmp::Reverse(*q), *i));
    v.extend(ordem.into_iter().take(cabem - v.len()).map(|(_, i)| Entrada::App(r.apps[i].clone())));
    v
}

/// As abas de todos os apps.
pub const ABAS: [&str; 3] = ["Apps", "Jogos", "Ferramentas"];

/// A letra sob a qual um nome fica; `#` para os números e o que não é do alfabeto.
pub fn letra(nome: &str) -> char {
    nome.chars().find(|c| c.is_alphanumeric()).map(|c| crate::smooth::busca::fold(c).to_ascii_uppercase()).filter(char::is_ascii_uppercase).unwrap_or('#')
}

/// Só as letras e os números, para "Batman™: Arkham" e "Batman Arkham" serem o mesmo jogo.
fn essencia(nome: &str) -> String {
    nome.chars().filter(|c| c.is_alphanumeric()).map(crate::smooth::busca::fold).collect()
}

/// O que ninguém procura entre os apps: as ferramentas do Windows, os prompts e os manuais.
fn ferramenta(a: &App) -> bool {
    const DE_APOIO: [&str; 21] = [
        "documentation", "documentacao", "manual", "faq", "readme", "leia-me", "release notes", "revision history", "reference", "website", "on the web",
        "samples", "sample ", "example script", "tutorial", "command prompt", "support center", "tools for ", "module docs", "reset settings", "unload kernel",
    ];
    let nome: String = a.nome.chars().map(crate::smooth::busca::fold).collect();
    a.do_windows || nome.ends_with(" help") || nome.ends_with(" ajuda") || DE_APOIO.iter().any(|p| nome.contains(p))
}

/// Tudo, em ordem alfabética, nas três abas. Um jogo da biblioteca não se repete entre os apps.
pub fn separar(r: &Retrato, jogos: &[Jogo]) -> [Vec<Entrada>; 3] {
    let dos_jogos: std::collections::HashSet<String> = jogos.iter().map(|j| essencia(&j.nome)).collect();
    let mut v: [Vec<Entrada>; 3] = Default::default();
    v[1] = jogos.iter().cloned().map(Entrada::Jogo).collect();
    for a in r.apps.iter().filter(|a| !dos_jogos.contains(&essencia(&a.nome))) {
        v[if ferramenta(a) { 2 } else { 0 }].push(Entrada::App(a.clone()));
    }
    for aba in &mut v {
        // Os números primeiro, com o que não tem letra.
        aba.sort_by_cached_key(|e| (letra(e.nome()) != '#', letra(e.nome()), e.nome().chars().map(crate::smooth::busca::fold).collect::<String>()));
    }
    v
}

/// O que a busca acha, do mais provável ao menos. Um jogo da biblioteca que também está no menu
/// do Windows aparece uma vez só, como jogo.
pub fn buscar(q: &str, r: &Retrato, e: &Escolhas, jogos: &[Jogo]) -> Vec<Entrada> {
    let mes = agora().saturating_sub(30 * 24 * 3600);
    let mut v: Vec<(i32, Entrada)> = jogos.iter().filter_map(|j| Some((score(q, &j.nome)? + if j.guardado { 25 } else { 0 }, Entrada::Jogo(j.clone())))).collect();
    for (i, a) in r.apps.iter().enumerate() {
        if let Some(s) = score(q, &a.nome).filter(|_| !v.iter().any(|(_, e)| matches!(e, Entrada::Jogo(j) if igual(&j.nome, &a.nome)))) {
            // Entre dois parecidos, o que se usa.
            v.push((s + if quando(r, e, i) > mes { 25 } else { 0 }, Entrada::App(a.clone())));
        }
    }
    v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.nome().len().cmp(&b.1.nome().len())));
    v.into_iter().map(|e| e.1).collect()
}

/// Os arquivos achados, depois dos apps e jogos. O atalho e o executável de um app que já está na
/// lista não aparecem outra vez.
pub fn por_arquivos(v: &mut Vec<Entrada>, achados: &[crate::indice_arquivos::Achado]) {
    let mut novos = Vec::new();
    for a in achados {
        let caminho = a.caminho.to_string_lossy();
        let atalho = a.nome.len().checked_sub(4).filter(|n| a.nome.get(*n..).is_some_and(|f| f.eq_ignore_ascii_case(".lnk"))).map(|n| &a.nome[..n]);
        let ja = v.iter().any(|e| matches!(e, Entrada::App(p) if atalho.is_some_and(|n| igual(n, &p.nome)) || !p.alvo.is_empty() && igual(&p.alvo, &caminho)));
        if !ja {
            novos.push(Entrada::Arquivo(a.clone()));
        }
    }
    v.extend(novos);
}

/* ---------------- a leitura, noutra thread ---------------- */

static RETRATO: Mutex<Option<Arc<Retrato>>> = Mutex::new(None);
static LENDO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A última lista lida; vazia antes da primeira.
pub fn retrato() -> Arc<Retrato> {
    RETRATO.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Lê tudo de novo e chama `pronto` (da outra thread).
pub fn reler(pronto: fn()) {
    use std::sync::atomic::Ordering::*;
    if LENDO.swap(true, AcqRel) {
        return;
    }
    let feito = std::thread::Builder::new().name("matrix-apps".into()).spawn(move || {
        crate::covers::init_com();
        let mut apps = unsafe { instalados() }.unwrap_or_else(|e| {
            eprintln!("iniciar: a lista de apps não veio ({e})");
            Vec::new()
        });
        if !apps.is_empty() {
            // As janelas do Matrix, no meio dos outros.
            for (id, nome) in [(ARQUIVOS, "Arquivos"), (PROGRAMAS, "Desinstalar programas")] {
                let i = apps.iter().position(|a| a.nome.to_lowercase() > nome.to_lowercase()).unwrap_or(apps.len());
                apps.insert(i, App { id: id.into(), nome: nome.into(), ..Default::default() });
            }
        }
        let uso = casar(&apps, &unsafe { anotados() });
        // Uma leitura que falhou não apaga a de antes.
        if !apps.is_empty() {
            *RETRATO.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(Retrato { apps, uso }));
        }
        LENDO.store(false, Release);
        pronto();
        // O clique num deles não procura mais nada (ver `abrir_direto`).
        crate::abrir_direto::preparar(retrato().apps.iter().filter(|a| a.id != ARQUIVOS && a.id != PROGRAMAS).map(|a| format!(r"shell:AppsFolder\{}", a.id)));
    });
    if feito.is_err() {
        LENDO.store(false, Release);
    }
}

unsafe fn tomar(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
    s
}

/* A leitura da pasta dos apps e a escolha do que fica: do Smooth, de fursonek
 * (https://github.com/fursonek/smooth), versão 0.6.0, `crates/platform/src/apps.rs`.
 * Copyright (c) 2026 Smooth contributors. Licença: GPL-3.0-only. Modificado em 26/12/2026. */

/// Tudo o que o menu Iniciar do Windows lista.
unsafe fn instalados() -> windows::core::Result<Vec<App>> {
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
    use windows::Win32::UI::Shell::*;
    const ALVO: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };
    const ARGUMENTOS: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x436f2667_14e2_4feb_b30a_146c53b5b674), pid: 100 };
    let pasta: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
    let lista: IEnumShellItems = pasta.BindToHandler(None, &BHID_EnumItems)?;
    let mut v = Vec::new();
    loop {
        let (mut um, mut n) = ([None], 0);
        if lista.Next(&mut um, Some(&mut n)).is_err() || n == 0 {
            break;
        }
        let Some(i) = um[0].take() else { break };
        let (Ok(id), Ok(nome)) = (i.GetDisplayName(SIGDN_PARENTRELATIVEPARSING), i.GetDisplayName(SIGDN_NORMALDISPLAY)) else { continue };
        let i2 = i.cast::<IShellItem2>().ok();
        let ler = |k: &PROPERTYKEY| i2.as_ref().and_then(|i| i.GetString(k).ok()).map(|p| tomar(p)).unwrap_or_default();
        v.push((App { id: tomar(id), nome: tomar(nome), alvo: ler(&ALVO).to_lowercase(), do_windows: false }, !ler(&ARGUMENTOS).is_empty()));
    }
    Ok(ficam(v))
}

/// Tira os manuais, os endereços e os desinstaladores. Um atalho que só entrega algo a um programa
/// comum (um prompt preparado) não responde por todas as janelas dele: perde o alvo.
fn ficam(v: Vec<(App, bool)>) -> Vec<App> {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase();
    let puros: std::collections::HashSet<String> = v.iter().filter(|a| !a.1).map(|a| a.0.alvo.clone()).collect();
    v.into_iter()
        .filter(|(a, _)| {
            let nome = a.nome.to_lowercase();
            !(a.nome.is_empty()
                || a.alvo.starts_with("http")
                || a.id.starts_with("http")
                || [".url", ".chm", ".txt", ".pdf", ".html", ".htm", ".rtf"].iter().any(|e| a.alvo.ends_with(e))
                || ["uninstall", "desinstalar"].iter().any(|p| nome.starts_with(p)))
        })
        .map(|(mut a, args)| {
            const COMUNS: [&str; 6] = [r"\explorer.exe", r"\taskmgr.exe", r"\notepad.exe", r"\mspaint.exe", r"\snippingtool.exe", r"\mstsc.exe"];
            a.do_windows = a.alvo.starts_with(&windows) && !COMUNS.iter().any(|c| a.alvo.ends_with(c));
            if args && (a.alvo.starts_with(&windows) || puros.contains(&a.alvo)) {
                a.alvo.clear();
            }
            a
        })
        .collect()
}

/* ---------------- o que o Windows anota ---------------- */

/// Os nomes estão com as letras trocadas (cada uma por outra, treze adiante).
fn destrocar(s: &str) -> String {
    let gira = |c: char, a: u8| (((c as u8 - a) + 13) % 26 + a) as char;
    s.chars().map(|c| match c { 'a'..='z' => gira(c, b'a'), 'A'..='Z' => gira(c, b'A'), _ => c }).collect()
}

/// Um valor do `UserAssist`: quantas vezes, e a última (em intervalos de 100 ns desde 1601).
fn uso_do_valor(b: &[u8]) -> Option<Uso> {
    let vezes = u32::from_le_bytes(b.get(4..8)?.try_into().ok()?);
    let quando = u64::from_le_bytes(b.get(60..68)?.try_into().ok()?);
    let quando = (quando / 10_000_000).checked_sub(11_644_473_600).unwrap_or(0);
    (quando > 0).then_some(Uso { vezes, quando })
}

/// `{GUID}\resto` vira o caminho de verdade.
unsafe fn por_extenso(s: &str) -> Option<String> {
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let (guid, resto) = s.strip_prefix('{')?.split_once('}')?;
    let guid = u128::from_str_radix(&guid.replace('-', ""), 16).ok()?;
    Some(tomar(SHGetKnownFolderPath(&GUID::from_u128(guid), KF_FLAG_DEFAULT, None).ok()?) + resto)
}

/// Tudo o que está anotado: o nome como está lá, o caminho por extenso (se é um) e o uso.
unsafe fn anotados() -> Vec<(String, String, Uso)> {
    use windows::Win32::System::Registry::*;
    let mut v = Vec::new();
    // Os programas e os atalhos.
    for guid in ["{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}", "{F4E57C4B-2036-45F0-A9AB-443BCFE33D9F}"] {
        let onde = HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{guid}\Count"));
        let mut chave = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &onde, 0, KEY_READ, &mut chave).is_err() {
            continue;
        }
        for i in 0.. {
            let (mut nome, mut dados) = ([0u16; 1024], [0u8; 128]);
            let (mut n, mut d) = (nome.len() as u32, dados.len() as u32);
            let r = RegEnumValueW(chave, i, PWSTR(nome.as_mut_ptr()), &mut n, None, None, Some(dados.as_mut_ptr()), Some(&mut d));
            if r == windows::Win32::Foundation::ERROR_MORE_DATA {
                continue;
            }
            if r.is_err() {
                break;
            }
            if let Some(uso) = uso_do_valor(&dados[..d as usize]) {
                let nome = destrocar(&String::from_utf16_lossy(&nome[..n as usize]));
                let caminho = por_extenso(&nome).unwrap_or_else(|| nome.clone()).to_lowercase();
                v.push((nome, caminho, uso));
            }
        }
        let _ = RegCloseKey(chave);
    }
    v
}

/// O uso de cada app: pelo nome dele, pelo executável ou pelo atalho de mesmo nome.
fn casar(apps: &[App], anotados: &[(String, String, Uso)]) -> Vec<Uso> {
    let mut por_nome: HashMap<String, Uso> = HashMap::new();
    let mut somar = |k: String, u: Uso| {
        let v = por_nome.entry(k).or_default();
        *v = Uso { vezes: v.vezes.max(u.vezes), quando: v.quando.max(u.quando) };
    };
    for (nome, caminho, uso) in anotados {
        match caminho.strip_suffix(".lnk") {
            Some(c) => somar(format!("lnk:{}", c.rsplit('\\').next().unwrap_or(c)), *uso),
            None => {
                somar(nome.to_lowercase(), *uso);
                somar(caminho.clone(), *uso);
            }
        }
    }
    apps.iter()
        .map(|a| {
            let chaves = [a.id.to_lowercase(), a.alvo.clone(), format!("lnk:{}", a.nome.to_lowercase())];
            chaves.iter().filter(|c| !c.is_empty()).filter_map(|c| por_nome.get(c)).fold(Uso::default(), |a, b| Uso { vezes: a.vezes.max(b.vezes), quando: a.quando.max(b.quando) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, nome: &str, alvo: &str) -> App {
        App { id: id.into(), nome: nome.into(), alvo: alvo.into(), do_windows: false }
    }
    fn exemplo() -> Retrato {
        Retrato {
            apps: vec![app("ff", "Firefox", r"c:\ff.exe"), app("Calc_1!App", "Calculadora", ""), app("note", "Bloco de Notas", r"c:\note.exe"), app("steam", "Steam", r"c:\steam.exe"), app("disc", "Discord", r"c:\disc.exe")],
            uso: vec![Uso { vezes: 90, quando: 500 }, Uso { vezes: 3, quando: 900 }, Uso::default(), Uso { vezes: 40, quando: 700 }, Uso { vezes: 1, quando: 800 }],
        }
    }
    fn ids(v: &[App]) -> Vec<&str> {
        v.iter().map(|a| a.id.as_str()).collect()
    }
    fn nomes(v: &[Entrada]) -> Vec<&str> {
        v.iter().map(Entrada::nome).collect()
    }
    fn jogo(nome: &str, guardado: bool) -> Jogo {
        Jogo { alvo: nome.to_lowercase(), nome: nome.into(), guardado, ..Default::default() }
    }

    #[test]
    fn os_fixados_comecam_pela_barra_e_pelos_mais_usados() {
        let r = exemplo();
        let f = |aumid: &str, exe: &str, nome: &str| Fixado { atalho: "x.lnk".into(), exe: exe.into(), nome: nome.into(), aumid: aumid.into() };
        let barra = [f("", r"c:\steam.exe", "Steam"), f("calc_1!app", "", "Calculadora"), f("", r"c:\sumiu.exe", "Sumiu")];
        let mut e = Escolhas::default();
        let v = fixados(&r, &e, &barra);
        assert_eq!(ids(&v), ["steam", "Calc_1!App", "ff"]);
        // Mexeu num: a lista passa a ser a dela, e os da barra não voltam.
        e.trocar("Calc_1!App", &v);
        e.trocar("note", &v);
        assert_eq!(ids(&fixados(&r, &e, &barra)), ["steam", "ff", "note"]);
        // O que foi desinstalado some, e volta se voltar.
        e.trocar("nao-existe", &v);
        assert_eq!(ids(&fixados(&r, &e, &[])).len(), 3);
    }

    #[test]
    fn os_recentes_trazem_o_quick_resume_e_nao_repetem_os_fixados() {
        let r = exemplo();
        let mut e = Escolhas::default();
        let jogos = [jogo("Hytale", true), jogo("Celeste", false)];
        assert_eq!(nomes(&recentes(&r, &e, &[r.apps[3].clone()], &jogos, 6)), ["Hytale", "Calculadora", "Discord", "Firefox"]);
        // O aberto agora por aqui passa na frente, mesmo que o Windows não anote.
        e.abriu("note");
        assert_eq!(nomes(&recentes(&r, &e, &[], &jogos, 2)), ["Hytale", "Bloco de Notas"]);
        assert_eq!(nomes(&recentes(&r, &e, &[], &vec![jogo("A", true); 9], 6)).iter().filter(|n| **n == "A").count(), 3, "sobra lugar para os apps");
    }

    #[test]
    fn a_busca_acha_apps_e_jogos_uma_vez_so() {
        let r = exemplo();
        let e = Escolhas::default();
        let jogos = [jogo("Discord", false), jogo("Celeste", true)];
        assert_eq!(nomes(&buscar("bloco", &r, &e, &jogos)), ["Bloco de Notas"]);
        assert_eq!(nomes(&buscar("cele", &r, &e, &jogos)), ["Celeste"]);
        assert!(matches!(&buscar("disc", &r, &e, &jogos)[..], [Entrada::Jogo(_)]));
        assert!(buscar("  ", &r, &e, &jogos).is_empty());
        assert_eq!(nomes(&separar(&r, &[])[0]), ["Bloco de Notas", "Calculadora", "Discord", "Firefox", "Steam"]);
    }

    #[test]
    fn os_arquivos_vem_depois_e_sem_repetir_o_app() {
        let achado = |nome: &str, caminho: &str| crate::indice_arquivos::Achado { nome: nome.into(), caminho: caminho.into(), pasta: false };
        let mut v = buscar("fire", &exemplo(), &Escolhas::default(), &[]);
        por_arquivos(&mut v, &[achado("Firefox.LNK", r"C:\Menu\Firefox.LNK"), achado("FF.exe", r"C:\FF.exe"), achado("fire.txt", r"C:\fire.txt"), achado("é.l", r"C:\é.l")]);
        assert_eq!(nomes(&v), ["Firefox", "fire.txt", "é.l"]);
        assert_eq!((v[1].chave(), v[1].icone()), (r"arquivo|C:\fire.txt".into(), "app:*tipo*.txt".into()));
    }

    #[test]
    fn o_que_o_windows_anota_casa_com_o_app() {
        assert_eq!(destrocar("Puebzr"), "Chrome");
        let mut b = vec![0u8; 72];
        b[4] = 7;
        b[60..68].copy_from_slice(&((11_644_473_600u64 + 1000) * 10_000_000).to_le_bytes());
        let u = uso_do_valor(&b).unwrap();
        assert_eq!(u, Uso { vezes: 7, quando: 1000 });
        assert!(uso_do_valor(&b[..16]).is_none() && uso_do_valor(&[0; 72]).is_none());
        let outro = Uso { vezes: 2, quando: 2000 };
        let r = exemplo();
        let v = casar(&r.apps, &[("CALC_1!App".into(), "calc_1!app".into(), u), ("{X}\\ff.exe".into(), r"c:\ff.exe".into(), u), ("{Y}\\Firefox.lnk".into(), r"c:\menu\firefox.lnk".into(), outro)]);
        assert_eq!(v[0], Uso { vezes: 7, quando: 2000 });
        assert_eq!((v[1], v[2]), (u, Uso::default()));
    }

    #[test]
    fn manuais_e_desinstaladores_ficam_de_fora() {
        let v = vec![
            (app("a", "App", r"c:\a.exe"), false),
            (app("b", "Manual do App", r"c:\a.pdf"), false),
            (app("c", "Uninstall App", r"c:\u.exe"), false),
            (app("d", "Prompt do App", r"c:\a.exe"), true),
            (app("https://x", "Site", ""), false),
        ];
        let v = ficam(v);
        assert_eq!(ids(&v), ["a", "d"]);
        assert_eq!(v[1].alvo, "", "o atalho com argumentos não é o programa");
    }

    #[test]
    fn cada_app_na_sua_aba_e_na_sua_letra() {
        let windows = |nome: &str, alvo: &str| App { do_windows: true, ..app(nome, nome, alvo) };
        let r = Retrato {
            apps: vec![
                app("z", "Zoom", ""), app("e", "Écran", ""), app("3", "3DMark", ""), app("b", "Batman™ Arkham Knight", r"c:\b.exe"),
                app("g", "Git FAQs (Frequently Asked Questions)", ""), app("r", "Revo Uninstaller", ""), app("rh", "Revo Uninstaller Help", ""), app("d", "Documentação", ""),
                windows("Registry Editor", r"c:\windows\regedit.exe"), app("ex", "Explorador", r"c:\windows\explorer.exe"),
            ],
            uso: vec![],
        };
        let [apps, jogos, ferramentas] = separar(&r, &[jogo("Hytale", false), jogo("Batman: Arkham Knight", true)]);
        assert_eq!(nomes(&apps), ["3DMark", "Écran", "Explorador", "Revo Uninstaller", "Zoom"]);
        assert_eq!(nomes(&jogos), ["Batman: Arkham Knight", "Hytale"], "o jogo aparece uma vez só");
        assert_eq!(nomes(&ferramentas), ["Documentação", "Git FAQs (Frequently Asked Questions)", "Registry Editor", "Revo Uninstaller Help"]);
        assert_eq!(["Écran", "3DMark", "ça", "??NEO", "東方", ""].map(letra), ['E', '#', 'C', 'N', '#', '#']);
    }

    /// Só lê: a lista deste PC, com o tempo. `cargo test … -- --ignored apps_de_verdade --nocapture`
    #[test]
    #[ignore]
    fn apps_de_verdade() {
        crate::covers::init_com();
        let t = std::time::Instant::now();
        let apps = unsafe { instalados() }.unwrap();
        let lista = t.elapsed();
        let uso = casar(&apps, &unsafe { anotados() });
        println!("{} apps em {:.0} ms; o uso em {:.0} ms, de {} deles", apps.len(), lista.as_secs_f64() * 1e3, (t.elapsed() - lista).as_secs_f64() * 1e3, uso.iter().filter(|u| u.quando > 0).count());
        assert!(apps.len() > 20);
        let r = Retrato { apps, uso };
        let f = fixados(&r, &Escolhas::default(), &crate::barra_console::ler_fixados());
        let abas = separar(&r, &[]);
        println!("abas: {:?}\nferramentas: {:?}", abas.each_ref().map(Vec::len), nomes(&abas[2]));
        println!("fixados: {}; recentes: {}", f.len(), recentes(&r, &Escolhas::default(), &f, &[], 6).len());
        assert!(!f.is_empty());
    }
}

//! OS JOGOS INSTALADOS SEM ESPERAR POR ELES NA ABERTURA.
//!
//! A varredura já foi de 3 ms, e a tela esperava por ela. Deixou de ser: uma biblioteca da
//! Steam pode morar em outro PC, e aí cada manifesto é uma ida à rede. Medido com 65 jogos,
//! 38 deles num segundo PC: 200 a 300 ms, mais 100 ms pelas datas das pastas. E com o outro PC
//! desligado o Windows insiste por vários segundos antes de desistir.
//!
//! Então são duas metades, lidas em threads desde o primeiro instante do programa:
//! * AS DAQUI (a pasta de downloads, os clássicos, as outras lojas) são poucas e rápidas: a
//!   abertura espera por elas, que terminam muito antes da placa de vídeo. Mas uma pasta de jogos ou de
//!   ROMs também pode estar em outro PC, e com ele desligado eram 21 s em toda abertura: passado um
//!   segundo valem as da última vez, e o que faltar entra quando a leitura terminar.
//! * A STEAM vem da lista guardada na última vez, que é a mesma em quase toda abertura. A de
//!   verdade chega depois, pelo laço, e só mexe na grade se algo mudou.
//!
//! Sem lista guardada (a primeira vez), a abertura espera a de verdade por até um segundo, que
//! sobra para os discos daqui: a grade nasce certa. Uma biblioteca em outro PC desligado prende a
//! leitura por 21 s; aí os jogos da Steam entram quando ela terminar. As capturas e os testes
//! esperam sempre, para não dependerem da sorte.

use crate::installed::{self, Game};
use crate::library::{Library, Source};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// Um jogo e quando a pasta dele nasceu (segundos desde 1970; zero: não sei).
pub type Datado = (Game, u64);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Steam {
    pub jogos: Vec<Datado>,
    /// O `steamapps\common` de cada biblioteca (ver `game_roots`, em `main`).
    pub raizes: Vec<PathBuf>,
}

/// Quanto a abertura espera por uma leitura que não tem o que pôr no lugar, ou que devia ser rápida.
const PRIMEIRA_VEZ: std::time::Duration = std::time::Duration::from_secs(1);

pub struct Varredura {
    daqui: mpsc::Receiver<Vec<Datado>>,
    steam: mpsc::Receiver<Steam>,
    raiz: PathBuf,
}

/// A lista da Steam que ainda vem, e a que a tela está usando no lugar dela.
pub struct Pendente {
    steam: mpsc::Receiver<Steam>,
    pub usada: Steam,
}

/// O que a abertura sabe dos jogos, e o que ainda vem.
pub struct Abertura {
    pub steam: Steam,
    pub daqui: Vec<Datado>,
    pub steam_pendente: Option<Pendente>,
    /// Os daqui que não chegaram a tempo (ver `faltam`).
    pub daqui_pendente: Option<mpsc::Receiver<Vec<Datado>>>,
}

/// Uma pergunta ao disco com hora para acabar. `None`: não respondeu a tempo, e a thread fica com ela.
pub struct Pergunta<T>(mpsc::Receiver<T>, std::time::Instant);
impl<T: Send + 'static> Pergunta<T> {
    pub fn nova(f: impl FnOnce() -> T + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new().name("matrix-pergunta".into()).spawn(move || { let _ = tx.send(f()); });
        Self(rx, std::time::Instant::now() + PRIMEIRA_VEZ)
    }
    pub fn resposta(self) -> Option<T> {
        self.0.recv_timeout(self.1.saturating_duration_since(std::time::Instant::now())).ok()
    }
}

fn arquivo(raiz: &Path) -> PathBuf { raiz.join("instalados-steam.json") }
fn arquivo_daqui(raiz: &Path) -> PathBuf { raiz.join("instalados-daqui.json") }

/// Começa a ler. `raiz` é a pasta de dados do programa.
pub fn comecar(raiz: PathBuf) -> Varredura {
    let (tx, steam) = mpsc::channel();
    let guardar = raiz.clone();
    let _ = std::thread::Builder::new().name("matrix-steam-instalados".into()).spawn(move || {
        let s = ler_steam();
        // Primeiro a tela, depois o disco.
        let _ = tx.send(s.clone());
        crate::wake::notify();
        if guardada(&guardar).as_ref() != Some(&s) { gravar(&guardar, &s); }
    });
    let r = raiz.clone();
    let (tx, daqui) = mpsc::channel();
    let _ = std::thread::Builder::new().name("matrix-daqui-instalados".into()).spawn(move || {
        let pastas = crate::download::Prefs::ler(&r).pastas_de_jogos(&r);
        let v = datar(installed::daqui(&pastas));
        let _ = tx.send(v.clone());
        crate::wake::notify();
        if guardados_daqui(&r).as_ref() != Some(&v) { gravar_daqui(&r, &v); }
    });
    Varredura { daqui, steam, raiz }
}

impl Varredura {
    /// A lista da abertura. `esperar`: só a de verdade serve (capturas e testes).
    pub fn para_a_abertura(self, esperar: bool) -> Abertura {
        let Self { daqui, steam, raiz } = self;
        let (daqui, daqui_pendente) = if esperar { (daqui.recv().unwrap_or_default(), None) } else {
            match daqui.recv_timeout(PRIMEIRA_VEZ) {
                Ok(v) => (v, None),
                Err(mpsc::RecvTimeoutError::Timeout) => (guardados_daqui(&raiz).unwrap_or_default(), Some(daqui)),
                Err(mpsc::RecvTimeoutError::Disconnected) => Default::default(),
            }
        };
        let (steam, steam_pendente) = Self::da_steam(steam, &raiz, esperar);
        Abertura { steam, daqui, steam_pendente, daqui_pendente }
    }

    fn da_steam(steam: mpsc::Receiver<Steam>, raiz: &Path, esperar: bool) -> (Steam, Option<Pendente>) {
        if let Ok(s) = steam.try_recv() { return (s, None); }
        if !esperar {
            if let Some(usada) = guardada(raiz) {
                return (usada.clone(), Some(Pendente { steam, usada }));
            }
            match steam.recv_timeout(PRIMEIRA_VEZ) {
                Ok(s) => return (s, None),
                Err(mpsc::RecvTimeoutError::Timeout) => return (Steam::default(), Some(Pendente { steam, usada: Steam::default() })),
                // Sem a thread: lida aqui mesmo, abaixo.
                Err(mpsc::RecvTimeoutError::Disconnected) => {}
            }
        }
        // Sem a thread (o Windows não deu uma), a leitura acontece aqui mesmo.
        (steam.recv().unwrap_or_else(|_| ler_steam()), None)
    }
}

impl Pendente {
    /// `None`: ainda não chegou. `Some(None)`: chegou e é a mesma (ou não vem mais).
    pub fn chegou(&self) -> Option<Option<Steam>> {
        match self.steam.try_recv() {
            Ok(s) => Some((s != self.usada).then_some(s)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(None),
        }
    }
}

fn ler_steam() -> Steam {
    let bibliotecas = installed::steam_root().map(|r| installed::steam_libraries(&r)).unwrap_or_default();
    Steam { jogos: datar(installed::steam_games_em(&bibliotecas)), raizes: bibliotecas.into_iter().map(|l| l.join("common")).collect() }
}

fn datar(jogos: Vec<Game>) -> Vec<Datado> {
    let datas = installed::em_paralelo(&jogos, |g| {
        std::fs::metadata(&g.install_dir).and_then(|m| m.created()).ok()
            .and_then(|d| d.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
    });
    jogos.into_iter().zip(datas).collect()
}

/* ---------------- A lista guardada ---------------- */

const VERSAO: u32 = 1;

#[derive(serde::Serialize, serde::Deserialize)]
struct Guardada { versao: u32, raizes: Vec<PathBuf>, jogos: Vec<Linha> }
#[derive(serde::Serialize, serde::Deserialize)]
struct Linha { appid: u32, nome: String, pasta: PathBuf, criada: u64 }

/// `None`: não há, é de outra versão ou está estragada.
fn guardada(raiz: &Path) -> Option<Steam> {
    let g: Guardada = serde_json::from_slice(&crate::update_store::read_bounded(&arquivo(raiz), 4 * 1024 * 1024).ok()?).ok()?;
    (g.versao == VERSAO).then(|| Steam {
        jogos: g.jogos.into_iter().map(|l| (installed::jogo_da_steam(l.appid, l.nome, l.pasta), l.criada)).collect(),
        raizes: g.raizes,
    })
}

fn gravar(raiz: &Path, s: &Steam) {
    let g = Guardada {
        versao: VERSAO,
        raizes: s.raizes.clone(),
        jogos: s.jogos.iter().map(|(g, criada)| Linha { appid: g.app_id, nome: g.name.clone(), pasta: g.install_dir.clone(), criada: *criada }).collect(),
    };
    let Ok(texto) = serde_json::to_vec(&g) else { return };
    // Por um nome temporário: uma queda no meio não deixa a lista pela metade.
    let temporario = arquivo(raiz).with_extension("parcial");
    if std::fs::write(&temporario, texto).is_ok() { let _ = std::fs::rename(&temporario, arquivo(raiz)); }
}

/// Os daqui, como a última leitura os viu.
#[derive(serde::Serialize, serde::Deserialize)]
struct GuardadosDaqui { versao: u32, jogos: Vec<LinhaDaqui> }
#[derive(serde::Serialize, serde::Deserialize)]
struct LinhaDaqui { appid: u32, nome: String, alvo: String, capa: String, loja: u8, pasta: PathBuf, baixado_como: String, criada: u64 }

const LOJAS: [installed::Store; 3] = [installed::Store::Steam, installed::Store::Vitrine, installed::Store::Classics];

fn guardados_daqui(raiz: &Path) -> Option<Vec<Datado>> {
    let g: GuardadosDaqui = serde_json::from_slice(&crate::update_store::read_bounded(&arquivo_daqui(raiz), 32 * 1024 * 1024).ok()?).ok()?;
    if g.versao != VERSAO { return None; }
    g.jogos.into_iter().map(|l| Some((Game { app_id: l.appid, name: l.nome, target: l.alvo, cover_url: l.capa, store: *LOJAS.get(l.loja as usize)?, install_dir: l.pasta, baixado_como: l.baixado_como }, l.criada))).collect()
}

fn gravar_daqui(raiz: &Path, v: &[Datado]) {
    // Sem `..`: um campo novo no jogo não compila enquanto não for guardado aqui.
    let jogos = v.iter().cloned().map(|(Game { app_id, name, target, cover_url, store, install_dir, baixado_como }, criada)| LinhaDaqui {
        appid: app_id, nome: name, alvo: target, capa: cover_url, loja: LOJAS.iter().position(|l| *l == store).unwrap_or(0) as u8, pasta: install_dir, baixado_como, criada,
    }).collect();
    let Ok(texto) = serde_json::to_vec(&GuardadosDaqui { versao: VERSAO, jogos }) else { return };
    let temporario = arquivo_daqui(raiz).with_extension("parcial");
    if std::fs::write(&temporario, texto).is_ok() { let _ = std::fs::rename(&temporario, arquivo_daqui(raiz)); }
}

/* ---------------- Na biblioteca ---------------- */

/// Os que a leitura atrasada trouxe e a abertura não mostrou. Os que ela não achou ficam na tela: o PC
/// deles está desligado, e não é a pessoa que os apagou.
pub fn faltam(mostrados: &[Datado], chegaram: Vec<Datado>) -> Vec<Datado> {
    let ha: std::collections::HashSet<String> = mostrados.iter().map(|(g, _)| g.target.to_lowercase()).collect();
    chegaram.into_iter().filter(|(g, _)| !ha.contains(&g.target.to_lowercase())).collect()
}

/// Os últimos instalados, do mais novo ao mais velho, para a fila do tema Xbox. A pasta de um
/// clássico é a do emulador inteiro, e a data dela não diz nada.
pub fn ultimos(steam: &Steam, daqui: &[Datado]) -> Vec<String> {
    let mut v: Vec<&Datado> = steam.jogos.iter().chain(daqui)
        .filter(|(g, criada)| *criada > 0 && g.store != installed::Store::Classics && !g.target.is_empty()).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v.into_iter().take(24).map(|(g, _)| g.target.clone()).collect()
}

/// AS PASTAS DE JOGOS: um processo com executável dentro delas é jogo, mesmo aberto por fora
/// (pela Steam, por atalho). É o que deixa trazer a janela dele para a tela do console e não
/// tratá-lo como janela estranha. Cada biblioteca da Steam entra inteira (`steamapps\common`).
pub fn pastas_de_jogos(steam: &Steam, daqui: &[Datado]) -> Vec<PathBuf> {
    steam.jogos.iter().chain(daqui).map(|(g, _)| g.install_dir.clone()).chain(steam.raizes.iter().cloned())
        .filter(|dir| dir.components().count() > 2).collect()
}

/// A biblioteca com a lista de verdade no lugar da guardada: sai o que não está mais instalado,
/// entra o que faltava, e o resto fica como a pessoa já o vê (capa, favorito, horas).
pub fn acertar(lib: &Library, usada: &Steam, nova: &Steam) -> Library {
    let alvos = |s: &Steam| s.jogos.iter().map(|(g, _)| g.target.clone()).collect::<std::collections::HashSet<_>>();
    let (antes, agora) = (alvos(usada), alvos(nova));
    let entram: std::collections::HashSet<u64> = nova.jogos.iter().filter(|(g, _)| !antes.contains(&g.target)).map(|(g, _)| g.app_id as u64).collect();
    let mut saida = Library::default();
    for i in 0..lib.len() {
        if lib.source[i] == Source::Steam {
            let alvo = lib.target(i);
            // O que entra troca de lugar com o "instalar pela Steam" do mesmo jogo.
            if (antes.contains(alvo) && !agora.contains(alvo)) || (entram.contains(&lib.title_id[i]) && !agora.contains(alvo)) { continue; }
        }
        lib.copy_entry(i, &mut saida);
    }
    let presentes: std::collections::HashSet<String> = (0..saida.len()).map(|i| saida.target(i).to_owned()).collect();
    for (g, _) in nova.jogos.iter().filter(|(g, _)| !antes.contains(&g.target) && !presentes.contains(&g.target)) {
        let i = saida.push(&g.name, Source::Steam, 0, g.app_id as u64);
        saida.set_cover_key(i, &g.cover_url);
        saida.set_target(i, &g.target);
    }
    saida
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jogo(appid: u32, criada: u64) -> Datado {
        (installed::jogo_da_steam(appid, format!("Jogo {appid}"), PathBuf::from(format!(r"C:\Steam\steamapps\common\Jogo {appid}"))), criada)
    }
    fn steam(jogos: &[u32]) -> Steam {
        Steam { jogos: jogos.iter().map(|&a| jogo(a, a as u64)).collect(), raizes: vec![r"C:\Steam\steamapps\common".into()] }
    }
    fn na_biblioteca(s: &Steam) -> Library {
        let mut l = Library::default();
        for (g, _) in &s.jogos {
            let i = l.push(&g.name, Source::Steam, 0, g.app_id as u64);
            l.set_target(i, &g.target);
        }
        l
    }
    fn alvos(l: &Library) -> Vec<String> { (0..l.len()).map(|i| l.target(i).to_owned()).collect() }

    #[test]
    fn a_lista_guardada_volta_igual_e_a_estragada_nao_conta() {
        let dir = std::env::temp_dir().join(format!("matrix-guardada-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(guardada(&dir), None);
        let s = steam(&[10, 20]);
        gravar(&dir, &s);
        assert_eq!(guardada(&dir), Some(s));
        std::fs::write(arquivo(&dir), b"{\"versao\":1,\"jog").unwrap();
        assert_eq!(guardada(&dir), None);
        std::fs::write(arquivo(&dir), b"{\"versao\":99,\"raizes\":[],\"jogos\":[]}").unwrap();
        assert_eq!(guardada(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn varredura(raiz: &Path, daqui: Vec<Datado>) -> (mpsc::Sender<Steam>, Varredura) {
        let (tx, rx) = mpsc::channel();
        let (td, rd) = mpsc::channel();
        td.send(daqui).unwrap();
        (tx, Varredura { daqui: rd, steam: rx, raiz: raiz.into() })
    }

    #[test]
    fn a_pasta_que_nao_responde_nao_segura_a_abertura() {
        let dir = std::env::temp_dir().join(format!("matrix-daqui-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let baixado = |n: u32, loja| (Game { app_id: 0, name: format!("Baixado {n}"), target: format!(r"\\192.0.2.1\jogos\{n}.exe"), cover_url: "capa".into(), store: loja, install_dir: r"\\192.0.2.1\jogos".into(), baixado_como: "Outro nome".into() }, n as u64);
        let antes = vec![baixado(1, installed::Store::Vitrine), baixado(2, installed::Store::Classics)];
        gravar_daqui(&dir, &antes);
        gravar(&dir, &steam(&[10]));
        assert_eq!(guardados_daqui(&dir).as_ref(), Some(&antes), "volta igual, com a loja e o nome");
        let ((_ts, steam_rx), (td, rd)) = (mpsc::channel(), mpsc::channel());
        let t = std::time::Instant::now();
        let a = Varredura { daqui: rd, steam: steam_rx, raiz: dir.clone() }.para_a_abertura(false);
        assert!(t.elapsed() < PRIMEIRA_VEZ * 3, "esperou a rede: {:?}", t.elapsed());
        assert_eq!((&a.daqui, &a.steam), (&antes, &steam(&[10])), "os da última vez");
        // A leitura termina: só entra o que faltava, e o do PC desligado continua.
        td.send(vec![baixado(2, installed::Store::Classics), baixado(3, installed::Store::Vitrine)]).unwrap();
        let chegou = a.daqui_pendente.unwrap().try_recv().unwrap();
        assert_eq!(faltam(&a.daqui, chegou), [baixado(3, installed::Store::Vitrine)]);
        // Estragada ou de outra versão não conta.
        std::fs::write(arquivo_daqui(&dir), b"{\"versao\":1,\"jog").unwrap();
        assert_eq!(guardados_daqui(&dir), None);
        std::fs::write(arquivo_daqui(&dir), b"{\"versao\":99,\"jogos\":[]}").unwrap();
        assert_eq!(guardados_daqui(&dir), None);
        assert_eq!(Pergunta::nova(|| 7).resposta(), Some(7));
        let t = std::time::Instant::now();
        assert_eq!(Pergunta::nova(|| std::thread::sleep(PRIMEIRA_VEZ * 5)).resposta(), None);
        assert!(t.elapsed() < PRIMEIRA_VEZ * 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_abertura_so_espera_a_steam_quando_nao_ha_lista_guardada() {
        let dir = std::env::temp_dir().join(format!("matrix-abertura-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Sem lista guardada: espera a de verdade.
        let (tx, v) = varredura(&dir, vec![jogo(1, 1)]);
        let envia = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(50)); tx.send(steam(&[10])).unwrap(); });
        let Abertura { steam: s, daqui, steam_pendente: pendente, .. } = v.para_a_abertura(false);
        envia.join().unwrap();
        assert_eq!((s, daqui.len(), pendente.is_none()), (steam(&[10]), 1, true));
        // Sem lista e com uma biblioteca que não responde: abre sem os da Steam, e eles entram depois.
        let (tx, v) = varredura(&dir, vec![jogo(1, 1)]);
        let t = std::time::Instant::now();
        let Abertura { steam: s, daqui, steam_pendente: pendente, .. } = v.para_a_abertura(false);
        assert!(t.elapsed() < PRIMEIRA_VEZ * 3, "esperou a rede: {:?}", t.elapsed());
        assert_eq!((s, daqui.len()), (Steam::default(), 1));
        let pendente = pendente.unwrap();
        assert!(pendente.chegou().is_none());
        tx.send(steam(&[10, 20])).unwrap();
        let nova = pendente.chegou().unwrap().unwrap();
        assert_eq!(alvos(&acertar(&Library::default(), &pendente.usada, &nova)), alvos(&na_biblioteca(&steam(&[10, 20]))));
        // As capturas e os testes esperam a de verdade, demore o que for.
        let (tx, v) = varredura(&dir, vec![]);
        let envia = std::thread::spawn(move || { std::thread::sleep(PRIMEIRA_VEZ + std::time::Duration::from_millis(200)); tx.send(steam(&[10])).unwrap(); });
        let Abertura { steam: s, steam_pendente: pendente, .. } = v.para_a_abertura(true);
        envia.join().unwrap();
        assert_eq!((s, pendente.is_none()), (steam(&[10]), true));
        // Com lista guardada e a Steam que não responde: a guardada, na hora.
        gravar(&dir, &steam(&[10, 20]));
        let (tx, v) = varredura(&dir, vec![]);
        let Abertura { steam: s, steam_pendente: pendente, .. } = v.para_a_abertura(false);
        let pendente = pendente.unwrap();
        assert_eq!(s, steam(&[10, 20]));
        assert!(pendente.chegou().is_none());
        tx.send(steam(&[10])).unwrap();
        assert_eq!(pendente.chegou(), Some(Some(steam(&[10]))));
        // Chegou igual: nada a mudar.
        let (tx, v) = varredura(&dir, vec![]);
        let pendente = v.para_a_abertura(false).steam_pendente.unwrap();
        tx.send(steam(&[10, 20])).unwrap();
        assert_eq!(pendente.chegou(), Some(None));
        // Já chegou antes de a tela precisar: vale a de verdade.
        let (tx, v) = varredura(&dir, vec![]);
        tx.send(steam(&[30])).unwrap();
        let Abertura { steam: s, steam_pendente: pendente, .. } = v.para_a_abertura(false);
        assert!(s == steam(&[30]) && pendente.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_biblioteca_e_acertada_sem_perder_o_que_a_pessoa_ja_tem() {
        let (usada, nova) = (steam(&[10, 20]), steam(&[20, 30, 40]));
        let mut lib = na_biblioteca(&usada);
        lib.favorite[1] = true;
        lib.cover[1] = 7;
        let local = lib.push("Local", Source::Local, 0, 0);
        lib.set_target(local, r"C:\Jogos\a.exe");
        // O 30 aparecia como comprado e não instalado.
        let comprado = lib.push("Jogo 30", Source::Steam, 0, 30);
        lib.set_target(comprado, &format!("{}30", crate::steam_loja::PREFIXO));
        let depois = acertar(&lib, &usada, &nova);
        assert_eq!(alvos(&depois), ["steam://rungameid/20", r"C:\Jogos\a.exe", "steam://rungameid/30", "steam://rungameid/40"]);
        assert!(depois.favorite[0] && depois.cover[0] == 7);
        // De novo, com a mesma lista: não repete ninguém.
        assert_eq!(alvos(&acertar(&depois, &nova, &nova)), alvos(&depois));
    }

    #[test]
    fn os_ultimos_instalados_vem_pela_data_e_sem_os_classicos() {
        let mut rom = jogo(99, 1000);
        rom.0.store = installed::Store::Classics;
        let s = Steam { jogos: vec![jogo(10, 5), jogo(20, 0), jogo(30, 9)], raizes: vec![] };
        assert_eq!(ultimos(&s, &[rom, jogo(40, 7)]), ["steam://rungameid/30", "steam://rungameid/40", "steam://rungameid/10"]);
    }
}

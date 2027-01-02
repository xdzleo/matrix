//! O G DO XBOX NOS JOGOS DA STEAM. Quem existe nas duas lojas mostra, em cada conquista da Steam, quanto ela vale no
//! Xbox. SÓ LÊ, e só quando é mesmo o mesmo jogo (ver `xbox::casar_o_g`): sem versão no Xbox, nada aparece.
//!
//! O que foi achado fica no disco (`g-da-steam.json`): da segunda vez a ficha já abre com ele, também sem rede.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// O nome da conquista, normalizado → (o G, quantos por cento têm; negativo: não se sabe).
pub type Mapa = HashMap<String, (u32, f32)>;

#[derive(Clone, Default, Serialize, Deserialize)]
struct Guardado { dia: u64, g: Mapa }

/// O jogo sem par é procurado de novo depois disto; o que tem, também: conquista nova ganha o G dela.
const DE_NOVO: u64 = 7;
static VEZ: Mutex<()> = Mutex::new(());

fn hoje() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) }
fn arquivo() -> PathBuf { crate::sources::Catalogue::open().root().join("g-da-steam.json") }
fn ler(f: &Path) -> HashMap<u32, Guardado> { std::fs::read(f).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
fn guardar(f: &Path, appid: u32, g: &Mapa, dia: u64) {
    let _vez = VEZ.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut todos = ler(f);
    todos.insert(appid, Guardado { dia, g: g.clone() });
    if let Ok(b) = serde_json::to_vec(&todos) { let _ = crate::update_store::atomic(f, &b); }
}

/// O que já se sabe, e se ainda vale por hoje.
fn sabido(f: &Path, appid: u32, dia: u64) -> (Option<Mapa>, bool) {
    match ler(f).remove(&appid) { Some(g) => (Some(g.g), dia.saturating_sub(g.dia) < DE_NOVO), None => (None, false) }
}

/// `mostrar` recebe o guardado na hora e, se for o caso, o novo depois.
pub async fn buscar(conta: Option<(Arc<xau_core::xbox::XboxClient>, String)>, appid: u32, nome: &str, titulo: Option<u64>, mostrar: impl Fn(Mapa)) {
    let (antes, vale) = sabido(&arquivo(), appid, hoje());
    if let Some(g) = antes { mostrar(g); }
    if vale { return; }
    let Some((client, xuid)) = conta else { return };
    // Falha não se guarda: só o que o Xbox respondeu.
    if let Some(g) = crate::xbox::g_de_um_jogo(&client, &xuid, appid, nome, titulo).await {
        guardar(&arquivo(), appid, &g, hoje());
        mostrar(g);
    }
}

/// Põe o G nas linhas da Steam. `false`: nenhuma tem.
pub fn por(linhas: &mut [crate::layout::AchievementRow], g: &Mapa) -> bool {
    let mut algum = false;
    for l in linhas {
        if let Some((gs, pct)) = g.get(&crate::steam_account::normalize_achievement(&l.name)) {
            l.gamerscore = *gs;
            if *pct >= 0.0 { l.raridade = Some(*pct); }
            algum |= *gs > 0;
        }
    }
    algum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarda_e_vence() {
        let f = std::env::temp_dir().join(format!("vitrine-g-da-steam-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&f);
        assert!(matches!(sabido(&f, 620, 100), (None, false)));
        guardar(&f, 620, &Mapa::from([("a".into(), (15, 3.5))]), 100);
        guardar(&f, 223850, &Mapa::new(), 100);
        assert_eq!(sabido(&f, 620, 106), (Some(Mapa::from([("a".into(), (15, 3.5))])), true));
        assert_eq!(sabido(&f, 223850, 107), (Some(Mapa::new()), false), "sem par: procura de novo");
        let _ = std::fs::remove_file(&f);
    }

    #[test]
    fn so_a_linha_com_par_ganha_o_g() {
        let linha = |name: &str| crate::layout::AchievementRow { name: name.into(), description: String::new(), unlocked: true, unlocked_on: String::new(),
            gamerscore: 0, secret: false, icon_url: String::new(), icon: -1, raridade: None };
        let mut v = [linha("Primeira Vitória!"), linha("Só na Steam")];
        let g = Mapa::from([(crate::steam_account::normalize_achievement("Primeira vitória"), (20, -1.0))]);
        assert!(por(&mut v, &g));
        assert_eq!((v[0].gamerscore, v[0].raridade, v[1].gamerscore), (20, None, 0));
        assert!(!por(&mut v, &Mapa::new()));
    }
}

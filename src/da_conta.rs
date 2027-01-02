//! O JOGO DO CATÁLOGO QUE A PESSOA JÁ TEM na conta Steam ou na da Microsoft: o menu "Baixar" o oferece direto da loja,
//! antes das fontes. O endereço da opção é o alvo do jogo na biblioteca (`steam-loja:620`, `xbox-loja:9NBL…`), e quem
//! baixa é o mesmo caminho da aba da loja.
use crate::layout::CatalogueOption;
use crate::{steam_loja, xbox_loja};

/// As opções da conta para este título. `instalavel` diz se o alvo está na biblioteca e ainda não foi baixado.
pub fn opcoes(appid: u32, titulo: &str, steam: &[steam_loja::Jogo], xbox: &[xbox_loja::Produto], instalavel: impl Fn(&str) -> bool) -> Vec<CatalogueOption> {
    let opcao = |source: &str, title: &str, uri: String| CatalogueOption { source: source.into(), title: title.into(), uri, ..Default::default() };
    let da_steam = steam.iter().find(|j| appid != 0 && j.appid == appid)
        .or_else(|| steam.iter().find(|j| appid == 0 && crate::steam::mesmo_jogo(titulo, &j.titulo)))
        .map(|j| opcao("Steam", if j.familia { "Da sua família Steam · versão oficial" } else { "Na sua conta · versão oficial" }, format!("{}{}", steam_loja::PREFIXO, j.appid)));
    // O comprado antes do que é só do Game Pass.
    let do_xbox = xbox.iter().filter(|p| crate::steam::mesmo_jogo(titulo, &p.titulo)).min_by_key(|p| p.game_pass)
        .map(|p| opcao("Xbox", if p.game_pass { "No seu Game Pass · versão oficial" } else { "Na sua conta · versão oficial" }, format!("{}{}", xbox_loja::PREFIXO, p.id)));
    da_steam.into_iter().chain(do_xbox).filter(|o| instalavel(&o.uri)).collect()
}

/// A loja de uma opção destas: (nome, quem baixa, onde fica).
pub fn loja(uri: &str) -> Option<(&'static str, &'static str, &'static str)> {
    if uri.starts_with(steam_loja::PREFIXO) { return Some(("Steam", "A Steam baixa e instala", "Na biblioteca da Steam")); }
    uri.starts_with(xbox_loja::PREFIXO).then_some(("Xbox", "A Loja do Windows baixa e instala", "Na pasta XboxGames"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_o_jogo_que_a_pessoa_tem() {
        let j = |appid, titulo: &str, familia| steam_loja::Jogo { appid, titulo: titulo.into(), familia };
        let p = |id: &str, titulo: &str, game_pass| xbox_loja::Produto { id: id.into(), titulo: titulo.into(), game_pass, ..Default::default() };
        let steam = [j(620, "Portal 2", false), j(310560, "DiRT Rally", true)];
        let xbox = [p("PASS", "Portal 2", true), p("MEU", "Portal 2", false), p("OUTRO", "DiRT Rally 2.0", false)];
        let uris = |appid, titulo: &str| opcoes(appid, titulo, &steam, &xbox, |_| true).into_iter().map(|o| o.uri).collect::<Vec<_>>();
        assert_eq!(uris(620, "Portal 2"), ["steam-loja:620", "xbox-loja:MEU"]);
        // O 2.0 é outro jogo; e com número da Steam, o nome não vale.
        assert_eq!(uris(0, "DiRT Rally"), ["steam-loja:310560"]);
        assert_eq!(uris(999, "DiRT Rally"), Vec::<String>::new());
        assert!(opcoes(620, "Portal 2", &steam, &xbox, |_| false).is_empty(), "já instalado ou fora da biblioteca");
        assert!(opcoes(620, "Portal 2", &steam, &xbox, |_| true).iter().all(|o| loja(&o.uri).is_some() && !crate::queue::debrid_serve(&o.uri)));
        assert!(loja("magnet:?xt=urn").is_none());
    }
}

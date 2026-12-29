//! O CATÁLOGO MONTADO FORA DA TELA. Com 242 MB de fontes, a chegada do catálogo parava o
//! desenho por 584 ms (medido): 398 passando o nome de cada download para minúsculas, 147
//! copiando cada título e procurando a capa dele, 24 pondo tudo em ordem. Quem publica o
//! catálogo é uma linha ao fundo; ela entrega isto pronto, e a tela só emenda.
use crate::opcoes::PorEndereco;
use crate::{library, recomp, sources};
use std::sync::{Arc, Mutex};

/// Do ajudante para a tela, uma vez: quem recebe fica com ele, e nada sobra em dobro na memória.
#[derive(Default)]
pub struct Entrega(Mutex<Option<Pronto>>);

impl Entrega {
    pub fn com(pronto: Pronto) -> Self { Self(Mutex::new(Some(pronto))) }
    pub fn tirar(&self) -> Option<Pronto> { self.0.lock().unwrap_or_else(|e| e.into_inner()).take() }
    pub fn vazia(&self) -> bool { self.0.lock().unwrap_or_else(|e| e.into_inner()).is_none() }
}

impl std::fmt::Debug for Entrega {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(if self.vazia() { "Entrega(vazia)" } else { "Entrega(cheia)" }) }
}

/// O que diz à tela que o catálogo é outro. O número de jogos não basta: quando a busca da
/// loja acha um, ele ganha capa e o total continua igual.
pub fn assinatura(titulos: &[sources::Entry]) -> (usize, usize) {
    (titulos.len(), titulos.iter().filter(|e| !e.cover_url.is_empty()).count())
}

#[derive(Default)]
pub struct Pronto {
    pub titulos: Arc<Vec<sources::Entry>>,
    /// Os nomes das opções, para a aba Recomp achar a cópia de um port.
    pub nomes: recomp::Fontes,
    por_uri: PorEndereco,
    /// Vai embora depois de emendada: a tela tem a dela.
    pub peca: Option<Peca>,
}

/// Os jogos do catálogo como entram na biblioteca da tela.
pub struct Peca {
    pub lib: library::Library,
    /// `lib` em ordem de nome.
    pub ordem: Vec<u32>,
    /// O nome do arquivo da capa de cada um; vazio em quem não tem.
    pub capas: Vec<String>,
}

impl Pronto {
    pub fn novo(titulos: Arc<Vec<sources::Entry>>) -> Self {
        // Três contas que não dependem uma da outra: lado a lado, o tempo é o da maior.
        let (nomes, por_uri, peca) = std::thread::scope(|s| {
            let nomes = s.spawn(|| { crate::prioridade::abaixo_da_tela(); recomp::Fontes::novo(&titulos) });
            let por_uri = s.spawn(|| { crate::prioridade::abaixo_da_tela(); PorEndereco::novo(titulos.iter().map(|e| &e.options)) });
            let peca = Peca::nova(&titulos);
            (nomes.join().unwrap(), por_uri.join().unwrap(), peca)
        });
        Self { nomes, por_uri, peca: Some(peca), titulos }
    }

    /// O jogo do catálogo cuja primeira opção é este endereço. Repetido, vale o último.
    pub fn posicao(&self, uri: &str) -> Option<u32> { self.por_uri.get(uri) }
}

impl Peca {
    pub fn nova(titulos: &[sources::Entry]) -> Self {
        let mut lib = library::Library::default();
        for e in titulos {
            let i = lib.push(&e.title, library::Source::Catalogue, 0, 0);
            lib.plataforma[i] = e.console();
            // Só o de PC: é por este número que vêm o preço da Steam e as listas do Catálogo.
            if e.de_pc() { lib.appid[i] = e.appid; }
            lib.set_cover_key(i, &e.cover_url);
            lib.set_target(i, &e.uri());
            if e.juntado { let outros = crate::mesmo_classico::outros_nomes(e); if !outros.is_empty() { lib.por_outros_nomes(i, &outros); } }
        }
        let capas = titulos.iter().map(|e| if e.cover_url.is_empty() { String::new() } else { crate::covers::Cache::file_name(&e.cover_url) }).collect();
        Self { ordem: lib.sorted_by_title(), lib, capas }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jogo((title, uri, platform): (&str, &str, &str), options: crate::opcoes::Opcoes) -> sources::Entry {
        sources::Entry { title: title.into(), options, platform: platform.into(), cover_url: format!("https://x/{title}"), appid: 7, ..Default::default() }
    }

    /// A biblioteca emendada é a mesma que a tela montava título por título, na mesma ordem.
    #[test]
    fn a_biblioteca_emendada_e_a_de_antes() {
        let jogos = [("zelda", "u1", "ns"), ("Árvore", "u2", ""), ("Doom", "u3", ""), ("doom", "u4", "ps2"), ("ABZÛ", "u3", "")];
        let opcoes = crate::opcoes::varios_de_teste(&jogos.each_ref().map(|j| [("F", j.0, j.1)]).each_ref().map(|o| &o[..]));
        let titulos: Vec<_> = jogos.into_iter().zip(opcoes).map(|(j, o)| jogo(j, o)).collect();
        let mut antes = library::Library::default();
        for (t, m) in [("Doom", 5), ("abzÛ", 9), ("Zelda", 1)] {
            let i = antes.push(t, library::Source::Steam, m, m as u64);
            antes.set_target(i, t);
            antes.set_cover_key(i, "instalado");
        }
        let mut agora = library::Library::default();
        for i in 0..antes.len() { antes.copy_entry(i, &mut agora); }
        let base = antes.len();
        for e in &titulos {
            let i = antes.push(&e.title, library::Source::Catalogue, 0, 0);
            antes.plataforma[i] = library::console_do_codigo(&e.platform);
            if e.de_pc() { antes.appid[i] = e.appid; }
            antes.set_cover_key(i, &e.cover_url);
            antes.set_target(i, &e.uri());
        }
        let entrega = Entrega::com(Pronto::novo(Arc::new(titulos.to_vec())));
        let mut pronto = entrega.tirar().unwrap();
        assert!(entrega.vazia());
        let peca = pronto.peca.take().unwrap();
        agora.emendar(&peca.lib);
        assert_eq!(agora.len(), antes.len());
        for i in 0..antes.len() {
            assert_eq!((agora.title(i), agora.target(i), agora.cover_key(i)), (antes.title(i), antes.target(i), antes.cover_key(i)));
            assert_eq!((agora.source[i], agora.minutes[i], agora.title_id[i], agora.appid[i], agora.plataforma[i]), (antes.source[i], antes.minutes[i], antes.title_id[i], antes.appid[i], antes.plataforma[i]));
            assert_eq!((agora.cover[i], agora.baixando[i], agora.peso[i], agora.selo[i]), (antes.cover[i], antes.baixando[i], antes.peso[i], antes.selo[i]));
        }
        assert_eq!(agora.ordem_emendada(base, &peca.ordem), antes.sorted_by_title());
        // O endereço repetido vale para o último, como antes.
        assert_eq!((pronto.posicao("u3"), pronto.posicao("u1"), pronto.posicao("u9")), (Some(4), Some(0), None));
    }
}

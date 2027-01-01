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
        let ordem = lib.sorted_by_title();
        lib.dar_postos(&ordem);
        lib.dar_chaves();
        Self { ordem, lib, capas }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jogo((title, uri, platform): (&str, &str, &str), options: crate::opcoes::Opcoes) -> sources::Entry {
        sources::Entry { title: title.into(), options, platform: platform.into(), cover_url: format!("https://x/{title}"), appid: 7, ..Default::default() }
    }

    /// Tudo o que se pode perguntar de um jogo é igual nas duas.
    fn iguais(a: &library::Library, b: &library::Library) {
        assert_eq!(a.len(), b.len());
        for i in 0..a.len() {
            let t = |l: &library::Library| (l.title(i).to_string(), l.cover_key(i).to_string(), l.target(i).to_string(), l.outros_nomes(i).to_string());
            assert_eq!(t(a), t(b), "{i}");
            let n = |l: &library::Library| (l.source[i], l.minutes[i], l.last_played[i], l.favorite[i], l.unlocked[i], l.total[i], l.title_id[i], l.cover[i], l.baixando[i], l.plataforma[i]);
            assert_eq!(n(a), n(b), "{i}");
            assert!(a.completion[i] == b.completion[i] && (a.appid[i], a.peso[i], a.selo[i]) == (b.appid[i], b.peso[i], b.selo[i]), "{i}");
        }
    }

    /// Copiar juntos é o mesmo que um por um, com textos trocados de lugar, vazios e outros nomes no meio.
    #[test]
    fn copiar_os_que_ficam_e_o_mesmo_que_um_por_um() {
        let mut n = 0x9876_5432u32;
        let mut sorte = |ate: u32| { n ^= n << 13; n ^= n >> 17; n ^= n << 5; n % ate };
        for caso in 0..200 {
            let mut lib = library::Library::default();
            for k in 0..[0, 1, 5, 60][caso % 4] {
                let i = lib.push(["Ação", "", "zelda", "Doom 3"][sorte(4) as usize], [library::Source::Catalogue, library::Source::Steam, library::Source::Classics][sorte(3) as usize], sorte(99), k as u64);
                if sorte(3) > 0 { lib.set_target(i, &format!("alvo é {k}")); }
                if sorte(3) > 0 { lib.set_cover_key(i, &format!("capa {k}")); }
                if sorte(4) == 0 { lib.por_outros_nomes(i, &format!("outro {k}")); }
                (lib.favorite[i], lib.last_played[i], lib.peso[i], lib.selo[i], lib.baixando[i]) = (sorte(2) == 0, k as _, sorte(9) as _, sorte(9) as _, sorte(200) as u8);
            }
            // Mudados depois: o texto novo fica no fim, fora da fila dos vizinhos.
            for _ in 0..sorte(6).min(lib.len() as u32) { let i = sorte(lib.len() as u32) as usize; lib.set_target(i, "mudou"); let j = sorte(lib.len() as u32) as usize; lib.set_cover_key(j, ""); }
            let quem: Vec<bool> = (0..lib.len()).map(|_| sorte(4) > 0).collect();
            let (mut a, mut b) = (library::Library::default(), library::Library::default());
            for l in [&mut a, &mut b] { let i = l.push("já estava", library::Source::Steam, 1, 1); l.set_target(i, "x"); }
            for i in (0..lib.len()).filter(|&i| quem[i]) { lib.copy_entry(i, &mut a); }
            lib.copiar_os(&mut b, |i| quem[i]);
            iguais(&a, &b);
            assert_eq!(a.sorted_by_title(), b.sorted_by_title());
        }
    }

    /// A ordem nova é a de antes, em listas de todo jeito, com parte vinda de um catálogo que já sabe a ordem.
    #[test]
    fn a_ordem_e_a_de_antes_em_qualquer_lista() {
        let mut n = 0x1234_5678u32;
        let mut sorte = |ate: u32| { n ^= n << 13; n ^= n >> 17; n ^= n << 5; n % ate };
        let nomes = ["a", "A", "ab", "AB ", "Árvore", "árvore", "zelda", "Zelda II", "zelda ii", "", "1942", "_x", "[x", "Éden", "b", "Ω", "ab\u{301}"];
        for caso in 0..400 {
            let quantos = [0, 1, 2, 3, 40, 300][caso % 6];
            let mut v: Vec<String> = (0..quantos).map(|_| format!("{}{}", nomes[sorte(nomes.len() as u32) as usize], ["", " 2", "x"][sorte(3) as usize])).collect();
            if caso % 3 > 0 { v.sort_by_cached_key(|t| t.to_lowercase()); }
            if caso % 3 == 2 { for _ in 0..3.min(quantos) { let (a, b) = (sorte(quantos as u32) as usize, sorte(quantos as u32) as usize); v.swap(a, b); } }
            if caso % 7 == 0 { v.reverse(); }
            let mut cat = library::Library::default();
            for t in &v { cat.push(t, library::Source::Catalogue, 0, 0); }
            let ordem = cat.sorted_by_title();
            assert_eq!(ordem, cat.ordenar_tudo());
            cat.dar_postos(&ordem);
            let mut lib = library::Library::default();
            for _ in 0..sorte(5) { lib.push(nomes[sorte(nomes.len() as u32) as usize], library::Source::Steam, 0, 0); }
            let fura = sorte(4) + 1;
            cat.copiar_os(&mut lib, |i| i as u32 % 5 != fura);
            for _ in 0..sorte(5) { lib.push(nomes[sorte(nomes.len() as u32) as usize], library::Source::Local, 0, 0); }
            assert_eq!(lib.sorted_by_title(), lib.ordenar_tudo(), "{v:?}");
            // Dois catálogos juntos: um não sabe a ordem do outro.
            lib.emendar(&cat);
            assert_eq!(lib.sorted_by_title(), lib.ordenar_tudo(), "{v:?}");
        }
    }

    /// Os clássicos que já estão no catálogo são os mesmos com e sem as contas guardadas.
    #[test]
    fn os_classicos_casam_igual_com_as_chaves_guardadas() {
        let mut n = 0x5151_7777u32;
        let mut sorte = |ate: usize| { n ^= n << 13; n ^= n >> 17; n ^= n << 5; n as usize % ate };
        let nomes = ["The Legend of Zelda", "Legend of Zelda, The", "Final Fantasy VI", "Final Fantasy 6", "VI", "Pokémon", "Pokemon", "Doom", "DOOM II", "Тачки 2", "An American Tail", "Street Fighter II", "Street Fighter 2 Edition", ""];
        let mut pares = 0;
        for _ in 0..400 {
            let mut cat = library::Library::default();
            for k in 0..sorte(40) {
                let i = cat.push(nomes[sorte(nomes.len())], library::Source::Catalogue, 0, 0);
                cat.plataforma[i] = ["SNES", "PlayStation 2", ""][sorte(3)];
                if sorte(4) == 0 { cat.por_outros_nomes(i, nomes[sorte(nomes.len())]); }
                cat.set_target(i, &k.to_string());
            }
            let mut com = library::Library::default();
            for _ in 0..sorte(6) {
                let i = com.push(nomes[sorte(nomes.len())], library::Source::Classics, 0, 0);
                com.plataforma[i] = ["SNES", "PlayStation 2"][sorte(2)];
            }
            let mut sem = library::Library::default();
            com.copiar_os(&mut sem, |_| true);
            sem.emendar(&cat);
            cat.dar_chaves();
            com.copiar_os(&mut library::Library::default(), |_| true);
            com.emendar(&cat);
            assert_eq!(com.ja_nos_classicos(), sem.ja_nos_classicos());
            pares += com.ja_nos_classicos().len();
        }
        assert!(pares > 100, "{pares}");
    }

    thread_local!(static SO: std::cell::Cell<f64> = const { std::cell::Cell::new(0.) });

    /// `VITRINE_PERFIL`: uma pasta com a cópia do `catalogo-pronto.bin`.
    #[test]
    #[ignore = "VITRINE_PERFIL"]
    fn medir_a_tela_com_o_catalogo_inteiro() {
        let raiz = std::path::PathBuf::from(std::env::var_os("VITRINE_PERFIL").unwrap());
        let b = std::fs::read(raiz.join("catalogo-pronto.bin")).unwrap();
        let n = u64::from_le_bytes(b[8..16].try_into().unwrap()) as usize;
        let (_, titulos) = crate::catalogo_guardado::ler(&raiz, std::str::from_utf8(&b[16..16 + n]).unwrap()).unwrap();
        let peca = Peca::nova(&titulos);
        for _ in 0..3 {
            let mut so = library::Library::default();
            peca.lib.copiar_os(&mut so, |_| true);
            let t = std::time::Instant::now();
            so.dar_chaves();
            println!("MEDIDA dar as chaves, ao fundo, uma vez por catálogo: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        }
        let mut lib = library::Library::default();
        for i in 0..60 { lib.push(["Hades", "Portal 2", "Celeste", "zzz", "Ábzu"][i % 5], library::Source::Steam, 0, 0); }
        lib.emendar(&peca.lib);
        let medir = |nome: &str, f: &mut dyn FnMut()| {
            let mut v: Vec<f64> = (0..11).map(|_| { let t = std::time::Instant::now(); f(); t.elapsed().as_secs_f64() * 1e3 }).collect();
            v.sort_by(f64::total_cmp);
            println!("MEDIDA {nome:<46} mediana {:>7.2}  pior {:>7.2} ms", v[5], v[10]);
        };
        println!("{} na lista", lib.len());
        assert!(lib.sorted_by_title() == lib.ordenar_tudo());
        medir("ordem, antes", &mut || drop(std::hint::black_box(lib.ordenar_tudo())));
        medir("ordem, agora", &mut || drop(std::hint::black_box(lib.sorted_by_title())));
        let order = lib.sorted_by_title();
        for (q, fonte) in [("", None), ("", Some(library::Source::Catalogue)), ("z", Some(library::Source::Catalogue)), ("zelda", Some(library::Source::Catalogue)), ("", Some(library::Source::Classics)), ("mario", Some(library::Source::Classics))] {
            medir(&format!("filtrar {q:?} em {fonte:?}"), &mut || drop(std::hint::black_box(lib.filtered(&order, q, library::Mode::All, fonte, None))));
        }
        // Um download da Steam que começa: saem os cartões dela, entra um, e tudo é ordenado.
        let fica = |i: usize| lib.source[i] != library::Source::Steam || i % 7 > 0;
        let refazer = |novo: bool| {
            let mut n = library::Library::default();
            if novo { lib.copiar_os(&mut n, fica); } else { for i in (0..lib.len()).filter(|&i| fica(i)) { lib.copy_entry(i, &mut n); } }
            n.push("Meu Jogo Novo", library::Source::Steam, 0, 9);
            let o = if novo { n.sorted_by_title() } else { n.ordenar_tudo() };
            (n, o)
        };
        let ((a, oa), (b, ob)) = (refazer(false), refazer(true));
        assert!(oa == ob);
        iguais(&a, &b);
        medir("só copiar, agora", &mut || { let mut n = library::Library::default(); lib.copiar_os(&mut n, fica); drop(std::hint::black_box(n)); });
        medir("só soltar a memória de uma", &mut || drop(std::hint::black_box(vec![1u8; lib.len() * 200])));
        medir("refazer a lista, antes", &mut || drop(std::hint::black_box(refazer(false))));
        medir("refazer a lista, agora", &mut || drop(std::hint::black_box(refazer(true))));
        medir("casar com o catálogo", &mut || { let mut l = library::Library::default(); l.emendar(&lib); let _ = std::hint::black_box(l.casar_com_o_catalogo()); });
        // Com os clássicos da pessoa: um em cada tantos dos que o catálogo tem de console.
        for quantos in [20usize, 200, 1000] {
            let mut com = library::Library::default();
            let de: Vec<usize> = (0..lib.len()).filter(|&i| !lib.plataforma[i].is_empty()).collect();
            for k in 0..quantos { let i = de[k * de.len() / quantos]; let n = com.push(lib.title(i), library::Source::Classics, 0, 0); com.plataforma[n] = lib.plataforma[i]; com.set_target(n, "x"); }
            com.emendar(&lib);
            let pares = com.ja_nos_classicos().len();
            // Sem as contas: como era.
            let mut sem = library::Library::default();
            for i in 0..com.len() { let n = sem.push(com.title(i), com.source[i], 0, 0); sem.plataforma[n] = com.plataforma[i]; if !com.outros_nomes(i).is_empty() { sem.por_outros_nomes(n, com.outros_nomes(i)); } }
            let t = std::time::Instant::now();
            let velho = sem.ja_nos_classicos().to_vec();
            println!("       como era: {:.2} ms", t.elapsed().as_secs_f64() * 1e3);
            assert!(velho == com.ja_nos_classicos());
            medir(&format!("{quantos} clássicos: quais já estão ({pares} pares)"), &mut || { let mut n = library::Library::default(); com.copiar_os(&mut n, |_| true); let t = std::time::Instant::now(); let p = n.ja_nos_classicos().len(); SO.set(t.elapsed().as_secs_f64() * 1e3); assert_eq!(p, pares); });
            println!("       só a conta: {:.2} ms", SO.get());
        }
        medir("achar o cartão pelo nome", &mut || { let _ = std::hint::black_box((0..lib.len()).filter(|&i| lib.se_chama(i, "não existe")).count()); });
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

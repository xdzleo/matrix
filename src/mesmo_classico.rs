//! UM CARTÃO POR JOGO EM CADA CONSOLE. As fontes trazem o mesmo jogo com o nome de cada região
//! ("Resident Evil 4", "Biohazard 4") e com grafias diferentes ("Hit & Run", "Hit And Run"), e a
//! aba Clássicos mostrava um cartão para cada, todos com a mesma capa.
//!
//! QUEM DIZ QUE DOIS NOMES SÃO UM JOGO é a base do LaunchBox, que tem os nomes oficiais e os
//! alternativos de cada jogo em cada console (ver `launchbox::Consoles::quem_e`). Onde ela não
//! conhece o nome, vale a grafia (`steam::chave_solta`), desde que ela não diga que são dois.
//!
//! NADA SE PERDE: o cartão que fica leva as opções de download de todos, e os outros nomes
//! continuam achando o jogo na busca (`library::Library::nome_tem`).
use crate::sources::Entry;
use std::collections::HashMap;
use std::path::Path;

/// O console de um cartão. "Outros consoles" são vários: cada código é um.
pub fn grupo(codigo: &str) -> &str {
    match crate::library::console_do_codigo(codigo) { "Outros consoles" => codigo.trim(), console => console }
}

/// De que região é a versão, da que dá o melhor nome para o cartão à que dá o pior.
pub fn regiao(titulo: &str) -> u8 {
    let tem = |nomes: &[&str]| nomes.iter().any(|n| titulo.contains(n));
    if tem(&["(USA", "(World"]) { 0 }
    else if tem(&["(Japan", "(Korea", "(Taiwan", "(China", "(Asia", "[JAP", "[JPN", "/JAP]", "/JPN]", "/ JAP]", "/ JPN]"]) { 3 }
    else if tem(&["(Germany", "(France", "(Spain", "(Italy", "(Netherlands", "(Sweden", "(Brazil", "(Russia", "(Denmark", "(Norway", "(Finland", "(Poland", "(Portugal", "(Scandinavia"]) { 2 }
    else { 1 }
}

/// Os cartões que já são um só, e o que se sabe de cada grupo (zero: não se sabe).
struct Grupos { pai: Vec<u32>, jogo: Vec<u32>, appid: Vec<u32> }

impl Grupos {
    fn dono(&mut self, mut i: u32) -> u32 {
        while self.pai[i as usize] != i {
            self.pai[i as usize] = self.pai[self.pai[i as usize] as usize];
            i = self.pai[i as usize];
        }
        i
    }
    fn unir(&mut self, a: u32, b: u32) {
        let (a, b) = (self.dono(a), self.dono(b));
        let (a, b) = (a.min(b) as usize, a.max(b) as usize);
        let brigam = |v: &[u32]| v[a] != 0 && v[b] != 0 && v[a] != v[b];
        if a == b || brigam(&self.jogo) || brigam(&self.appid) { return; }
        self.pai[b] = a as u32;
        self.jogo[a] = self.jogo[a].max(self.jogo[b]);
        self.appid[a] = self.appid[a].max(self.appid[b]);
    }
}

/// Junta os cartões do mesmo jogo no mesmo console. Devolve o lugar novo de cada cartão de antes.
/// `regioes` é a melhor região de cada um (ver `regiao`): é dela que sai o nome que fica. `da_loja`
/// é o que a Steam diz do primeiro nome de um "A + B": (cartão, número, nome).
pub fn juntar(jogos: &mut Vec<Entry>, regioes: &[u8], da_loja: &[(u32, u32, String)], raiz: &Path) -> Vec<u32> {
    let de_console: Vec<u32> = (0..jogos.len() as u32).filter(|&i| !jogos[i as usize].de_pc()).collect();
    let mut g = Grupos { pai: (0..jogos.len() as u32).collect(), jogo: vec![0; jogos.len()], appid: jogos.iter().map(|j| j.appid).collect() };
    let mut quantos = 0;
    // "Frostpunk + The Last Autumn": o jogo com a expansão dele, enquanto nada disser que são dois jogos.
    let mut somados: Vec<u32> = de_console.iter().copied().filter(|&i| jogos[i as usize].appid == 0 && jogos[i as usize].title.contains(" + ")).collect();
    if !de_console.is_empty() {
        if let Some(caixas) = crate::launchbox::Consoles::load(raiz) {
            pela_identidade(&mut g, jogos, &de_console, &mut quantos, |j| caixas.quem_e(&j.title, &j.platform));
            somados.retain(|&i| { let j = &jogos[i as usize]; !partes_somadas(&j.title).skip(1).any(|p| caixas.quem_e(p, &j.platform).is_some()) });
        }
    }
    let grafias = pela_grafia(&mut g, jogos, &de_console);
    // O jogo que o LaunchBox só tem noutro console: os nomes dele ainda dizem que é um só.
    let sem: Vec<u32> = de_console.into_iter().filter(|&i| { let d = g.dono(i) as usize; g.jogo[d] == 0 && g.appid[d] == 0 }).collect();
    if !sem.is_empty() {
        if let Some(geral) = crate::launchbox::Index::load(raiz) {
            pela_identidade(&mut g, jogos, &sem, &mut quantos, |j| geral.quem_e(&j.title));
        }
    }
    let pares: Vec<(u32, u32)> = somados.into_iter().filter_map(|i| {
        let j = &jogos[i as usize];
        let cartao = |nome: &str| { let k = grafia(j, nome); let n = grafias.partition_point(|x| x.0 < k); grafias.get(n).filter(|x| x.0 == k).map(|x| x.1) };
        let mut partes = partes_somadas(&j.title);
        let base = cartao(partes.next()?).filter(|&b| b != i).unwrap_or(i);
        // "Tekken 2 + 3", e o que tem cartão próprio, são jogos.
        let outro = |p: &str| !p.contains(char::is_alphabetic) || matches!(p, "II" | "III" | "IV") || cartao(p).is_some();
        (!partes.any(outro)).then_some((base, i))
    }).collect();
    let mut na_loja: HashMap<(String, u32), u32> = HashMap::new();
    if !da_loja.is_empty() {
        for (i, j) in jogos.iter().enumerate().filter(|(_, j)| j.appid != 0 && !j.de_pc()) { na_loja.entry((grupo(&j.platform).to_string(), j.appid)).or_insert(i as u32); }
    }
    for (base, i) in pares {
        let d = g.dono(i) as usize;
        if g.jogo[d] != 0 { continue; }
        if base != i { g.unir(base, i); continue; }
        // Sem o cartão do jogo na lista, este é o dele: o nome e a capa são os da loja.
        let Ok(n) = da_loja.binary_search_by_key(&i, |l| l.0) else { continue };
        let (_, id, nome) = &da_loja[n];
        let j = &mut jogos[i as usize];
        match na_loja.entry((grupo(&j.platform).to_string(), *id)) {
            std::collections::hash_map::Entry::Occupied(o) => g.unir(*o.get(), i),
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(i);
                (j.title, j.cover_url, j.appid) = (nome.clone(), crate::steam::cover_url(*id), *id);
                g.appid[d] = *id;
            }
        }
    }
    ficar_com_um(jogos, &mut g, regioes)
}

fn partes_somadas(titulo: &str) -> impl Iterator<Item = &str> { titulo.split(" + ").map(str::trim).filter(|p| !p.is_empty()) }

fn pela_identidade<'a>(g: &mut Grupos, jogos: &[Entry], quais: &[u32], quantos: &mut u32, quem_e: impl Fn(&Entry) -> Option<&'a str>) {
    // (console, caixa) → o número do jogo e o primeiro cartão dele.
    let mut vistos: HashMap<(&str, &str), (u32, u32)> = HashMap::new();
    for &i in quais {
        let j = &jogos[i as usize];
        let Some(caixa) = quem_e(j) else { continue };
        let (numero, primeiro) = *vistos.entry((grupo(&j.platform), caixa)).or_insert_with(|| { *quantos += 1; (*quantos, i) });
        let dono = g.dono(i) as usize;
        if g.jogo[dono] == 0 { g.jogo[dono] = numero; }
        g.unir(primeiro, i);
    }
}

/// O console e a grafia num número só: quarenta mil textos pesariam alguns MB na montagem.
fn grafia(j: &Entry, nome: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    (grupo(&j.platform), crate::steam::chave_solta(nome)).hash(&mut h);
    h.finish()
}

/// Devolve as grafias em ordem, com os cartões de cada uma.
fn pela_grafia(g: &mut Grupos, jogos: &[Entry], quais: &[u32]) -> Vec<(u64, u32)> {
    let mut grafias: Vec<(u64, u32)> = quais.iter().map(|&i| { let j = &jogos[i as usize]; (grafia(j, &j.title), i) }).collect();
    grafias.sort_unstable();
    for v in grafias.chunk_by(|a, b| a.0 == b.0).filter(|v| v.len() > 1) {
        // "BioShock Infinite" e "BioShock Infinite - The Complete Edition" são dois no LaunchBox.
        let mut jogo = 0;
        let sao_dois = v.iter().any(|&(_, i)| { let d = g.dono(i) as usize; let n = g.jogo[d]; let outro = n != 0 && jogo != 0 && n != jogo; if n != 0 { jogo = n; } outro });
        if !sao_dois { for &(_, i) in &v[1..] { g.unir(v[0].1, i); } }
    }
    grafias
}

fn ficar_com_um(jogos: &mut Vec<Entry>, g: &mut Grupos, regioes: &[u8]) -> Vec<u32> {
    const NENHUM: u32 = u32::MAX;
    // O nome da loja primeiro; depois o do jogo só, o de uma escrita só, o da região e o sem a edição.
    let nota = |j: &Entry, i: usize| (j.appid == 0, j.title.contains(" + "), crate::steam::partes_do_nome(&j.title).len() > 1 || !crate::steam::so_latino(&j.title),
        regioes.get(i).copied().unwrap_or(1), crate::steam::sem_edicao(&j.title).is_some());
    let mut lugar = vec![NENHUM; jogos.len()];
    let mut novo = Vec::with_capacity(jogos.len());
    let mut ficam: Vec<Entry> = Vec::with_capacity(jogos.len());
    // De onde veio o nome de cada um que fica.
    let mut do_nome: Vec<u32> = Vec::with_capacity(jogos.len());
    let antes = std::mem::take(jogos);
    let mut notas = HashMap::new();
    for i in 0..antes.len() as u32 {
        let dono = g.dono(i);
        if dono == i { continue; }
        for i in [i, dono] { notas.entry(i).or_insert_with(|| nota(&antes[i as usize], i as usize)); }
    }
    for (i, j) in antes.into_iter().enumerate() {
        let dono = g.dono(i as u32) as usize;
        if lugar[dono] == NENHUM {
            lugar[dono] = ficam.len() as u32;
            novo.push(lugar[dono]);
            ficam.push(j);
            do_nome.push(i as u32);
            continue;
        }
        let onde = lugar[dono] as usize;
        novo.push(onde as u32);
        let fica = &mut ficam[onde];
        fica.juntado = true;
        if notas.get(&(i as u32)) < notas.get(&do_nome[onde]) {
            (fica.title, fica.cover_url, fica.appid) = (j.title, j.cover_url, j.appid);
            do_nome[onde] = i as u32;
        }
    }
    *jogos = ficam;
    novo
}

/// Os outros nomes de um cartão juntado, um por linha: "Biohazard 4" no "Resident Evil 4".
pub fn outros_nomes(e: &Entry) -> String {
    let mut vistos = std::collections::HashSet::from([crate::steam::chave_de_console(&e.title)]);
    let mut nomes = String::new();
    for o in e.options.iter() {
        let nome = crate::steam::nome_de_console(o.title);
        if nome.is_empty() || !vistos.insert(crate::steam::chave_de_console(&nome)) { continue; }
        if !nomes.is_empty() { nomes.push('\n'); }
        nomes.push_str(&nome);
    }
    nomes
}

/// `vitrine --listar-classicos [--console ps2] [--busca zelda]`: a aba Clássicos em
/// texto, uma linha de JSON por item e a conta no fim, sem janela, sem placa e sem mudar nada no
/// disco. É a lista da tela: o mesmo agrupamento, o mesmo filtro e a mesma busca.
pub fn listar(args: &[String]) -> std::io::Result<()> {
    let valor = |nome: &str| args.iter().position(|a| a == nome).and_then(|n| args.get(n + 1)).map(String::as_str);
    let jogos = crate::sources::do_disco(&crate::emulators::directory());
    let mut lib = crate::catalogo_pronto::Peca::nova(&jogos).lib;
    for m in crate::emulators::cached() {
        let i = lib.push(&m.name, crate::library::Source::Classics, 0, 0);
        lib.set_target(i, &m.target);
        lib.set_cover_key(i, &m.cover_url);
        lib.plataforma[i] = crate::console_do_alvo(&m.target);
        if !m.baixado_como.is_empty() { lib.por_outros_nomes(i, &m.baixado_como); }
    }
    escrever(&mut std::io::stdout().lock(), &lib, &jogos, valor("--busca").unwrap_or_default(), valor("--console").map(crate::library::console_do_codigo).filter(|c| !c.is_empty()))
}

fn escrever(saida: &mut impl std::io::Write, lib: &crate::library::Library, jogos: &[Entry], busca: &str, console: Option<&str>) -> std::io::Result<()> {
    use crate::library::{Mode, Source};
    use std::io::Write;
    let mut saida = std::io::BufWriter::new(saida);
    let lista = lib.filtered(&lib.sorted_by_title(), busca, Mode::All, Some(Source::Classics), console);
    let (mut nomes, mut capas) = (HashMap::<(&str, String), u32>::new(), HashMap::<(&str, &str), u32>::new());
    for i in lista.iter().map(|&i| i as usize) {
        let (console, titulo, capa) = (lib.plataforma[i], lib.title(i), lib.cover_key(i));
        *nomes.entry((console, titulo.to_lowercase())).or_default() += 1;
        if !capa.is_empty() { *capas.entry((console, capa)).or_default() += 1; }
        let versoes = jogos.get(i).map_or(1, |j| j.options.len());
        writeln!(saida, "{}", serde_json::json!({"console": console, "titulo": titulo, "tambem": lib.outros_nomes(i).lines().collect::<Vec<_>>(),
            "versoes": versoes, "seu": lib.source[i] == Source::Classics, "capa": capa}))?;
    }
    let mais = |v: &mut dyn Iterator<Item = u32>| v.filter(|n| *n > 1).map(|n| n - 1).sum::<u32>();
    writeln!(saida, "{}", serde_json::json!({"itens": lista.len(), "mesmo_nome_no_mesmo_console": mais(&mut nomes.into_values()), "mesma_capa_no_mesmo_console": mais(&mut capas.into_values())}))?;
    saida.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Library, Source};

    #[test]
    fn a_lista_em_texto_e_a_da_aba() {
        let mut lib = Library::default();
        for (nome, console, fonte, capa) in [("Resident Evil 4", "PlayStation 2", Source::Catalogue, "re4"), ("Resident Evil 4: Cheat Edition", "PlayStation 2", Source::Catalogue, "re4"),
            ("Okami", "PlayStation 2", Source::Catalogue, ""), ("Hades", "", Source::Catalogue, "h"), ("Okami (USA)", "PlayStation 2", Source::Classics, "o")] {
            let i = lib.push(nome, fonte, 0, 0);
            lib.plataforma[i] = console;
            lib.set_cover_key(i, capa);
            if fonte == Source::Classics { lib.set_target(i, "x"); }
            if i == 0 { lib.por_outros_nomes(0, "Biohazard 4"); }
        }
        let diz = |busca: &str, console| {
            let mut v = Vec::new();
            escrever(&mut v, &lib, &[], busca, console).unwrap();
            String::from_utf8(v).unwrap().lines().map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()).collect::<Vec<_>>()
        };
        let tudo = diz("", None);
        assert_eq!(tudo.iter().filter_map(|l| l["titulo"].as_str()).collect::<Vec<_>>(), ["Okami (USA)", "Resident Evil 4", "Resident Evil 4: Cheat Edition"]);
        assert_eq!(tudo[3], serde_json::json!({"itens": 3, "mesmo_nome_no_mesmo_console": 0, "mesma_capa_no_mesmo_console": 1}));
        assert_eq!((tudo[0]["seu"].as_bool(), diz("biohazard", Some("PlayStation 2"))[0]["tambem"][0].as_str(), diz("", Some("Xbox")).len()), (Some(true), Some("Biohazard 4"), 1));
    }
}

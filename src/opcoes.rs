//! AS OPÇÕES DE DOWNLOAD DO CATÁLOGO, JUNTAS. São mais de meio milhão, e cada uma eram seis textos
//! soltos no heap: o nome da fonte repetido em todas, e metade dos endereços é a mesma lista de
//! rastreadores de sempre. Aqui cada opção é um trecho curto num bloco só, com o que se repete
//! guardado uma vez, e volta igual, letra por letra, quando a tela ou a fila pedem.
use crate::mapa_junto::{conta, por_tamanho, por_texto, tirar_tamanho, tirar_texto, Blocos, MapaJunto};
use std::sync::Arc;

#[derive(Default)]
struct Textos {
    blocos: Blocos,
    /// O que se repete: nome de fonte, plataforma, começo e fim de endereço.
    nomes: Vec<Box<str>>,
    /// Onde está cada opção, as de um jogo em seguida.
    onde: Vec<u32>,
}

/// As opções de um jogo.
#[derive(Clone, Default)]
pub struct Opcoes {
    de: Option<Arc<Textos>>,
    ini: u32,
    fim: u32,
}

/// Uma opção de download de um jogo do catálogo.
#[derive(Clone, Copy, Debug)]
pub struct Opcao<'a> {
    pub source_name: &'a str,
    /// O nome do repack como a fonte publica ("Hollow Knight v1.5.78 [DODI]").
    pub title: &'a str,
    pub file_size: &'a str,
    /// A plataforma, como a fonte diz ("ps2"); vazia nas de PC.
    #[cfg_attr(not(test), allow(dead_code))]
    pub platform: &'a str,
    data: &'a [u8],
    endereco: Endereco<'a>,
}

#[derive(Clone, Copy, Debug)]
struct Endereco<'a> {
    comeco: &'a str,
    tipo: Miolo,
    /// Com o infohash em bytes, conforme o tipo.
    miolo: &'a [u8],
    fim: &'a str,
}

impl Endereco<'_> {
    /// Se é este, sem montar o texto.
    fn e(&self, outro: &str) -> bool {
        let Some(meio) = outro.as_bytes().strip_prefix(self.comeco.as_bytes()).and_then(|r| r.strip_suffix(self.fim.as_bytes())) else { return false };
        if self.tipo == Miolo::Texto { return meio == self.miolo; }
        let (Some((h, resto)), Some((escrito, sobra))) = (self.miolo.split_at_checked(20), meio.split_at_checked(40)) else { return false };
        let casas = self.tipo.casas();
        let mut hash = [0u8; 40];
        for (p, x) in hash.chunks_exact_mut(2).zip(h) { (p[0], p[1]) = (casas[(x >> 4) as usize], casas[(x & 15) as usize]); }
        hash == escrito && resto == sobra
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Miolo { Texto, HashMinusculo, HashMaiusculo }

impl Miolo {
    fn casas(self) -> &'static [u8; 16] { if self == Miolo::HashMaiusculo { b"0123456789ABCDEF" } else { b"0123456789abcdef" } }
}

impl Opcao<'_> {
    pub fn uri(&self) -> String {
        let Endereco { comeco, tipo, miolo, fim } = self.endereco;
        let mut s = String::with_capacity(comeco.len() + miolo.len() + fim.len() + 20);
        s.push_str(comeco);
        let mut resto = miolo;
        if tipo != Miolo::Texto {
            let casas = tipo.casas();
            let (h, r) = miolo.split_at(miolo.len().min(20));
            for x in h { for casa in [x >> 4, x & 15] { s.push(char::from(casas[casa as usize])); } }
            resto = r;
        }
        s.push_str(std::str::from_utf8(resto).unwrap_or_default());
        s.push_str(fim);
        s
    }

    /// A data como a fonte escreveu ("2024-01-02T00:00:00.000Z").
    pub fn upload_date(&self) -> String {
        match self.data {
            [1, n @ ..] => {
                let n = format!("{:017}", u64::from_le_bytes(n.try_into().unwrap_or_default()));
                format!("{}-{}-{}T{}:{}:{}.{}Z", &n[..4], &n[4..6], &n[6..8], &n[8..10], &n[10..12], &n[12..14], &n[14..17])
            }
            t => String::from_utf8_lossy(t.get(1..).unwrap_or_default()).into_owned(),
        }
    }
}

/// "2024-01-02T03:04:05.678Z" em dezessete algarismos; qualquer outra forma fica como veio.
fn data_em_numero(t: &str) -> Option<u64> {
    let b = t.as_bytes();
    let certa = b.len() == 24 && b.iter().zip(b"0000-00-00T00:00:00.000Z").all(|(c, m)| if *m == b'0' { c.is_ascii_digit() } else { c == m });
    certa.then(|| b.iter().filter(|c| c.is_ascii_digit()).fold(0, |n, c| n * 10 + u64::from(c - b'0')))
}

fn tirar_bytes<'a>(b: &'a [u8], em: &mut usize) -> &'a [u8] {
    let n = tirar_tamanho(b, em);
    let t = b.get(*em..em.saturating_add(n)).unwrap_or_default();
    *em += t.len();
    t
}

fn infohash(t: &[u8]) -> Option<(Miolo, [u8; 20])> {
    let h = t.get(..40)?;
    if !h.iter().all(u8::is_ascii_hexdigit) { return None; }
    let tipo = match (h.iter().any(u8::is_ascii_lowercase), h.iter().any(u8::is_ascii_uppercase)) {
        (true, true) => return None,
        (_, false) => Miolo::HashMinusculo,
        _ => Miolo::HashMaiusculo,
    };
    let casa = |c: u8| match c { b'0'..=b'9' => c - b'0', _ => c.to_ascii_lowercase() - b'a' + 10 };
    let mut s = [0; 20];
    for (s, p) in s.iter_mut().zip(h.chunks_exact(2)) { *s = casa(p[0]) << 4 | casa(p[1]); }
    Some((tipo, s))
}

/// Onde acaba o começo que se repete: o prefixo do magnético, ou o servidor.
fn fim_do_comeco(uri: &str) -> usize {
    const MAGNETICO: &str = "magnet:?xt=urn:btih:";
    if uri.starts_with(MAGNETICO) { return MAGNETICO.len(); }
    uri.find("://").and_then(|i| uri[i + 3..].find('/').map(|f| i + 3 + f + 1)).unwrap_or(0)
}

/// Junta as opções enquanto as fontes são lidas; no fim, cada jogo recebe as dele.
#[derive(Default)]
pub struct Juntando {
    textos: Textos,
    numeros: MapaJunto,
    /// (jogo, onde), na ordem em que vieram.
    linhas: Vec<(u32, u32)>,
    rascunho: Vec<u8>,
}

impl Juntando {
    fn nome(&mut self, t: &str) -> usize {
        if let Some(n) = self.numeros.get(t) { return n as usize; }
        let n = self.textos.nomes.len();
        self.textos.nomes.push(t.into());
        self.numeros.por(t, n as u32, |antes, _| antes);
        n
    }

    pub fn por(&mut self, jogo: u32, fonte: &str, titulo: &str, tamanho: &str, data: &str, uri: &str, plataforma: &str) {
        let (comeco, miolo) = uri.split_at(fim_do_comeco(uri));
        // Os rastreadores vêm no fim do magnético, iguais em milhares deles.
        let (miolo, fim) = miolo.split_at(if comeco.starts_with("magnet:") { miolo.find("&tr=").unwrap_or(miolo.len()) } else { miolo.len() });
        let nomes = [fonte, plataforma, comeco, fim].map(|t| self.nome(t));
        let mut b = std::mem::take(&mut self.rascunho);
        b.clear();
        for n in nomes { por_tamanho(&mut b, n); }
        // O endereço logo no começo: é por ele que a tela procura o jogo (ver `PorEndereco`).
        match infohash(miolo.as_bytes()) {
            Some((tipo, h)) => {
                b.push(tipo as u8);
                por_tamanho(&mut b, miolo.len() - 20);
                b.extend_from_slice(&h);
                b.extend_from_slice(&miolo.as_bytes()[40..]);
            }
            None => { b.push(0); por_texto(&mut b, miolo); }
        }
        por_texto(&mut b, titulo);
        por_texto(&mut b, tamanho);
        match data_em_numero(data) {
            Some(n) => { b.extend_from_slice(&[9, 1]); b.extend_from_slice(&n.to_le_bytes()); }
            None => { por_tamanho(&mut b, data.len() + 1); b.push(0); b.extend_from_slice(data.as_bytes()); }
        }
        let onde = self.textos.blocos.guardar(&b);
        self.linhas.push((jogo, onde));
        self.rascunho = b;
    }

    /// Os jogos mudaram de número (dois viraram um): `novo[n]` é o de agora do jogo `n`.
    pub fn renumerar(&mut self, novo: &[u32]) {
        for (jogo, _) in &mut self.linhas { *jogo = novo[*jogo as usize]; }
    }

    /// As opções de cada jogo, de 0 a `jogos`, na ordem em que vieram.
    pub fn pronto(self, jogos: usize) -> Vec<Opcoes> {
        let Self { mut textos, linhas, .. } = self;
        let mut fim = vec![0u32; jogos + 1];
        for (j, _) in &linhas { fim[*j as usize + 1] += 1; }
        for j in 0..jogos { fim[j + 1] += fim[j]; }
        let mut em = fim.clone();
        textos.onde = vec![0; linhas.len()];
        for (j, onde) in linhas {
            let vaga = &mut em[j as usize];
            textos.onde[*vaga as usize] = onde;
            *vaga += 1;
        }
        let de = Arc::new(textos);
        fim.windows(2).map(|p| Opcoes { de: Some(de.clone()), ini: p[0], fim: p[1] }).collect()
    }
}

/// As opções de um catálogo inteiro, em pedaços para o disco (ver `catalogo_guardado`).
pub struct Pedacos<'a> { textos: &'a Textos, jogos: &'a [&'a Opcoes] }

impl<'a> Pedacos<'a> {
    /// Nada quando os jogos não são todos de um catálogo montado de uma vez.
    pub fn de(jogos: &'a [&'a Opcoes]) -> Option<Self> {
        let textos = jogos.first()?.de.as_ref()?;
        jogos.iter().all(|o| o.de.as_ref().is_some_and(|d| Arc::ptr_eq(d, textos))).then_some(Self { textos, jogos })
    }

    pub fn blocos(&self) -> &'a [Vec<u8>] { self.textos.blocos.inteiros() }

    /// Os nomes repetidos, onde está cada opção, e de qual a qual vai cada jogo.
    pub fn tabelas(&self) -> [Vec<u8>; 3] {
        let mut nomes = Vec::new();
        por_tamanho(&mut nomes, self.textos.nomes.len());
        for n in &self.textos.nomes { por_texto(&mut nomes, n); }
        let onde = self.textos.onde.iter().flat_map(|o| o.to_le_bytes()).collect();
        [nomes, onde, self.jogos.iter().flat_map(|o| [o.ini, o.fim]).flat_map(u32::to_le_bytes).collect()]
    }

    /// O contrário de `tabelas` e `blocos`. Nada quando os números não cabem uns nos outros.
    pub fn voltar(jogos: usize, [nomes, onde, trechos]: &[Vec<u8>; 3], blocos: Vec<Vec<u8>>) -> Option<Vec<Opcoes>> {
        let quatro = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let mut em = 0;
        let nomes = (0..tirar_tamanho(nomes, &mut em)).map(|_| tirar_texto(nomes, &mut em).into()).collect();
        let onde: Vec<u32> = onde.chunks_exact(4).map(quatro).collect();
        if trechos.len() != jogos * 8 || trechos.chunks_exact(8).any(|t| quatro(t) > quatro(&t[4..]) || quatro(&t[4..]) as usize > onde.len()) { return None; }
        let de = Arc::new(Textos { blocos: Blocos::de_inteiros(blocos), nomes, onde });
        Some(trechos.chunks_exact(8).map(|t| Opcoes { de: Some(de.clone()), ini: quatro(t), fim: quatro(&t[4..]) }).collect())
    }
}

impl Textos {
    fn nome(&self, n: usize) -> &str { self.nomes.get(n).map_or("", |n| n) }

    /// Os números da fonte e da plataforma e o endereço, que é como todo trecho começa.
    fn comeco<'a>(&'a self, b: &'a [u8], em: &mut usize) -> ([usize; 2], Endereco<'a>) {
        let [fonte, plataforma, comeco, fim] = std::array::from_fn(|_| tirar_tamanho(b, em));
        let tipo = match b.get(*em) { Some(1) => Miolo::HashMinusculo, Some(2) => Miolo::HashMaiusculo, _ => Miolo::Texto };
        *em += 1;
        ([fonte, plataforma], Endereco { comeco: self.nome(comeco), tipo, miolo: tirar_bytes(b, em), fim: self.nome(fim) })
    }

    fn opcao(&self, onde: u32) -> Opcao<'_> {
        let b = self.blocos.de(onde);
        let mut em = 0;
        let ([fonte, plataforma], endereco) = self.comeco(b, &mut em);
        let title = tirar_texto(b, &mut em);
        let file_size = tirar_texto(b, &mut em);
        Opcao { source_name: self.nome(fonte), title, file_size, platform: self.nome(plataforma), data: tirar_bytes(b, &mut em), endereco }
    }
}

/// O endereço da primeira opção de cada jogo → a posição dele no catálogo.
#[derive(Default)]
pub struct PorEndereco {
    de: Arc<Textos>,
    /// Pela conta do endereço: (o resto da conta, o jogo mais um, o trecho da opção). Zero é vaga
    /// livre, e o tamanho é potência de dois.
    vagas: Vec<(u32, u32, u32)>,
}

impl PorEndereco {
    pub fn novo<'a>(jogos: impl ExactSizeIterator<Item = &'a Opcoes> + DoubleEndedIterator + Clone) -> Self {
        let Some(de) = jogos.clone().find_map(|o| o.de.clone()) else { return Self::default() };
        let mut vagas = vec![(0, 0, 0); (jogos.len() * 4 / 3 + 1).next_power_of_two()];
        // Do último para o primeiro: no endereço repetido, a busca acha antes o último.
        for (n, o) in jogos.enumerate().rev() {
            let Some(primeira) = o.first() else { continue };
            // Um catálogo é montado de uma vez, e os textos dele são os mesmos em todos os jogos.
            debug_assert!(o.de.as_ref().is_some_and(|d| Arc::ptr_eq(d, &de)));
            let c = conta(primeira.uri().as_bytes());
            let mut i = c as usize & (vagas.len() - 1);
            while vagas[i].1 != 0 { i = (i + 1) & (vagas.len() - 1); }
            vagas[i] = ((c >> 32) as u32, n as u32 + 1, de.onde[o.ini as usize]);
        }
        Self { de, vagas }
    }

    pub fn get(&self, uri: &str) -> Option<u32> {
        let c = conta(uri.as_bytes());
        let mascara = self.vagas.len().checked_sub(1)?;
        let mut i = c as usize & mascara;
        loop {
            let (resto, n, onde) = self.vagas[i];
            let n = n.checked_sub(1)?;
            if resto == (c >> 32) as u32 && self.de.comeco(self.de.blocos.de(onde), &mut 0).1.e(uri) { return Some(n); }
            i = (i + 1) & mascara;
        }
    }
}

impl Opcoes {
    pub fn len(&self) -> usize { (self.fim - self.ini) as usize }
    #[cfg(test)]
    pub fn is_empty(&self) -> bool { self.len() == 0 }

    pub fn get(&self, n: usize) -> Option<Opcao<'_>> {
        let t = self.de.as_deref()?;
        (n < self.len()).then(|| t.opcao(t.onde[self.ini as usize + n]))
    }
    pub fn first(&self) -> Option<Opcao<'_>> { self.get(0) }
    pub fn iter(&self) -> impl Iterator<Item = Opcao<'_>> { (0..self.len()).filter_map(|n| self.get(n)) }
}

impl std::fmt::Debug for Opcoes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.debug_list().entries(self.iter()).finish() }
}

/// Um jogo com estas opções: (fonte, título, endereço).
#[cfg(test)]
pub fn de_teste(opcoes: &[(&str, &str, &str)]) -> Opcoes { varios_de_teste(&[opcoes]).remove(0) }

/// Os jogos de um catálogo, cada um com as opções dele.
#[cfg(test)]
pub fn varios_de_teste(jogos: &[&[(&str, &str, &str)]]) -> Vec<Opcoes> {
    let mut j = Juntando::default();
    for (n, opcoes) in jogos.iter().enumerate() {
        for (fonte, titulo, uri) in *opcoes { j.por(n as u32, fonte, titulo, "", "", uri, ""); }
    }
    j.pronto(jogos.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_opcao_volta_igual_e_no_jogo_dela() {
        let uris = [
            "magnet:?xt=urn:btih:8E32CA9C0D20BD1E8219266D5E590686F13639B4&tr=http%3A%2F%2Fbt4.t-ru.org%2Fann%3Fmagnet",
            "magnet:?xt=urn:btih:4bb9ce4d6ace434d6715290a0fce5e2b6a47bb75&dn=rutor.info ação&tr=udp://opentor.net:6969&tr=http://retracker.local/announce",
            "magnet:?xt=urn:btih:4BB9ce4d6ace434d6715290a0fce5e2b6a47bb75", "magnet:?xt=urn:btih:0000000000000000000000000000000000000001",
            "magnet:?xt=urn:btih:VK54ZXPO74ABCIRTIRKWM54ITGVLXTO5&tr=x", "MAGNET:?dn=x&xt=urn:btih:4bb9ce4d6ace434d6715290a0fce5e2b6a47bb75",
            "https://mega.co.nz/#!g7o21QhT!gNBeawl5UYXdaXFsc68DHJLbRlgDyVdtSF5FI6UoMFo", "https://gofile.io/d/8E32CA9C0D20BD1E8219266D5E590686F13639B4",
            "https://gofile.io", "não é endereço", "", "http://a/b&tr=c",
        ];
        let datas = ["2024-01-02T03:04:05.678Z", "0000-00-00T00:00:00.000Z", "9999-99-99T99:99:99.999Z", "2024-01-02T00:00:00Z", "", "ontem", "2024-01-02T03:04:05,678Z"];
        let mut j = Juntando::default();
        let mut certas: Vec<Vec<(String, String, String, String)>> = vec![Vec::new(); 5];
        for n in 0..4000usize {
            let jogo = [0, 1, 2, 4][n * 7 % 4];
            let (u, d) = (uris[n % uris.len()], datas[n % datas.len()]);
            let t = if n == 1234 { "enorme".repeat(300_000) } else { format!("Jogo {n} [X]") };
            j.por(jogo, if n % 3 == 0 { "FitGirl" } else { "" }, &t, "1.1 GB", d, u, if n % 5 == 0 { "ps2" } else { "" });
            certas[jogo as usize].push((t, u.into(), d.into(), if n % 5 == 0 { "ps2".into() } else { String::new() }));
        }
        let prontas = j.pronto(5);
        assert_eq!(prontas.len(), 5);
        for (o, c) in prontas.iter().zip(&certas) {
            assert_eq!(o.len(), c.len());
            assert!(o.iter().map(|o| (o.title.to_string(), o.uri(), o.upload_date(), o.platform.to_string())).eq(c.iter().cloned()));
        }
        // Comparar sem montar é o mesmo que montar e comparar.
        let primeiras: Vec<_> = prontas[0].iter().take(uris.len() * 2).collect();
        for u in uris { for o in &primeiras { assert_eq!(o.endereco.e(u), o.uri() == u, "{u} {}", o.uri()); } }
        assert!(uris.iter().all(|u| prontas.iter().any(|p| p.iter().any(|o| o.endereco.e(u)))));
        assert!(prontas[3].is_empty() && prontas[3].first().is_none() && prontas[0].get(99_999).is_none());
        assert_eq!((prontas[0].first().unwrap().source_name, prontas[0].first().unwrap().file_size), ("FitGirl", "1.1 GB"));
        assert!(Opcoes::default().iter().next().is_none());
    }
}

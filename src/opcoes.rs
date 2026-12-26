//! AS OPÇÕES DE DOWNLOAD DO CATÁLOGO, JUNTAS. São mais de meio milhão, e cada uma eram seis textos
//! soltos no heap: o nome da fonte repetido em todas, e metade dos endereços é a mesma lista de
//! rastreadores de sempre. Aqui cada opção é um trecho curto num bloco só, com o que se repete
//! guardado uma vez, e volta igual, letra por letra, quando a tela ou a fila pedem.
use crate::mapa_junto::{por_tamanho, por_texto, tirar_tamanho, tirar_texto, Blocos, MapaJunto};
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
    pub platform: &'a str,
    data: &'a [u8],
    /// Começo, miolo (com o infohash em bytes) e fim.
    endereco: (&'a str, Miolo, &'a [u8], &'a str),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Miolo { Texto, HashMinusculo, HashMaiusculo }

impl Opcao<'_> {
    pub fn uri(&self) -> String {
        let (comeco, tipo, miolo, fim) = self.endereco;
        let mut s = String::with_capacity(comeco.len() + miolo.len() + fim.len() + 20);
        s.push_str(comeco);
        let mut resto = miolo;
        if tipo != Miolo::Texto {
            let casas = if tipo == Miolo::HashMinusculo { b"0123456789abcdef" } else { b"0123456789ABCDEF" };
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
        por_texto(&mut b, titulo);
        por_texto(&mut b, tamanho);
        match data_em_numero(data) {
            Some(n) => { b.extend_from_slice(&[9, 1]); b.extend_from_slice(&n.to_le_bytes()); }
            None => { por_tamanho(&mut b, data.len() + 1); b.push(0); b.extend_from_slice(data.as_bytes()); }
        }
        match infohash(miolo.as_bytes()) {
            Some((tipo, h)) => {
                b.push(tipo as u8);
                por_tamanho(&mut b, miolo.len() - 20);
                b.extend_from_slice(&h);
                b.extend_from_slice(&miolo.as_bytes()[40..]);
            }
            None => { b.push(0); por_texto(&mut b, miolo); }
        }
        let onde = self.textos.blocos.guardar(&b);
        self.linhas.push((jogo, onde));
        self.rascunho = b;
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

impl Textos {
    fn opcao(&self, onde: u32) -> Opcao<'_> {
        let b = self.blocos.de(onde);
        let mut em = 0;
        let [source_name, platform, comeco, fim] = std::array::from_fn(|_| self.nomes.get(tirar_tamanho(b, &mut em)).map_or("", |n| &**n));
        let title = tirar_texto(b, &mut em);
        let file_size = tirar_texto(b, &mut em);
        let trecho = |em: &mut usize| {
            let n = tirar_tamanho(b, em);
            let t = b.get(*em..em.saturating_add(n)).unwrap_or_default();
            *em += t.len();
            t
        };
        let data = trecho(&mut em);
        let tipo = match b.get(em) { Some(1) => Miolo::HashMinusculo, Some(2) => Miolo::HashMaiusculo, _ => Miolo::Texto };
        em += 1;
        let miolo = trecho(&mut em);
        Opcao { source_name, title, file_size, platform, data, endereco: (comeco, tipo, miolo, fim) }
    }
}

impl Opcoes {
    pub fn len(&self) -> usize { (self.fim - self.ini) as usize }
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
pub fn de_teste(opcoes: &[(&str, &str, &str)]) -> Opcoes {
    let mut j = Juntando::default();
    for (fonte, titulo, uri) in opcoes { j.por(0, fonte, titulo, "", "", uri, ""); }
    j.pronto(1).remove(0)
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
        assert!(prontas[3].is_empty() && prontas[3].first().is_none() && prontas[0].get(99_999).is_none());
        assert_eq!((prontas[0].first().unwrap().source_name, prontas[0].first().unwrap().file_size), ("FitGirl", "1.1 GB"));
        assert!(Opcoes::default().iter().next().is_none());
    }
}

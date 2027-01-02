//! AS FICHAS DO DISCO INTEIRO NA MEMÓRIA, SEM O PESO DE CINQUENTA MIL JSON ABERTOS. Cada ficha
//! aberta eram uns seiscentos bytes de campos mais trinta textos soltos, e metade do texto é o
//! mesmo endereço repetido (o servidor da Steam, o número do jogo, o final do arquivo). Aqui cada
//! uma fica guardada num trecho curto e só é aberta quando a tela pede, em microssegundos, sem
//! ir ao disco. As últimas pedidas ficam abertas: o laço pergunta pela mesma ficha a cada quadro.
use crate::mapa_junto::{Blocos, por_tamanho, por_texto, tirar_tamanho, tirar_texto};
use crate::sources::GameInfo;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Quantas fichas abertas ficam à mão. A loja do tema Xbox pergunta por umas quinze a cada quadro.
const ABERTAS: usize = 32;

/// As fichas guardadas. É o que a linha de leitura entrega à tela.
#[derive(Default)]
pub struct Guardadas {
    blocos: Blocos,
    /// O jogo → o trecho dele.
    onde: HashMap<u32, u32>,
}

impl Guardadas {
    /// Diz em que trecho ela ficou.
    pub fn guardar(&mut self, info: &GameInfo) -> u32 {
        let mut b = Vec::with_capacity(1024);
        escrever(info, &mut b);
        let onde = self.blocos.guardar(&b);
        self.onde.insert(info.appid, onde);
        onde
    }

    /// Os trechos como vieram do disco (ver `fichas_prontas`); quem é quem vem por `apontar`.
    pub fn de_blocos(blocos: Vec<Vec<u8>>) -> Self { Self { blocos: Blocos::de_inteiros(blocos), onde: HashMap::new() } }
    pub fn blocos(&self) -> &[Vec<u8>] { self.blocos.inteiros() }
    pub fn apontar(&mut self, appid: u32, onde: u32) { self.onde.insert(appid, onde); }

    /// A arte grande não mora na ficha: vale a que há no disco agora.
    pub fn acertar_artes(&mut self, tem: impl Fn(u32) -> bool) {
        for (&appid, &onde) in &self.onde {
            if let Some(b) = self.blocos.byte(onde, MARCAS) { *b = *b & !(1 << HERO) | u8::from(tem(appid)) << HERO; }
        }
    }

    #[cfg(test)]
    pub fn ids(&self) -> Vec<u32> { self.onde.keys().copied().collect() }

    pub(crate) fn abrir(&self, appid: u32) -> Option<GameInfo> {
        self.onde.get(&appid).map(|&onde| ler(self.blocos.de(onde)))
    }

    #[cfg(test)]
    pub fn len(&self) -> usize { self.onde.len() }

    /// Tudo foi lido: a tabela fica do tamanho certo.
    pub fn enxugar(&mut self) { self.onde.shrink_to_fit(); }
}

/// As fichas que a tela consulta.
#[derive(Default)]
pub struct Fichas {
    guardadas: Guardadas,
    /// As últimas pedidas, da mais antiga para a mais nova.
    abertas: RefCell<Vec<(u32, Rc<GameInfo>)>>,
}

impl Fichas {
    pub fn get(&self, appid: &u32) -> Option<Rc<GameInfo>> {
        let mut abertas = self.abertas.borrow_mut();
        if let Some(i) = abertas.iter().position(|(a, _)| a == appid) {
            // De volta para o fim da fila só quando está perto de sair.
            if i < ABERTAS / 2 {
                let esta = abertas.remove(i);
                abertas.push(esta);
                return abertas.last().map(|(_, f)| f.clone());
            }
            return Some(abertas[i].1.clone());
        }
        let info = Rc::new(self.guardadas.abrir(*appid)?);
        if abertas.len() >= ABERTAS { abertas.remove(0); }
        abertas.push((*appid, info.clone()));
        Some(info)
    }

    pub fn contains_key(&self, appid: &u32) -> bool { self.guardadas.onde.contains_key(appid) }

    pub fn insert(&mut self, appid: u32, info: GameInfo) {
        debug_assert_eq!(appid, info.appid);
        // A mesma ficha de novo não gasta outro trecho.
        if self.get(&appid).is_some_and(|f| *f == info) { return; }
        self.guardadas.guardar(&info);
        self.abertas.get_mut().retain(|(a, _)| *a != appid);
    }

    /// As do disco chegaram. A que a tela já tinha é mais nova e fica.
    pub fn juntar(&mut self, mut do_disco: Guardadas) {
        // Entram as poucas de cá na pilha de lá, e não o contrário.
        std::mem::swap(&mut self.guardadas, &mut do_disco);
        for &appid in do_disco.onde.keys() {
            if let Some(info) = do_disco.abrir(appid) { self.guardadas.guardar(&info); }
        }
        self.abertas.get_mut().clear();
    }
}

/// Os pedaços que se repetem nos endereços das lojas. O número deles vai para a memória e não
/// para o disco: a ordem pode mudar de uma versão para outra.
const PEDACOS: [&str; 10] = [
    "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/",
    "https://shared.akamai.steamstatic.com/community_assets/images/apps/",
    "https://shared.cloudflare.steamstatic.com/store_item_assets/steam/apps/",
    "https://video.akamai.steamstatic.com/store_trailers/",
    "https://images.launchbox-app.com/",
    ".1920x1080.jpg?t=",
    "/dash_h264.mpd?t=",
    "/ss_",
    ".jpg",
    "https://",
];
/// O número do próprio jogo, no meio do endereço.
const O_JOGO: u8 = 0xFE;
/// Quarenta algarismos hexadecimais minúsculos, em vinte bytes.
const HEXA: u8 = 0xFF;

fn hexa(b: &[u8]) -> Option<[u8; 20]> {
    let casa = |c: u8| match c { b'0'..=b'9' => Some(c - b'0'), b'a'..=b'f' => Some(c - b'a' + 10), _ => None };
    let b = b.get(..40)?;
    let mut s = [0; 20];
    for (s, p) in s.iter_mut().zip(b.chunks_exact(2)) { *s = casa(p[0])? << 4 | casa(p[1])?; }
    Some(s)
}

/// Um endereço, com os pedaços conhecidos trocados por um byte. Endereço é ASCII; o que não for
/// vai inteiro, como texto.
fn por_endereco(b: &mut Vec<u8>, t: &str, jogo: &str) {
    if !t.is_ascii() {
        b.push(1);
        return por_texto(b, t);
    }
    b.push(0);
    let (inicio, resto) = (b.len(), t.as_bytes());
    let mut i = 0;
    while i < resto.len() {
        let r = &resto[i..];
        if let Some(n) = matches!(r[0], b'h' | b'.' | b'/').then(|| PEDACOS.iter().position(|p| r.starts_with(p.as_bytes()))).flatten() {
            b.push(0x80 + n as u8);
            i += PEDACOS[n].len();
        } else if let Some(h) = r[0].is_ascii_hexdigit().then(|| hexa(r)).flatten() {
            b.push(HEXA);
            b.extend_from_slice(&h);
            i += 40;
        } else if !jogo.is_empty() && r.starts_with(jogo.as_bytes()) {
            b.push(O_JOGO);
            i += jogo.len();
        } else {
            b.push(r[0]);
            i += 1;
        }
    }
    // O tamanho vem antes; quase sempre cabe num byte.
    let n = b.len() - inicio;
    let mut tamanho = Vec::with_capacity(4);
    por_tamanho(&mut tamanho, n);
    b.splice(inicio..inicio, tamanho);
}

fn tirar_endereco(b: &[u8], em: &mut usize, jogo: &str) -> String {
    let inteiro = b.get(*em) == Some(&1);
    *em += 1;
    if inteiro { return tirar_texto(b, em).to_string(); }
    let n = tirar_tamanho(b, em);
    let t = b.get(*em..em.saturating_add(n)).unwrap_or_default();
    *em += t.len();
    let mut s = String::with_capacity(160);
    let mut i = 0;
    while i < t.len() {
        match t[i] {
            HEXA => {
                for x in t.get(i + 1..i + 21).unwrap_or_default() {
                    s.push(char::from(b"0123456789abcdef"[(x >> 4) as usize]));
                    s.push(char::from(b"0123456789abcdef"[(x & 15) as usize]));
                }
                i += 20;
            }
            O_JOGO => s.push_str(jogo),
            c @ 0x80.. => s.push_str(PEDACOS.get((c - 0x80) as usize).copied().unwrap_or_default()),
            c => s.push(char::from(c)),
        }
        i += 1;
    }
    s.shrink_to_fit();
    s
}

/// Onde fica o byte das marcas no trecho, e qual delas é a da arte (ver `escrever`).
const MARCAS: usize = 4;
const HERO: u8 = 1;

fn escrever(info: &GameInfo, b: &mut Vec<u8>) {
    // SEM `..`: campo novo na ficha não compila até ganhar lugar aqui e em `ler`.
    let GameInfo {
        parcial, appid, name, description, developers, publishers, release, year, genres, metacritic, reviews, reviews_pct,
        reviews_total, controller, achievements_total, achievements, hero, screenshots, trailer, extras, hltb, horas_exatas, meta_slug,
        meta_criticas, meta_usuarios, meta_avaliacoes, meta_frase, meta_must, fundo, plataforma, lista_conquistas,
        conquistas_vistas, fonte_avaliacoes, jogadores, rev_lb,
    } = info;
    b.extend_from_slice(&appid.to_le_bytes());
    let jogo = appid.to_string();
    b.push([parcial, hero, extras, meta_must, conquistas_vistas, horas_exatas].iter().enumerate().fold(0, |s, (i, v)| s | u8::from(**v) << i));
    b.extend_from_slice(&[*metacritic, *reviews_pct, *controller, *meta_usuarios, *rev_lb]);
    for n in [reviews_total, achievements_total, meta_criticas, meta_avaliacoes] { por_tamanho(b, *n as usize); }
    for t in [name, description, developers, publishers, release, year, genres, reviews, meta_slug, meta_frase, plataforma, fonte_avaliacoes, jogadores] { por_texto(b, t); }
    por_endereco(b, trailer, &jogo);
    por_endereco(b, fundo, &jogo);
    por_tamanho(b, achievements.len());
    for (nome, icone) in achievements { por_texto(b, nome); por_endereco(b, icone, &jogo); }
    por_tamanho(b, screenshots.len());
    for s in screenshots { por_endereco(b, s, &jogo); }
    por_tamanho(b, hltb.len());
    for (rotulo, tempo) in hltb { por_texto(b, rotulo); por_texto(b, tempo); }
    por_tamanho(b, lista_conquistas.len());
    for (nome, descricao, icone, pct) in lista_conquistas {
        por_texto(b, nome);
        por_texto(b, descricao);
        por_endereco(b, icone, &jogo);
        b.extend_from_slice(&pct.to_le_bytes());
    }
}

fn ler(b: &[u8]) -> GameInfo {
    fn quatro(b: &[u8], em: &mut usize) -> [u8; 4] {
        let r = b.get(*em..*em + 4).and_then(|x| x.try_into().ok()).unwrap_or_default();
        *em += 4;
        r
    }
    let mut em = 0;
    let em = &mut em;
    let appid = u32::from_le_bytes(quatro(b, em));
    let jogo = &appid.to_string();
    let mut byte = || { *em += 1; b.get(*em - 1).copied().unwrap_or_default() };
    let (marcas, metacritic, reviews_pct, controller, meta_usuarios, rev_lb) = (byte(), byte(), byte(), byte(), byte(), byte());
    let marca = |i: u8| marcas >> i & 1 == 1;
    let [reviews_total, achievements_total, meta_criticas, meta_avaliacoes] = std::array::from_fn(|_| tirar_tamanho(b, em) as u32);
    let [name, description, developers, publishers, release, year, genres, reviews, meta_slug, meta_frase, plataforma, fonte_avaliacoes, jogadores] =
        std::array::from_fn(|_| tirar_texto(b, em).to_string());
    let trailer = tirar_endereco(b, em, jogo);
    let fundo = tirar_endereco(b, em, jogo);
    let achievements = (0..tirar_tamanho(b, em)).map(|_| (tirar_texto(b, em).to_string(), tirar_endereco(b, em, jogo))).collect();
    let screenshots = (0..tirar_tamanho(b, em)).map(|_| tirar_endereco(b, em, jogo)).collect();
    let hltb = (0..tirar_tamanho(b, em)).map(|_| (tirar_texto(b, em).to_string(), tirar_texto(b, em).to_string())).collect();
    let lista_conquistas = (0..tirar_tamanho(b, em))
        .map(|_| (tirar_texto(b, em).to_string(), tirar_texto(b, em).to_string(), tirar_endereco(b, em, jogo), f32::from_le_bytes(quatro(b, em))))
        .collect();
    GameInfo {
        parcial: marca(0), appid, name, description, developers, publishers, release, year, genres, metacritic, reviews, reviews_pct,
        reviews_total, controller, achievements_total, achievements, hero: marca(1), screenshots, trailer, extras: marca(2), hltb, horas_exatas: marca(5), meta_slug,
        meta_criticas, meta_usuarios, meta_avaliacoes, meta_frase, meta_must: marca(3), fundo, plataforma, lista_conquistas,
        conquistas_vistas: marca(4), fonte_avaliacoes, jogadores, rev_lb,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cheia() -> GameInfo {
        GameInfo {
            parcial: true, appid: 1005050, name: "Ângela 角".into(), description: "Um texto\ncom \"aspas\"".repeat(30), developers: "A, B".into(),
            publishers: "C".into(), release: "24/fev./2017".into(), year: "2017".into(), genres: "Ação · RPG".into(), metacritic: 87,
            reviews: "Muito positivas".into(), reviews_pct: 93, reviews_total: 835_865, controller: 2, achievements_total: 40,
            achievements: vec![
                ("Noémie".into(), "https://shared.akamai.steamstatic.com/community_assets/images/apps/1005050/ad200f265a19b9aac181b7179405993670bfc8c6.jpg".into()),
                (String::new(), String::new()),
            ],
            hero: true,
            screenshots: vec![
                "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/1005050/ss_e95657c6b447c224c4409f18e3f6f0ce0ebcbcc4.1920x1080.jpg?t=1667400026".into(),
                // Maiúsculas não são as da Steam: têm de voltar maiúsculas.
                "https://outro.exemplo/AD200F265A19B9AAC181B7179405993670BFC8C6/ação.jpg".into(),
                "https://outro.exemplo/AD200F265A19B9AAC181B7179405993670BFC8C6.png".into(),
                "ss_/ss_https://https://.jpg.jpg10050501005050".into(),
            ],
            trailer: "https://video.akamai.steamstatic.com/store_trailers/1005050/204958/8a870276230d0e68fecb77e7bf69db41386003fd/1751175145/dash_h264.mpd?t=1547724662".into(),
            extras: true, hltb: vec![("História".into(), "12 h 31 min".into())], horas_exatas: true, meta_slug: "x-y".into(), meta_criticas: 300, meta_usuarios: 85,
            meta_avaliacoes: u32::MAX, meta_frase: "Aclamação universal".into(), meta_must: true, fundo: "https://images.launchbox-app.com/a-b.jpg".into(),
            plataforma: "Sony Playstation 2".into(), lista_conquistas: vec![("n".into(), "d".into(), "https://i.exemplo/é.png".into(), 12.5)],
            conquistas_vistas: true, fonte_avaliacoes: "LaunchBox".into(), jogadores: "1-2".into(), rev_lb: 1,
        }
    }

    #[test]
    fn a_ficha_volta_igual() {
        for f in [cheia(), GameInfo::default(), GameInfo { hero: true, ..Default::default() }, GameInfo { appid: 7, trailer: "https://x/7/77/7.jpg".into(), ..Default::default() }] {
            let mut b = Vec::new();
            escrever(&f, &mut b);
            assert_eq!(ler(&b), f);
            // Um trecho cortado não derruba o Matrix.
            for n in 0..b.len() { let _ = ler(&b[..n]); }
        }
    }

    #[test]
    fn a_da_tela_vale_mais_que_a_do_disco_e_a_nova_troca_a_velha() {
        let f = |appid, name: &str| GameInfo { appid, name: name.into(), ..Default::default() };
        let mut tela = Fichas::default();
        tela.insert(1, f(1, "nova"));
        let mut disco = Guardadas::default();
        for i in 1..5000 { disco.guardar(&f(i, &format!("do disco {i}"))); }
        disco.enxugar();
        assert_eq!(tela.get(&1).unwrap().name, "nova");
        tela.juntar(disco);
        assert_eq!(tela.get(&1).unwrap().name, "nova");
        for i in 2..5000 { assert_eq!(tela.get(&i).unwrap().name, format!("do disco {i}")); }
        assert!(tela.contains_key(&4999) && !tela.contains_key(&5000) && tela.get(&5000).is_none());
        tela.insert(4999, f(4999, "refeita"));
        assert_eq!(tela.get(&4999).unwrap().name, "refeita");
        assert_eq!(tela.guardadas.len(), 4999);
        // A mesma de novo não ocupa outro trecho.
        let antes = tela.guardadas.blocos.bytes();
        tela.insert(4999, f(4999, "refeita"));
        assert_eq!(tela.guardadas.blocos.bytes(), antes);
    }
}

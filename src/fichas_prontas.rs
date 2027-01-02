//! AS FICHAS JÁ PRONTAS, NUM ARQUIVO SÓ. Eram 54 mil arquivos abertos e interpretados a cada abertura do Matrix para
//! encher a memória (`fichas::Guardadas`). Aqui vai para o disco o que já ficou pronto, e a listagem da pasta diz o
//! tamanho e a data de cada ficha: só a que mudou é aberta de novo.
//!
//! O ARQUIVO NUNCA É A VERDADE. Leva a marca do código que o fez e uma conta de cada pedaço: feito de outro jeito,
//! cortado ou com um byte trocado, vale como nenhum, e as fichas são lidas uma a uma, como sempre foi.
//!
//! A marca é do JEITO DE GUARDAR, e não do programa: quem atualiza o Matrix sem que a ficha mude aproveita o arquivo.
use crate::catalogo_guardado::{Escrita, Leitura};
use crate::fichas::Guardadas;
use crate::fichas_conferidas::{listar, Selo};
use crate::mapa_junto::{por_tamanho, tirar_tamanho};
use crate::sources::GameInfo;
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

const COMECO: &[u8; 8] = b"MTXFICHA";
/// Mudou o jeito de escrever: some um.
const FORMATO: u32 = 2;
/// A conta de todo o código de que os bytes guardados dependem: a ficha, como ela vira trecho e como o arquivo é
/// escrito. Mudou uma letra de um deles, e o que outra versão guardou não é lido.
const JEITO: u64 = {
    let codigo: [&[u8]; 6] = [
        include_bytes!("game_info.rs"), include_bytes!("fichas.rs"), include_bytes!("mapa_junto.rs"),
        include_bytes!("fichas_prontas.rs"), include_bytes!("fichas_conferidas.rs"), include_bytes!("catalogo_guardado.rs"),
    ];
    let (mut h, mut q) = (0xcbf2_9ce4_8422_2325_u64, 0);
    while q < codigo.len() {
        let mut i = 0;
        while i < codigo[q].len() {
            h = (h ^ codigo[q][i] as u64).wrapping_mul(0x0000_0100_0000_01b3);
            i += 1;
        }
        q += 1;
    }
    h
};
/// Com menos mudanças do que isto o arquivo não é refeito: abrir estas de novo custa menos do que gravar todas.
const MUDANCAS: usize = 400;
/// Com menos do que isto livre no disco, não é escrito: o espaço é da pessoa.
const LIVRE: u64 = 1 << 30;

/// Uma ficha do disco. `onde` é `None` na que não se deixa ler: enquanto não mudar, nem se tenta.
struct Uma { appid: u32, selo: Selo, onde: Option<u32> }

fn marca() -> String { format!("fichas prontas {FORMATO} {JEITO:016x}") }

fn ler_uma(arquivo: &Path, bytes: &mut Vec<u8>) -> Option<GameInfo> {
    use std::io::Read;
    bytes.clear();
    std::fs::File::open(arquivo).and_then(|mut f| f.read_to_end(bytes)).ok()?;
    serde_json::from_slice(bytes).ok()
}

/// O que há guardado: por arquivo, e os blocos em que os trechos estão.
fn abrir(arquivo: &Path, marca: &str) -> Option<(HashMap<u32, Uma>, Vec<Vec<u8>>)> {
    use std::io::Read;
    let f = std::fs::File::open(arquivo).ok()?;
    let resta = f.metadata().ok()?.len().checked_sub(8)?;
    let mut de = std::io::BufReader::with_capacity(1 << 16, f);
    let mut c = [0; 8];
    de.read_exact(&mut c).ok()?;
    if &c != COMECO { return None; }
    let mut l = Leitura { de, soma: 0, resta };
    if l.pedaco()? != marca.as_bytes() { return None; }
    let t = l.pedaco()?;
    let (mut em, mut r) = (0, HashMap::new());
    let (quantas, blocos) = (tirar_tamanho(&t, &mut em), tirar_tamanho(&t, &mut em));
    let linhas = t.get(em..)?;
    if linhas.len() != quantas.checked_mul(28)? { return None; }
    r.reserve(quantas);
    for x in linhas.chunks_exact(28) {
        let q = |i: usize| u32::from_le_bytes(x[i..i + 4].try_into().unwrap());
        let o = |i: usize| u64::from_le_bytes(x[i..i + 8].try_into().unwrap());
        r.insert(q(0), Uma { appid: q(4), selo: (o(8), o(16)), onde: Some(q(24)).filter(|n| *n != u32::MAX) });
    }
    let blocos = (0..blocos).map(|_| l.pedaco()).collect::<Option<Vec<_>>>()?;
    (l.resta == 0).then_some((r, blocos))
}

fn gravar(arquivo: &Path, marca: &str, todas: &HashMap<u32, Uma>, blocos: &[Vec<u8>]) -> std::io::Result<()> {
    let parcial = arquivo.with_extension("parcial");
    let feito = (|| {
        let mut f = std::io::BufWriter::with_capacity(1 << 16, std::fs::File::create(&parcial)?);
        f.write_all(COMECO)?;
        let mut e = Escrita { em: f, soma: 0 };
        e.pedaco(marca.as_bytes())?;
        let mut t = Vec::with_capacity(todas.len() * 28 + 16);
        por_tamanho(&mut t, todas.len());
        por_tamanho(&mut t, blocos.len());
        for (id, u) in todas {
            for n in [*id, u.appid] { t.extend_from_slice(&n.to_le_bytes()); }
            for n in [u.selo.0, u.selo.1] { t.extend_from_slice(&n.to_le_bytes()); }
            t.extend_from_slice(&u.onde.unwrap_or(u32::MAX).to_le_bytes());
        }
        e.pedaco(&t)?;
        for b in blocos { e.pedaco(b)?; }
        // No disco antes de tomar o lugar do outro: a luz cai.
        e.em.flush()?;
        e.em.get_ref().sync_all()?;
        std::fs::rename(&parcial, arquivo)
    })();
    if feito.is_err() { let _ = std::fs::remove_file(&parcial); }
    feito
}

/// As fichas da pasta, na memória. `tem_arte`: a arte desta ficha está no disco agora?
pub fn ler(raiz: &Path, tem_arte: impl Fn(u32) -> bool) -> Guardadas {
    ler_com(raiz, Some(&marca()), tem_arte).0
}

/// Também diz quantas foram abertas. Sem `marca` não se usa o arquivo nem se grava.
fn ler_com(raiz: &Path, marca: Option<&str>, tem_arte: impl Fn(u32) -> bool) -> (Guardadas, usize) {
    let (pasta, arquivo) = (raiz.join("detalhes-v3"), raiz.join("fichas-prontas.bin"));
    // A listagem vem ANTES das leituras: trocada no meio, a ficha não bate na próxima vez e é aberta de novo.
    let na_pasta = listar(&pasta);
    let (mut antes, blocos) = marca.and_then(|m| abrir(&arquivo, m)).unwrap_or_default();
    let mut prontas = Guardadas::de_blocos(blocos);
    let mut todas = HashMap::with_capacity(na_pasta.len());
    let (mut bytes, mut abertas) = (Vec::new(), 0);
    for (id, selo) in na_pasta {
        if let Some(u) = antes.remove(&id).filter(|u| u.selo == selo) {
            if let Some(onde) = u.onde { prontas.apontar(u.appid, onde); }
            todas.insert(id, u);
            continue;
        }
        abertas += 1;
        let info = ler_uma(&pasta.join(format!("{id}.json")), &mut bytes);
        let u = match info {
            Some(f) => Uma { appid: f.appid, selo, onde: Some(prontas.guardar(&f)) },
            None => Uma { appid: id, selo, onde: None },
        };
        todas.insert(id, u);
    }
    // As que sumiram da pasta (`antes`) ficam de fora: ninguém aponta para elas.
    let mudancas = abertas + antes.len();
    prontas.enxugar();
    prontas.acertar_artes(tem_arte);
    if let Some(m) = marca.filter(|_| mudancas > 0 && (mudancas >= MUDANCAS || !arquivo.exists()) && crate::download::livre_no_volume(raiz).is_none_or(|l| l > LIVRE)) {
        if let Err(e) = gravar(&arquivo, m, &todas, prontas.blocos()) { eprintln!("fichas: o arquivo pronto não foi gravado ({e})"); }
    }
    (prontas, abertas)
}

#[cfg(test)]
#[path = "fichas_prontas_testes.rs"]
mod tests;

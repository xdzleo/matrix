//! O ÍNDICE DE UM ARQUIVO FREEARC (`fg-01.bin`, `data1.doi`), lido sem desempacotar nada.
//!
//! PARA QUE SERVE: saber, ANTES de gastar minutos desempacotando, o que vai sair de cada parte.
//! O nome dos arquivos diz se o repack tem uma etapa que o caminho direto não faz (`.fgpack`), se
//! duas partes escrevem o mesmo arquivo (aí uma tem de esperar a outra) e quanto disco o jogo pede.
//!
//! O FORMATO, conferido num repack de verdade (AI: The Somnium Files, FitGirl): o fim do arquivo é
//! um descritor (`ArC\1`, tipo, compressor, tamanho aberto, tamanho guardado, CRC do conteúdo, CRC do
//! próprio descritor); ele aponta para o rodapé, que lista os blocos de controle; os de diretório
//! trazem os blocos de dados e os nomes. Rodapé e diretório vêm em `lzma` puro ou `storing`.
//!
//! NA DÚVIDA, `None`: qualquer coisa fora do esperado e quem chama segue como se não soubesse.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Um bloco de dados: o compressor e quanto ele tem guardado e aberto.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bloco {
    pub metodo: String,
    pub guardado: u64,
    pub aberto: u64,
    /// Onde ele começa no arquivo, e quantos arquivos (sem as pastas) saem dele.
    pub onde: u64,
    pub arquivos: usize,
}

/// O que sai de um arquivo FreeArc.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Indice {
    pub blocos: Vec<Bloco>,
    /// Caminho (com `/`) e tamanho de cada arquivo; pastas ficam de fora.
    pub arquivos: Vec<(String, u64)>,
}

impl Indice {
    pub fn aberto(&self) -> u64 {
        self.arquivos.iter().map(|(_, t)| t).sum()
    }
}

const ASSINATURA: &[u8] = b"ArC\x01";
/// Os tipos de bloco, como o FreeArc os grava (o número dobrado, por ser um inteiro variável).
const DIRETORIO: u64 = 3;
/// Um índice honesto tem poucos MB; daqui para cima é arquivo estragado pedindo memória.
const MAIOR_CONTROLE: u64 = 256 << 20;

struct Fita<'a>(&'a [u8]);

impl Fita<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (b, resto) = self.0.split_first()?;
        self.0 = resto;
        Some(*b)
    }
    /// Inteiro variável: tantos uns no fim do primeiro byte, tantos bytes a mais.
    fn numero(&mut self) -> Option<u64> {
        let a_mais = self.0.first()?.trailing_ones() as usize;
        let mut b = [0u8; 8];
        if a_mais == 8 {
            b.copy_from_slice(self.0.get(1..9)?);
            self.0 = &self.0[9..];
            return Some(u64::from_le_bytes(b));
        }
        b[..=a_mais].copy_from_slice(self.0.get(..=a_mais)?);
        self.0 = &self.0[a_mais + 1..];
        Some(u64::from_le_bytes(b) >> (a_mais + 1))
    }
    fn texto(&mut self) -> Option<String> {
        let fim = self.0.iter().position(|b| *b == 0)?;
        let t = String::from_utf8_lossy(&self.0[..fim]).into_owned();
        self.0 = &self.0[fim + 1..];
        Some(t)
    }
    /// Uma lista de `n`; `n` maior que o que resta é arquivo estragado, e não um pedido de memória.
    fn lista<T>(&mut self, n: usize, mut um: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        if n > self.0.len() {
            return None;
        }
        (0..n).map(|_| um(self)).collect()
    }
}

/// `lzma:mfbt4:d1m`, `lzma:16mb:normal:lc4`...: só o que a descompressão precisa saber.
fn abrir(dados: &[u8], metodo: &str, aberto: u64) -> Option<Vec<u8>> {
    if metodo == "storing" {
        return Some(dados.to_vec());
    }
    if aberto > MAIOR_CONTROLE || !metodo.starts_with("lzma") || metodo.contains('+') {
        return None;
    }
    let (mut lc, mut lp, mut pb) = (3u32, 0u32, 2u32);
    for p in metodo.split(':').skip(1) {
        let depois = |chave: &str| p.strip_prefix(chave).and_then(|v| v.parse::<u32>().ok());
        if let Some(v) = depois("lc") { lc = v; }
        if let Some(v) = depois("lp") { lp = v; }
        if let Some(v) = depois("pb") { pb = v; }
    }
    // Dicionário do tamanho do conteúdo: nunca se olha mais para trás do que isso.
    let dicionario = (aberto as u32).max(4096);
    let mut saida = Vec::with_capacity(aberto as usize);
    let leitor = lzma_rust2::LzmaReader::new(dados, aberto, lc, lp, pb, dicionario, None).ok()?;
    leitor.take(aberto).read_to_end(&mut saida).ok()?;
    (saida.len() as u64 == aberto).then_some(saida)
}

fn pedaco(f: &mut std::fs::File, onde: u64, quanto: u64) -> Option<Vec<u8>> {
    if quanto > MAIOR_CONTROLE {
        return None;
    }
    f.seek(SeekFrom::Start(onde)).ok()?;
    let mut b = vec![0u8; quanto as usize];
    f.read_exact(&mut b).ok()?;
    Some(b)
}

/// O índice inteiro; `None` se não é FreeArc ou se algo não bate.
pub fn ler(caminho: &Path) -> Option<Indice> {
    let mut f = std::fs::File::open(caminho).ok()?;
    let tamanho = f.metadata().ok()?.len();
    let cauda_em = tamanho.saturating_sub(4096);
    let cauda = pedaco(&mut f, cauda_em, tamanho - cauda_em)?;
    let onde = cauda.windows(4).rposition(|j| j == ASSINATURA)?;
    let mut d = Fita(&cauda[onde + 4..]);
    let _tipo = d.numero()?;
    let metodo = d.texto()?;
    let (aberto, guardado) = (d.numero()?, d.numero()?);
    let rodape_em = (cauda_em + onde as u64).checked_sub(guardado)?;
    let rodape = abrir(&pedaco(&mut f, rodape_em, guardado)?, &metodo, aberto)?;

    let mut indice = Indice::default();
    let mut r = Fita(&rodape);
    let quantos = r.numero()? as usize;
    for (tipo, metodo, atras, aberto, guardado) in r.lista(quantos, |r| {
        let bloco = (r.numero()?, r.texto()?, r.numero()?, r.numero()?, r.numero()?);
        r.0 = r.0.get(4..)?; // o CRC do bloco
        Some(bloco)
    })? {
        if tipo == DIRETORIO {
            let em = rodape_em.checked_sub(atras)?;
            let bytes = abrir(&pedaco(&mut f, em, guardado)?, &metodo, aberto)?;
            diretorio(&bytes, em, &mut indice)?;
        }
    }
    (!indice.arquivos.is_empty()).then_some(indice)
}

/// O bloco de diretório: tudo em colunas (as contas de cada bloco, os nomes, os tamanhos).
fn diretorio(bytes: &[u8], em: u64, indice: &mut Indice) -> Option<()> {
    let mut d = Fita(bytes);
    let blocos = d.numero()? as usize;
    let quantos = d.lista(blocos, Fita::numero)?;
    let metodos = d.lista(blocos, Fita::texto)?;
    // Contado para trás, a partir do próprio diretório.
    let atras = d.lista(blocos, Fita::numero)?;
    let guardados = d.lista(blocos, Fita::numero)?;
    let pastas = d.numero()? as usize;
    let pastas = d.lista(pastas, Fita::texto)?;
    let total = usize::try_from(quantos.iter().try_fold(0u64, |s, q| s.checked_add(*q))?).ok()?;
    let nomes = d.lista(total, Fita::texto)?;
    let na_pasta = d.lista(total, Fita::numero)?;
    let tamanhos = d.lista(total, Fita::numero)?;
    // A data (4 bytes) de cada um; depois, se é pasta.
    d.0 = d.0.get(total.checked_mul(4)?..)?;
    let e_pasta = d.lista(total, |d| d.byte().map(|b| b != 0))?;
    let mut i = 0usize;
    for (((q, metodo), guardado), atras) in quantos.iter().zip(metodos).zip(guardados).zip(atras) {
        let faixa = i..i + *q as usize;
        indice.blocos.push(Bloco {
            metodo,
            guardado,
            aberto: tamanhos[faixa.clone()].iter().sum(),
            onde: em.checked_sub(atras)?,
            arquivos: faixa.clone().filter(|j| !e_pasta[*j]).count(),
        });
        for j in faixa.filter(|j| !e_pasta[*j]) {
            let pasta = pastas.get(usize::try_from(na_pasta[j]).ok()?)?;
            let nome = if pasta.is_empty() { nomes[j].clone() } else { format!("{pasta}/{}", nomes[j]) };
            indice.arquivos.push((nome.replace('\\', "/"), tamanhos[j]));
        }
        i += *q as usize;
    }
    Some(())
}

#[cfg(test)]
pub(crate) mod testes {
    use super::*;

    /// Um pacote de verdade, só guardado (sem compressão), com os arquivos numa pasta.
    pub(crate) fn guardado(pasta: &str, arquivos: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tudo = ASSINATURA.to_vec();
        for (_, b) in arquivos { tudo.extend(*b); }
        let dados = tudo.len() - 4;
        let mut dir = Vec::new();
        for n in [1, arquivos.len()] { dir.extend(numero(n as u64)); }
        dir.extend(texto("storing"));
        for n in [dados, dados, 1] { dir.extend(numero(n as u64)); } // onde (para trás), guardado, pastas
        dir.extend(texto(pasta));
        for (n, _) in arquivos { dir.extend(texto(n)); }
        for _ in arquivos { dir.extend(numero(0)); }
        for (_, b) in arquivos { dir.extend(numero(b.len() as u64)); }
        dir.extend(vec![0; arquivos.len() * 5]);
        fechar(tudo, dir)
    }

    fn numero(n: u64) -> Vec<u8> {
        // Sempre na forma de nove bytes: é a que cabe em qualquer valor.
        std::iter::once(0xff).chain(n.to_le_bytes()).collect()
    }
    fn texto(t: &str) -> Vec<u8> {
        t.bytes().chain([0]).collect()
    }
    fn descritor(tipo: u8, conteudo: &[u8]) -> Vec<u8> {
        let mut d = ASSINATURA.to_vec();
        d.push(tipo * 2);
        d.extend(texto("storing"));
        d.extend(numero(conteudo.len() as u64));
        d.extend(numero(conteudo.len() as u64));
        d.extend([0; 8]);
        d
    }

    /// Um FreeArc sintético, sem compressão: dados, diretório, rodapé e os descritores.
    fn sintetico() -> Vec<u8> {
        let mut dir = Vec::new();
        for n in [2, 1, 2] { dir.extend(numero(n)); } // dois blocos: um arquivo (a pasta) e dois
        for m in ["storing", "srep:m3f+magic2"] { dir.extend(texto(m)); }
        for n in [0, 0, 0, 77] { dir.extend(numero(n)); } // onde, e guardado
        dir.extend(numero(2));
        for p in ["", "Dados\\som"] { dir.extend(texto(p)); }
        for a in ["Dados", "jogo.exe", "a.x5"] { dir.extend(texto(a)); }
        for n in [0, 0, 1, 0, 100, 5_000_000_000] { dir.extend(numero(n)); } // pasta de cada um, tamanho
        dir.extend([0; 12]);
        dir.extend([1, 0, 0]);
        dir.push(0);
        fechar(b"ArC\x01dados do jogo".to_vec(), dir)
    }

    /// Os dados, o diretório, o rodapé e os descritores.
    fn fechar(mut tudo: Vec<u8>, dir: Vec<u8>) -> Vec<u8> {
        let mut rodape = numero(1);
        rodape.extend(numero(DIRETORIO));
        rodape.extend(texto("storing"));
        let d = descritor(3, &dir);
        rodape.extend(numero((dir.len() + d.len()) as u64));
        rodape.extend(numero(dir.len() as u64));
        rodape.extend(numero(dir.len() as u64));
        rodape.extend([0; 4]);
        tudo.extend(dir);
        tudo.extend(d);
        let fim = descritor(4, &rodape);
        tudo.extend(rodape);
        tudo.extend(fim);
        tudo
    }

    fn em_disco(nome: &str, bytes: &[u8]) -> Option<Indice> {
        let p = std::env::temp_dir().join(format!("vitrine-freearc-{nome}-{}", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        let r = ler(&p);
        let _ = std::fs::remove_file(&p);
        r
    }

    #[test]
    fn o_indice_diz_o_que_vai_sair() {
        let i = em_disco("inteiro", &sintetico()).unwrap();
        assert_eq!(i.arquivos, [("jogo.exe".to_string(), 100), ("Dados/som/a.x5".to_string(), 5_000_000_000)], "sem as pastas, com `/`");
        assert_eq!(i.blocos[1], Bloco { metodo: "srep:m3f+magic2".into(), guardado: 77, aberto: 5_000_000_100, onde: 17, arquivos: 2 });
        assert_eq!(i.blocos[0].arquivos, 0, "o bloco que só tem a pasta");
        assert_eq!(i.aberto(), 5_000_000_100);
    }

    #[test]
    fn numero_de_todo_tamanho() {
        // Os bytes de verdade do rodapé do `fg-05.bin`: 0x0E1A8B em três bytes, 8 em um.
        let mut f = Fita(&[0x8b, 0x1a, 0x0e, 0x10, 0xff, 1, 0, 0, 0, 0, 0, 0, 0x80]);
        assert_eq!((f.numero(), f.numero(), f.numero(), f.numero()), (Some(115_537), Some(8), Some(0x8000_0000_0000_0001), None));
    }

    /// Estragado em qualquer ponto: `None` ou um índice, nunca um pânico.
    #[test]
    fn arquivo_estragado_nao_derruba() {
        let bom = sintetico();
        for corte in 0..bom.len() {
            let _ = em_disco("cortado", &bom[..corte]);
        }
        for onde in 20..bom.len() {
            let mut b = bom.clone();
            b[onde] ^= 0xff;
            let _ = em_disco("trocado", &b);
        }
        assert!(em_disco("outro", b"Rar!\x1a\x07 nada disto").is_none());
    }

    /// `VITRINE_FREEARC`: arquivos de verdade, separados por `;`.
    #[test]
    #[ignore = "VITRINE_FREEARC aponta para partes de um repack"]
    fn indice_de_verdade() {
        for p in std::env::var("VITRINE_FREEARC").unwrap().split(';').filter(|p| !p.is_empty()) {
            let t = std::time::Instant::now();
            let i = ler(Path::new(p)).expect(p);
            println!("{p}: {} arquivos, {} bytes, {:?} em {:?}", i.arquivos.len(), i.aberto(), i.blocos, t.elapsed());
        }
    }
}

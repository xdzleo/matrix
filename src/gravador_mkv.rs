//! O ARQUIVO .mkv DA GRAVAÇÃO, escrito na hora. O Windows sabe ler Matroska e não sabe gravar, e o formato fica
//! o mesmo de sempre por um motivo: cada pedaço vale sozinho, então uma gravação cortada no meio (o PC que
//! desliga) abre até onde chegou. Um MP4 comum, sem o fim, não abre.
//!
//! No fim entram a duração e o índice, para o tocador pular para qualquer ponto.
use std::io::{Result, Seek, SeekFrom, Write};

pub const VIDEO: u8 = 1;
pub const AUDIO: u8 = 2;

pub struct Faixas<'a> {
    /// `V_MPEG4/ISO/AVC` ou `V_MPEGH/ISO/HEVC`, e o cabeçalho do codificador já no formato do arquivo.
    pub codec: &'a str,
    pub cabecalho: &'a [u8],
    pub w: u32,
    pub h: u32,
    /// O cabeçalho do AAC; vazio, sem faixa de som.
    pub aac: &'a [u8],
}

pub struct Mkv<W: Write + Seek> {
    s: W,
    onde: u64,
    /// Onde começa o conteúdo do segmento: os lugares do índice contam daqui.
    raiz: u64,
    duracao_em: u64,
    /// O pedaço aberto: onde ele está e a hora dele, em ms.
    pedaco: Option<(u64, i64)>,
    indice: Vec<(i64, u64)>,
    fim: i64,
    info_em: u64,
    faixas_em: u64,
}

/// Um tamanho em 8 bytes; `None`, "até onde der", que é o que vale numa gravação cortada.
fn tamanho(n: Option<u64>) -> [u8; 8] {
    (n.unwrap_or(0x00FF_FFFF_FFFF_FFFF) | 0x0100_0000_0000_0000).to_be_bytes()
}

fn id(v: u32) -> Vec<u8> {
    v.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect()
}

fn caixa(i: u32, dentro: &[u8]) -> Vec<u8> {
    let mut v = id(i);
    if dentro.len() < 127 { v.push(0x80 | dentro.len() as u8) } else { v.extend(tamanho(Some(dentro.len() as u64))) }
    v.extend_from_slice(dentro);
    v
}

fn numero(i: u32, n: u64) -> Vec<u8> {
    let b = n.to_be_bytes();
    caixa(i, &b[(n.leading_zeros() as usize / 8).min(7)..])
}

const LUGARES: usize = 96;

impl<W: Write + Seek> Mkv<W> {
    pub fn novo(s: W, f: &Faixas) -> Result<Self> {
        let mut m = Self { s, onde: 0, raiz: 0, duracao_em: 0, pedaco: None, indice: Vec::new(), fim: 0, info_em: 0, faixas_em: 0 };
        let cab = [numero(0x4286, 1), numero(0x42F7, 1), numero(0x42F2, 4), numero(0x42F3, 8), caixa(0x4282, b"matroska"), numero(0x4287, 4), numero(0x4285, 2)].concat();
        m.por(&caixa(0x1A45_DFA3, &cab))?;
        m.por(&id(0x1853_8067))?;
        m.por(&tamanho(None))?;
        m.raiz = m.onde;
        // O lugar do sumário, preenchido no fim. Vazio, o tocador o ignora.
        m.por(&vazio(LUGARES))?;
        m.info_em = m.onde - m.raiz;
        let info = [numero(0x2A_D7B1, 1_000_000), caixa(0x4D80, b"Matrix"), caixa(0x5741, b"Matrix"), vazio(11)].concat();
        m.por(&caixa(0x1549_A966, &info))?;
        m.duracao_em = m.onde - 11;
        m.faixas_em = m.onde - m.raiz;
        // Matriz, transferência e primárias BT.709, faixa de vídeo: o que o conversor da placa faz.
        let cor = [numero(0x55B1, 1), numero(0x55B7, 1), numero(0x55B8, 2), numero(0x55B9, 1), numero(0x55BA, 1), numero(0x55BB, 1)].concat();
        let video = [numero(0xD7, VIDEO as u64), numero(0x73C5, 1), numero(0x83, 1), numero(0x9C, 0), caixa(0x86, f.codec.as_bytes()), caixa(0x63A2, f.cabecalho),
            caixa(0xE0, &[numero(0x9A, 2), numero(0xB0, f.w as u64), numero(0xBA, f.h as u64), caixa(0x55B0, &cor)].concat())].concat();
        let mut faixas = caixa(0xAE, &video);
        if !f.aac.is_empty() {
            let som = [numero(0xD7, AUDIO as u64), numero(0x73C5, 2), numero(0x83, 2), numero(0x9C, 0), caixa(0x86, b"A_AAC"), caixa(0x63A2, f.aac),
                caixa(0xE1, &[caixa(0xB5, &48000f64.to_be_bytes()), numero(0x9F, 2)].concat())].concat();
            faixas.extend(caixa(0xAE, &som));
        }
        m.por(&caixa(0x1654_AE6B, &faixas))?;
        Ok(m)
    }

    fn por(&mut self, b: &[u8]) -> Result<()> {
        self.s.write_all(b)?;
        self.onde += b.len() as u64;
        Ok(())
    }

    /// Um quadro ou um pedaço de som, na ordem do tempo (em centenas de nanossegundos).
    pub fn bloco(&mut self, faixa: u8, tempo: i64, chave: bool, dados: &[u8]) -> Result<()> {
        let ms = (tempo + 5000) / 10_000;
        let abre = match self.pedaco {
            None => true,
            // O quadro inteiro começa um pedaço, que é para onde o tocador pula; e a hora dentro dele cabe em 16 bits.
            Some((_, t)) => faixa == VIDEO && chave && ms > t || ms - t > 5000,
        };
        if abre {
            self.fechar_pedaco()?;
            let em = self.onde;
            self.por(&id(0x1F43_B675))?;
            self.por(&tamanho(None))?;
            self.por(&numero(0xE7, ms.max(0) as u64))?;
            self.pedaco = Some((em, ms.max(0)));
            if faixa == VIDEO && chave { self.indice.push((ms.max(0), em - self.raiz)); }
        }
        let t = self.pedaco.map_or(0, |p| p.1);
        self.por(&[0xA3])?;
        self.por(&tamanho(Some(dados.len() as u64 + 4)))?;
        let rel = (ms - t).clamp(-32768, 32767) as i16;
        self.por(&[0x80 | faixa, (rel >> 8) as u8, rel as u8, if chave { 0x80 } else { 0 }])?;
        self.por(dados)?;
        self.fim = self.fim.max(ms);
        Ok(())
    }

    /// Troca o que está escrito em `em` e volta para o fim.
    fn corrigir(&mut self, em: u64, b: &[u8]) -> Result<()> {
        self.s.seek(SeekFrom::Start(em))?;
        self.s.write_all(b)?;
        self.s.seek(SeekFrom::Start(self.onde))?;
        Ok(())
    }

    fn fechar_pedaco(&mut self) -> Result<()> {
        if let Some((em, _)) = self.pedaco.take() {
            self.corrigir(em + 4, &tamanho(Some(self.onde - em - 12)))?;
        }
        Ok(())
    }

    /// O índice, a duração e o sumário. `ate`: quando a gravação parou.
    pub fn terminar(mut self, ate: i64) -> Result<W> {
        self.fechar_pedaco()?;
        let indice_em = self.onde - self.raiz;
        let pontos: Vec<u8> = self.indice.iter().flat_map(|(t, em)| caixa(0xBB, &[numero(0xB3, *t as u64), caixa(0xB7, &[numero(0xF7, VIDEO as u64), numero(0xF1, *em)].concat())].concat())).collect();
        if !pontos.is_empty() { self.por(&caixa(0x1C53_BB6B, &pontos))?; }
        self.corrigir(self.raiz - 8, &tamanho(Some(self.onde - self.raiz)))?;
        let duracao = (self.fim as f64).max(ate as f64 / 1e4);
        self.corrigir(self.duracao_em, &caixa(0x4489, &duracao.to_be_bytes()))?;
        let aponta = |i: u32, em: u64| caixa(0x4DBB, &[caixa(0x53AB, &id(i)), numero(0x53AC, em)].concat());
        let mut lista = [aponta(0x1549_A966, self.info_em), aponta(0x1654_AE6B, self.faixas_em)].concat();
        if !pontos.is_empty() { lista.extend(aponta(0x1C53_BB6B, indice_em)); }
        let mut sumario = caixa(0x114D_9B74, &lista);
        sumario.extend(vazio(LUGARES - sumario.len()));
        self.corrigir(self.raiz, &sumario)?;
        self.s.flush()?;
        Ok(self.s)
    }
}

/// `n` bytes (de 2 a 128) que o tocador pula.
fn vazio(n: usize) -> Vec<u8> {
    let mut v = vec![0; n];
    (v[0], v[1]) = (0xEC, 0x80 | (n - 2) as u8);
    v
}

/* ---------------- do jeito do codificador para o do arquivo ---------------- */

/// As partes de um quadro, sem as marcas de início (00 00 01).
pub fn partes(b: &[u8]) -> Vec<&[u8]> {
    let mut v = Vec::new();
    let (mut i, mut desde) = (0, None);
    while i + 3 <= b.len() {
        // Quase nenhum byte é zero no meio de um quadro: olhando de três em três, a busca some na conta.
        if b[i + 2] > 1 { i += 3; continue; }
        if b[i] == 0 && b[i + 1] == 0 && b[i + 2] == 1 {
            if let Some(d) = desde { v.push(sem_zeros(&b[d..i])); }
            desde = Some(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    if let Some(d) = desde { v.push(sem_zeros(&b[d..])); }
    v.retain(|p| !p.is_empty());
    v
}

fn sem_zeros(mut b: &[u8]) -> &[u8] {
    while let [resto @ .., 0] = b { b = resto; }
    b
}

/// O quadro para o arquivo (cada parte com o tamanho na frente) e as partes de cabeçalho que vieram nele.
pub fn quadro(b: &[u8], hevc: bool) -> (Vec<u8>, Vec<&[u8]>) {
    let (mut q, mut cab) = (Vec::with_capacity(b.len() + 16), Vec::new());
    for p in partes(b) {
        let (tipo, de_cabecalho, marca) = if hevc { let t = p[0] >> 1 & 63; (t, (32..=34).contains(&t), t == 35) } else { let t = p[0] & 31; (t, t == 7 || t == 8, t == 9) };
        let _ = tipo;
        if de_cabecalho { cab.push(p); continue; }
        if marca { continue; }
        q.extend((p.len() as u32).to_be_bytes());
        q.extend_from_slice(p);
    }
    (q, cab)
}

/// O cabeçalho do H.264 no formato do arquivo (`avcC`).
pub fn avcc(cab: &[&[u8]]) -> Option<Vec<u8>> {
    let de = |t: u8| cab.iter().copied().filter(move |p| p[0] & 31 == t);
    let (sps, pps) = (de(7).next().filter(|s| s.len() > 4)?, de(8).next()?);
    let mut v = vec![1, sps[1], sps[2], sps[3], 0xFF, 0xE1];
    v.extend((sps.len() as u16).to_be_bytes());
    v.extend_from_slice(sps);
    v.push(1);
    v.extend((pps.len() as u16).to_be_bytes());
    v.extend_from_slice(pps);
    // Do High para cima o formato repete a cor: 4:2:0 de 8 bits.
    if matches!(sps[1], 100 | 110 | 122 | 144) { v.extend([0xFD, 0xF8, 0xF8, 0]); }
    Some(v)
}

/// O do HEVC (`hvcC`), 4:2:0 de 8 bits.
pub fn hvcc(cab: &[&[u8]]) -> Option<Vec<u8>> {
    let de = |t: u8| cab.iter().copied().find(move |p| p[0] >> 1 & 63 == t);
    let (vps, sps, pps) = (de(32)?, de(33)?, de(34)?);
    // Sem os bytes que o codificador põe para não imitar uma marca de início.
    let mut limpo = Vec::with_capacity(16);
    let mut zeros = 0;
    for &b in &sps[2..] {
        if zeros >= 2 && b == 3 { zeros = 0; continue; }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        limpo.push(b);
        if limpo.len() == 13 { break; }
    }
    if limpo.len() < 13 { return None; }
    let camadas = (limpo[0] >> 1 & 7) + 1;
    let mut v = vec![1];
    v.extend_from_slice(&limpo[1..13]);
    v.extend([0xF0, 0, 0xFC, 0xFD, 0xF8, 0xF8, 0, 0, camadas << 3 | (limpo[0] & 1) << 2 | 3, 3]);
    for (t, p) in [(32u8, vps), (33, sps), (34, pps)] {
        v.extend([0x80 | t, 0, 1]);
        v.extend((p.len() as u16).to_be_bytes());
        v.extend_from_slice(p);
    }
    Some(v)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn as_partes_do_quadro() {
        let b = [0u8, 0, 0, 1, 0x67, 1, 2, 3, 4, 0, 0, 1, 0x68, 9, 0, 0, 0, 1, 0x65, 0, 0, 3, 1, 7, 0, 0];
        assert_eq!(partes(&b), [&[0x67u8, 1, 2, 3, 4][..], &[0x68, 9], &[0x65, 0, 0, 3, 1, 7]]);
        let (q, cab) = quadro(&b, false);
        assert_eq!(q, [0, 0, 0, 6, 0x65, 0, 0, 3, 1, 7]);
        assert_eq!(avcc(&cab).unwrap(), [1, 1, 2, 3, 0xFF, 0xE1, 0, 5, 0x67, 1, 2, 3, 4, 1, 0, 2, 0x68, 9]);
        assert!(partes(&[1, 2, 3]).is_empty() && partes(&[]).is_empty() && avcc(&[]).is_none() && hvcc(&[]).is_none());
    }

    #[test]
    fn o_arquivo_tem_os_tamanhos_e_o_indice_certos() {
        let f = Faixas { codec: "V_MPEG4/ISO/AVC", cabecalho: &[1, 2, 3], w: 640, h: 360, aac: &[0x11, 0x90] };
        let mut m = Mkv::novo(std::io::Cursor::new(Vec::new()), &f).unwrap();
        m.bloco(VIDEO, 0, true, &[7; 200]).unwrap();
        m.bloco(AUDIO, 100_000, true, &[8; 30]).unwrap();
        m.bloco(VIDEO, 20_000_000, true, &[9; 10]).unwrap();
        let v = m.terminar(30_000_000).unwrap().into_inner();
        // O tamanho do segmento chega exatamente ao fim do arquivo, e o do primeiro pedaço ao começo do segundo.
        let acha = |b: &[u8], de: usize| de + v[de..].windows(b.len()).position(|w| w == b).unwrap();
        let ler = |em: usize| (u64::from_be_bytes(v[em..em + 8].try_into().unwrap()) & 0x00FF_FFFF_FFFF_FFFF) as usize;
        let s = acha(&[0x18, 0x53, 0x80, 0x67], 0) + 4;
        assert_eq!(s + 8 + ler(s), v.len());
        let c1 = acha(&[0x1F, 0x43, 0xB6, 0x75], s);
        let c2 = acha(&[0x1F, 0x43, 0xB6, 0x75], c1 + 4);
        assert_eq!(c1 + 12 + ler(c1 + 4), c2);
        let d = acha(&[0x44, 0x89, 0x88], s) + 3;
        assert_eq!(f64::from_be_bytes(v[d..d + 8].try_into().unwrap()), 3000.0);
        let i = acha(&[0x1C, 0x53, 0xBB, 0x6B], c2);
        assert_eq!(c2 + 12 + ler(c2 + 4), i);
        assert_eq!(v[i..].iter().filter(|b| **b == 0xBB).count(), 1 + 2, "dois pontos no índice");
    }
}

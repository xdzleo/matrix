//! O ÍNDICE DE UM VOLUME: como os nomes ficam guardados, o que mudou desde então e a busca. Nada
//! aqui fala com o disco além do próprio arquivo do índice; quem lê a MFT e o diário do NTFS é o
//! `indice_arquivos`.
//!
//! O TAMANHO É O QUE MANDA. São milhões de arquivos, e menos da metade dos nomes é diferente: cada
//! nome é guardado uma vez, seguido de quantos arquivos o têm, e cada arquivo é só o número da pasta
//! em que está (4 bytes). Isso mora num arquivo do disco, que o Windows mapeia: aberto, ele ocupa a
//! memória que o Windows já usava de cache; fechado, nada.
//!
//! O QUE MUDOU depois de o arquivo ser escrito fica na `Sobra`, na memória, enquanto a busca está
//! aberta, e num registro ao lado dele.
//!
//! O ARQUIVO PODE ESTAR ESTRAGADO (uma queda de energia, um disco ruim). Nada do que está nele serve
//! de endereço sem conferir: o pior que acontece é um resultado a menos.
use crate::smooth::busca::fold;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

/// Num arquivo da lista: ele é uma pasta.
const PASTA: u32 = 1 << 31;
/// A pasta que não se sabe qual é.
const NENHUMA: u32 = PASTA - 1;
/// De quantos em quantos nomes há um marco para achar o lugar.
const BLOCO: usize = 64;
const MAGICO: u64 = 0x3158_4449_5254_414D;

/* As marcas de uma pasta: quantas há acima dela, e o que ela guarda. */
const FUNDURA: u8 = 0x1f;
/// Do sistema ou de algum programa: aparece depois.
const LIXO: u8 = 0x20;
/// A lixeira do Windows: não aparece.
const LIXEIRA: u8 = 0x40;

/* ---------------- os nomes ---------------- */

/// O NTFS aceita metades de letra soltas, que não são texto: vão como estão, para o nome voltar igual.
pub fn em_bytes(largo: &[u16]) -> Vec<u8> {
    let mut v = Vec::with_capacity(largo.len());
    for c in char::decode_utf16(largo.iter().copied()) {
        match c {
            Ok(c) => v.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            Err(e) => {
                let u = e.unpaired_surrogate();
                v.extend([0xe0 | (u >> 12) as u8, 0x80 | (u >> 6 & 0x3f) as u8, 0x80 | (u & 0x3f) as u8]);
            }
        }
    }
    v
}

pub fn em_largo(b: &[u8]) -> Vec<u16> {
    if let Ok(s) = std::str::from_utf8(b) {
        return s.encode_utf16().collect();
    }
    let (mut v, mut i) = (Vec::with_capacity(b.len()), 0);
    while let Some(&a) = b.get(i) {
        let n = match a { 0..=0x7f => 1, 0xc0..=0xdf => 2, 0xe0..=0xef => 3, _ => 4 };
        let resto = b.get(i + 1..i + n).unwrap_or(&[]);
        let c = resto.iter().fold(if n == 1 { a as u32 } else { a as u32 & (0x7f >> n) }, |c, r| c << 6 | (*r & 0x3f) as u32);
        match char::from_u32(c) {
            Some(c) => v.extend_from_slice(c.encode_utf16(&mut [0; 2])),
            None => v.push(c as u16),
        }
        i += n;
    }
    v
}

fn baixo(b: u8) -> u8 {
    b.to_ascii_lowercase()
}

/// O nome desta pasta diz que o que há nela não é da pessoa?
fn marca_do_nome(nome: &[u8], na_raiz: bool) -> u8 {
    const NA_RAIZ: [&str; 8] = ["windows", "programdata", "windows.old", "system volume information", "recovery", "$windows.~bt", "$winreagent", "$sysreset"];
    const SEMPRE: [&str; 14] = ["appdata", "node_modules", ".git", ".cargo", ".rustup", ".gradle", ".nuget", "__pycache__", "site-packages", ".cache", "cache", "temp", "tmp", "winsxs"];
    let e = |l: &[&str]| l.iter().any(|n| nome.eq_ignore_ascii_case(n.as_bytes()));
    if na_raiz && nome.eq_ignore_ascii_case(b"$recycle.bin") {
        LIXO | LIXEIRA
    } else if e(&SEMPRE) || na_raiz && e(&NA_RAIZ) {
        LIXO
    } else {
        0
    }
}

fn marca_da_filha(nome: &[u8], da_mae: u8) -> u8 {
    let funda = ((da_mae & FUNDURA) + 1).min(FUNDURA);
    funda | da_mae & (LIXO | LIXEIRA) | marca_do_nome(nome, da_mae & FUNDURA == 0)
}

/* ---------------- a montagem ---------------- */

/// Quem o arquivo do índice diz que é.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cabeca {
    /// O volume, pelo número de série.
    pub serie: u64,
    /// O diário do NTFS e o ponto dele a partir do qual falta ler; 0 num volume sem diário.
    pub diario: u64,
    pub usn: i64,
    /// Quando foi montado, em segundos desde 1970.
    pub quando: u64,
}

/// Junta os nomes conforme eles vêm e, no fim, escreve o arquivo.
pub struct Obra {
    raiz: u64,
    texto: Vec<u8>,
    /// Onde cada nome começa no `texto`; o fim é o começo do seguinte.
    onde: Vec<u32>,
    /// O número de cada nome, pelo próprio nome (0: vazio).
    tabela: Vec<u32>,
    /// De cada arquivo, o nome (com a marca de pasta) e a pasta em que está.
    itens: Vec<(u32, u32)>,
    /// O número da pasta no NTFS, o nome e a mãe.
    pastas: Vec<(u64, u32, u32)>,
}

fn mistura(b: &[u8]) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    let mut h = b.len() as u64;
    let mut p = b.chunks_exact(8);
    for c in &mut p {
        h = (h.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(K);
    }
    for c in p.remainder() {
        h = (h.rotate_left(5) ^ *c as u64).wrapping_mul(K);
    }
    h ^ h >> 32
}

fn erro(s: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::Other, s)
}

impl Obra {
    /// `cabem`: até quantos arquivos podem vir, para a memória não ser pedida em dobro.
    pub fn nova(raiz: u64, cabem: usize) -> Obra {
        Obra { raiz, texto: Vec::new(), onde: vec![0], tabela: vec![0; 1 << 16], itens: Vec::with_capacity(cabem), pastas: Vec::new() }
    }

    fn nome(&self, n: usize) -> &[u8] {
        &self.texto[self.onde[n] as usize..self.onde[n + 1] as usize]
    }

    fn numero(&mut self, nome: &[u8]) -> u32 {
        if self.onde.len() * 3 > self.tabela.len() * 2 {
            let mut maior = vec![0; self.tabela.len() * 2];
            for n in 0..self.onde.len() - 1 {
                let mut i = mistura(self.nome(n)) as usize & (maior.len() - 1);
                while maior[i] != 0 {
                    i = (i + 1) & (maior.len() - 1);
                }
                maior[i] = n as u32 + 1;
            }
            self.tabela = maior;
        }
        let mut i = mistura(nome) as usize & (self.tabela.len() - 1);
        while self.tabela[i] != 0 {
            if self.nome(self.tabela[i] as usize - 1) == nome {
                return self.tabela[i] - 1;
            }
            i = (i + 1) & (self.tabela.len() - 1);
        }
        self.texto.extend_from_slice(nome);
        self.onde.push(self.texto.len() as u32);
        self.tabela[i] = self.onde.len() as u32 - 1;
        self.tabela[i] - 1
    }

    pub fn por(&mut self, frn: u64, mae: u64, nome: &[u8], pasta: bool) {
        // Os endereços são de 32 bits: 3 GB só de nomes diferentes não existem num disco de verdade.
        if frn == self.raiz || nome.is_empty() || self.texto.len() > 3 << 30 {
            return;
        }
        let n = self.numero(nome);
        self.itens.push((if pasta { n | PASTA } else { n }, mae as u32));
        if pasta {
            self.pastas.push((frn, n, mae as u32));
        }
    }

    pub fn quantos(&self) -> usize {
        self.itens.len()
    }

    /// Escreve o índice em `para`.
    pub fn gravar(mut self, para: &Path, cabeca: Cabeca) -> std::io::Result<()> {
        self.tabela = Vec::new();
        self.pastas.push((self.raiz, NENHUMA, NENHUMA));
        self.pastas.sort_unstable();
        let nomes = self.onde.len() - 1;

        // De que pasta é cada número do NTFS.
        let mut de = vec![NENHUMA; self.pastas.iter().map(|p| p.0 as u32).max().unwrap_or(0) as usize + 1];
        for (i, p) in self.pastas.iter().enumerate() {
            de[p.0 as u32 as usize] = i as u32;
        }
        let achar = |n: u32| de.get(n as usize).copied().unwrap_or(NENHUMA);
        let marcas = marcas(self.pastas.len(), |i| achar(self.pastas[i].2), |i| if self.pastas[i].1 == NENHUMA { &[] } else { self.nome(self.pastas[i].1 as usize) });

        // Os nomes em ordem. As primeiras letras vão junto: comparar no texto seria ir longe na memória.
        let mut ordem: Vec<(u64, u32)> = (0..nomes)
            .map(|n| {
                let (mut c, b) = ([0; 8], self.nome(n));
                let k = b.len().min(8);
                c[..k].copy_from_slice(&b[..k]);
                (u64::from_be_bytes(c), n as u32)
            })
            .collect();
        ordem.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| self.nome(a.1 as usize).cmp(self.nome(b.1 as usize))));

        // Os arquivos de cada nome, juntos.
        let mut quantos = vec![0u32; nomes];
        self.itens.iter().for_each(|i| quantos[(i.0 & !PASTA) as usize] += 1);
        let mut vez = vec![0u32; nomes];
        let mut soma = 0;
        for (_, n) in &ordem {
            vez[*n as usize] = soma;
            soma += quantos[*n as usize];
        }
        let mut arquivos = vec![0u32; self.itens.len()];
        for (n, mae) in &self.itens {
            let v = &mut vez[(n & !PASTA) as usize];
            arquivos[*v as usize] = achar(*mae) | n & PASTA;
            *v += 1;
        }
        self.itens = Vec::new();
        drop(de);

        let mut f = Saida { f: std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(para)?), n: 0 };
        f.por(&[0; TOPO])?;
        let (mut blocos, mut especiais, mut lugar) = (Vec::new(), Vec::new(), vez);
        let mut i = 0u32;
        for (k, (_, n)) in ordem.iter().enumerate() {
            let (n, pos) = (*n as usize, (f.n - TOPO as u64) as u32);
            let nome = self.nome(n);
            if k % BLOCO == 0 {
                blocos.extend([pos, i]);
            }
            if !nome.is_ascii() {
                especiais.extend([pos, i]);
            }
            f.por(nome)?;
            // Quantos o têm além de um, de três em três bits, em bytes que não aparecem em texto nenhum.
            let mut resto = quantos[n] - 1;
            while resto > 0 {
                f.por(&[0xf8 | (resto & 7) as u8])?;
                resto >>= 3;
            }
            f.por(&[0])?;
            lugar[n] = pos;
            i += quantos[n];
        }
        let texto = f.n - TOPO as u64;
        let mut s = Secoes { texto, blocos: blocos.len() as u64, especiais: especiais.len() as u64, arquivos: arquivos.len() as u64, pastas: self.pastas.len() as u64, ..Default::default() };
        s.raiz = self.pastas.iter().position(|p| p.0 == self.raiz).unwrap_or(0) as u64;
        f.alinhar()?;
        f.por(bytes_de(&self.pastas.iter().map(|p| p.0).collect::<Vec<u64>>()))?;
        for v in [&blocos, &especiais, &arquivos] {
            f.por(bytes_de(v))?;
            f.alinhar()?;
        }
        // A mãe de cada pasta não se guarda duas vezes por gosto: um resultado sobe por elas.
        let mut de = HashMap::with_capacity(self.pastas.len());
        self.pastas.iter().enumerate().for_each(|(i, p)| drop(de.insert(p.0 as u32, i as u32)));
        f.por(bytes_de(&self.pastas.iter().map(|p| de.get(&p.2).copied().unwrap_or(NENHUMA)).collect::<Vec<u32>>()))?;
        f.alinhar()?;
        f.por(bytes_de(&self.pastas.iter().map(|p| if p.1 == NENHUMA { u32::MAX } else { lugar[p.1 as usize] }).collect::<Vec<u32>>()))?;
        f.alinhar()?;
        f.por(&marcas)?;
        let mut arquivo = f.f.into_inner().map_err(|e| e.into_error())?;
        let topo = s.topo(&cabeca, f.n);
        arquivo.seek(SeekFrom::Start(0))?;
        arquivo.write_all(bytes_de(&topo))?;
        arquivo.sync_all()
    }
}

/// As marcas de cada pasta, que descem da mãe para as filhas.
fn marcas<'a>(n: usize, mae: impl Fn(usize) -> u32, nome: impl Fn(usize) -> &'a [u8]) -> Vec<u8> {
    const FALTA: u8 = 0x80;
    let mut v = vec![FALTA; n];
    let mut pilha = Vec::new();
    for i in 0..n {
        let mut a = i;
        // Sobe até quem já se sabe; uma volta sem fim (um disco estragado) para na conta.
        while v[a] == FALTA && pilha.len() <= 1024 {
            pilha.push(a);
            match mae(a) as usize {
                m if m < n && m != a => a = m,
                _ => break,
            }
        }
        while let Some(p) = pilha.pop() {
            if v[p] == FALTA {
                let m = mae(p) as usize;
                v[p] = if m < n && m != p && v[m] != FALTA { marca_da_filha(nome(p), v[m]) } else { 0 };
            }
        }
    }
    v
}

/* ---------------- o arquivo ---------------- */

const TOPO: usize = 128;

struct Saida {
    f: std::io::BufWriter<std::fs::File>,
    n: u64,
}
impl Saida {
    fn por(&mut self, b: &[u8]) -> std::io::Result<()> {
        self.n += b.len() as u64;
        self.f.write_all(b)
    }
    fn alinhar(&mut self) -> std::io::Result<()> {
        let falta = self.n.next_multiple_of(8) - self.n;
        self.por(&[0; 8][..falta as usize])
    }
}

/// Números que podem ser lidos como bytes e de volta.
trait Numero: Copy {}
impl Numero for u32 {}
impl Numero for u64 {}

fn bytes_de<T: Numero>(v: &[T]) -> &[u8] {
    // SAFETY: inteiros não têm vãos nem valor proibido.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), std::mem::size_of_val(v)) }
}

/// Quantos há em cada parte do arquivo, na ordem em que estão.
#[derive(Clone, Copy, Debug, Default)]
struct Secoes {
    texto: u64,
    blocos: u64,
    especiais: u64,
    arquivos: u64,
    pastas: u64,
    raiz: u64,
}

impl Secoes {
    fn topo(&self, c: &Cabeca, tamanho: u64) -> [u64; TOPO / 8] {
        let mut t = [0; TOPO / 8];
        t[..13].copy_from_slice(&[MAGICO, tamanho, c.serie, c.diario, c.usn as u64, c.quando, self.texto, self.blocos, self.especiais, self.arquivos, self.pastas, self.raiz, 0]);
        t[TOPO / 8 - 1] = mistura(bytes_de(&t[..TOPO / 8 - 1]));
        t
    }
}

/// O arquivo do índice, mapeado: só ocupa memória o que se lê, e o Windows a toma de volta quando quer.
pub struct Mapa {
    base: *const u8,
    tamanho: usize,
    pub cabeca: Cabeca,
    s: Secoes,
    /// Onde começam: pastas, blocos, especiais, arquivos, mães, nomes das pastas, marcas.
    em: [usize; 7],
}
// SAFETY: só leitura, e o endereço vale até o `drop`.
unsafe impl Send for Mapa {}
unsafe impl Sync for Mapa {}

impl Drop for Mapa {
    fn drop(&mut self) {
        use windows::Win32::System::Memory::{UnmapViewOfFile, MEMORY_MAPPED_VIEW_ADDRESS};
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.base as *mut _ });
        }
    }
}

impl Mapa {
    pub fn abrir(onde: &Path) -> std::io::Result<Mapa> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{Foundation::*, System::Memory::*};
        let f = std::fs::File::open(onde)?;
        let tamanho = f.metadata()?.len() as usize;
        if tamanho < TOPO {
            return Err(erro("índice curto demais"));
        }
        let base = unsafe {
            let m = CreateFileMappingW(HANDLE(f.as_raw_handle()), None, PAGE_READONLY, 0, 0, None)?;
            let v = MapViewOfFile(m, FILE_MAP_READ, 0, 0, 0);
            let _ = CloseHandle(m);
            if v.Value.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            v.Value as *const u8
        };
        // Daqui em diante, o `drop` desfaz o mapa.
        let mut m = Mapa { base, tamanho, cabeca: Cabeca::default(), s: Secoes::default(), em: [0; 7] };
        let t: [u64; TOPO / 8] = m.parte::<u64>(0, TOPO / 8).try_into().map_err(|_| erro("índice sem topo"))?;
        if t[0] != MAGICO || t[1] != tamanho as u64 || t[TOPO / 8 - 1] != mistura(bytes_de(&t[..TOPO / 8 - 1])) {
            return Err(erro("índice de outra versão ou pela metade"));
        }
        m.cabeca = Cabeca { serie: t[2], diario: t[3], usn: t[4] as i64, quando: t[5] };
        m.s = Secoes { texto: t[6], blocos: t[7], especiais: t[8], arquivos: t[9], pastas: t[10], raiz: t[11] };
        let mut n = TOPO as u64 + m.s.texto;
        for (i, (quantos, lado)) in [(m.s.pastas, 8), (m.s.blocos, 4), (m.s.especiais, 4), (m.s.arquivos, 4), (m.s.pastas, 4), (m.s.pastas, 4), (m.s.pastas, 1)].into_iter().enumerate() {
            n = n.next_multiple_of(8);
            m.em[i] = n as usize;
            n += quantos * lado;
        }
        if n != tamanho as u64 {
            return Err(erro("índice com partes que não fecham"));
        }
        Ok(m)
    }

    fn parte<T: Numero>(&self, em: usize, n: usize) -> &[T] {
        if em % std::mem::align_of::<T>() != 0 || em.saturating_add(n.saturating_mul(std::mem::size_of::<T>())) > self.tamanho {
            return &[];
        }
        // SAFETY: dentro do mapa, alinhado, e qualquer valor serve.
        unsafe { std::slice::from_raw_parts(self.base.add(em).cast(), n) }
    }
    fn texto(&self) -> &[u8] {
        // SAFETY: `abrir` conferiu que o texto cabe no arquivo.
        unsafe { std::slice::from_raw_parts(self.base.add(TOPO), self.s.texto as usize) }
    }
    fn frns(&self) -> &[u64] {
        self.parte(self.em[0], self.s.pastas as usize)
    }
    fn blocos(&self) -> &[u32] {
        self.parte(self.em[1], self.s.blocos as usize)
    }
    fn especiais(&self) -> &[u32] {
        self.parte(self.em[2], self.s.especiais as usize)
    }
    fn arquivos(&self) -> &[u32] {
        self.parte(self.em[3], self.s.arquivos as usize)
    }
    fn maes(&self) -> &[u32] {
        self.parte(self.em[4], self.s.pastas as usize)
    }
    fn nomes_das_pastas(&self) -> &[u32] {
        self.parte(self.em[5], self.s.pastas as usize)
    }
    fn marca(&self, i: u32) -> Option<u8> {
        // SAFETY: a última parte vai até o fim do arquivo, e o índice é conferido.
        ((i as u64) < self.s.pastas).then(|| unsafe { *self.base.add(self.em[6] + i as usize) })
    }

    pub fn tamanho(&self) -> usize {
        self.tamanho
    }
    pub fn quantos(&self) -> usize {
        self.s.arquivos as usize
    }

    /// O nome que começa em `pos`, quantos arquivos o têm e onde começa o seguinte.
    fn nome_em(&self, pos: usize) -> Option<(&[u8], u32, usize)> {
        let t = self.texto().get(pos..)?;
        let fim = memchr::memchr(0, t)?;
        let mut n = fim;
        let mut quantos = 0u32;
        while n > 0 && t[n - 1] >= 0xf8 {
            n -= 1;
            quantos = quantos << 3 | (t[n] & 7) as u32;
        }
        Some((&t[..n], quantos.saturating_add(1), pos + fim + 1))
    }

    /// O número do primeiro arquivo com este nome, e quantos são.
    fn do_nome(&self, nome: &[u8]) -> Option<(u32, u32)> {
        let b = self.blocos();
        let (mut de, mut ate) = (0, b.len() / 2);
        while ate - de > 1 {
            let meio = (de + ate) / 2;
            if self.nome_em(b[meio * 2] as usize)?.0 <= nome { de = meio } else { ate = meio }
        }
        let (mut pos, mut i) = (*b.get(de * 2)? as usize, *b.get(de * 2 + 1)?);
        for _ in 0..BLOCO {
            let (n, quantos, seguinte) = self.nome_em(pos)?;
            if n >= nome {
                return (n == nome).then_some((i, quantos));
            }
            (pos, i) = (seguinte, i.checked_add(quantos)?);
        }
        None
    }

    fn da_pasta(&self, frn: u64) -> Option<u32> {
        self.frns().binary_search(&frn).ok().map(|i| i as u32)
    }
}

/* ---------------- o que mudou ---------------- */

/// Um arquivo apareceu num lugar (`poe`) ou saiu dele.
#[derive(Clone, Debug, PartialEq)]
pub struct Evento {
    pub poe: bool,
    pub pasta: bool,
    pub frn: u64,
    pub mae: u64,
    pub nome: Vec<u8>,
}

struct Novo {
    nome: Arc<[u8]>,
    mae: u32,
    pasta: bool,
    vivo: bool,
}

/// O que o arquivo do índice não sabe.
#[derive(Default)]
struct Sobra {
    novos: Vec<Novo>,
    por_lugar: HashMap<(u32, Arc<[u8]>), usize>,
    /// Os arquivos do índice que não estão mais lá.
    mortos: HashSet<u32>,
    /// As pastas que nasceram depois: o número delas segue o das do índice.
    pastas: Vec<(u64, Arc<[u8]>, u32)>,
    da_pasta: HashMap<u64, u32>,
    /// As do índice que mudaram de nome ou de lugar.
    mudadas: HashMap<u32, (Arc<[u8]>, u32)>,
}

pub struct Volume {
    /// `C:`, ou a pasta de onde a leitura partiu.
    pub raiz: String,
    /// Dá para conferir se o arquivo ainda existe sem acordar um disco de fora.
    pub confere: bool,
    pub mapa: Mapa,
    s: Sobra,
}

impl Volume {
    pub fn novo(raiz: String, confere: bool, mapa: Mapa) -> Volume {
        Volume { raiz, confere, mapa, s: Sobra::default() }
    }

    fn numero_da_pasta(&mut self, frn: u64) -> u32 {
        if let Some(i) = self.mapa.da_pasta(frn).or_else(|| self.s.da_pasta.get(&frn).copied()) {
            return i;
        }
        // O filho pode vir antes da mãe: ela fica sem nome até chegar.
        let i = self.mapa.s.pastas as u32 + self.s.pastas.len() as u32;
        self.s.pastas.push((frn, Arc::from(&[][..]), NENHUMA));
        self.s.da_pasta.insert(frn, i);
        i
    }

    /// O arquivo do índice que está neste lugar.
    fn no_indice(&self, mae: u32, nome: &[u8]) -> Option<u32> {
        let (de, n) = self.mapa.do_nome(nome)?;
        let v = self.mapa.arquivos().get(de as usize..(de as usize).checked_add(n as usize)?)?;
        v.iter().position(|a| a & !PASTA == mae).map(|i| de + i as u32)
    }

    pub fn aplicar(&mut self, e: &Evento) {
        if e.nome.is_empty() {
            return;
        }
        let mae = self.numero_da_pasta(e.mae);
        let nome: Arc<[u8]> = Arc::from(&e.nome[..]);
        if e.poe && e.pasta {
            let i = self.numero_da_pasta(e.frn);
            match i.checked_sub(self.mapa.s.pastas as u32) {
                Some(n) => (self.s.pastas[n as usize].1, self.s.pastas[n as usize].2) = (nome.clone(), mae),
                None => drop(self.s.mudadas.insert(i, (nome.clone(), mae))),
            }
        }
        let velho = self.no_indice(mae, &e.nome);
        if let Some(v) = velho {
            if e.poe { self.s.mortos.remove(&v) } else { self.s.mortos.insert(v) };
            return;
        }
        match self.s.por_lugar.get(&(mae, nome.clone())) {
            Some(&i) => (self.s.novos[i].vivo, self.s.novos[i].pasta) = (e.poe, e.pasta),
            None if e.poe => {
                self.s.por_lugar.insert((mae, nome.clone()), self.s.novos.len());
                self.s.novos.push(Novo { nome, mae, pasta: e.pasta, vivo: true });
            }
            None => {}
        }
    }

    /// Quanto já mudou desde a montagem.
    pub fn mudancas(&self) -> usize {
        self.s.novos.len() + self.s.mortos.len() + self.s.mudadas.len()
    }

    /// O nome e a mãe de uma pasta, como estão agora.
    fn pasta(&self, i: u32) -> Option<(&[u8], u32)> {
        if let Some(n) = i.checked_sub(self.mapa.s.pastas as u32) {
            return self.s.pastas.get(n as usize).map(|p| (&p.1[..], p.2));
        }
        if let Some(m) = self.s.mudadas.get(&i) {
            return Some((&m.0, m.1));
        }
        let mae = *self.mapa.maes().get(i as usize)?;
        Some((self.mapa.nome_em(*self.mapa.nomes_das_pastas().get(i as usize)? as usize).map_or(&[][..], |n| n.0), mae))
    }

    fn marca(&self, i: u32) -> u8 {
        let mut nomes = Vec::new();
        let mut i = i;
        let mut m = loop {
            if !self.s.mudadas.contains_key(&i) {
                if let Some(m) = self.mapa.marca(i) {
                    break m;
                }
            }
            match self.pasta(i) {
                Some((nome, mae)) if nomes.len() < 256 => {
                    nomes.push(nome);
                    i = mae;
                }
                _ => break 0,
            }
        };
        while let Some(n) = nomes.pop() {
            m = marca_da_filha(n, m);
        }
        m
    }

    /// O caminho por extenso; `None` se a pasta não se sabe onde está ou está na lixeira.
    fn caminho(&self, mae: u32, nome: &[u8]) -> Option<Vec<u16>> {
        let (mut partes, mut i) = (vec![nome], mae);
        while i as u64 != self.mapa.s.raiz {
            let (n, m) = self.pasta(i)?;
            if n.is_empty() || partes.len() > 512 {
                return None;
            }
            partes.push(n);
            i = m;
        }
        if marca_do_nome(partes[partes.len() - 1], true) & LIXEIRA != 0 {
            return None;
        }
        let mut v: Vec<u16> = self.raiz.encode_utf16().collect();
        for p in partes.iter().rev() {
            v.push(b'\\' as u16);
            v.extend(em_largo(p));
        }
        Some(v)
    }

    /// Entrega tudo o que há agora a uma montagem nova: o que mudou deixa de ser sobra.
    pub fn refazer(&self) -> Obra {
        let raiz = self.mapa.frns().get(self.mapa.s.raiz as usize).copied().unwrap_or(0);
        let mut o = Obra::nova(raiz, self.mapa.quantos() + self.s.novos.len());
        let frn = |i: u32| match i.checked_sub(self.mapa.s.pastas as u32) {
            Some(n) => self.s.pastas.get(n as usize).map(|p| p.0),
            None => self.mapa.frns().get(i as usize).copied(),
        };
        // De cada pasta, pelo lugar dela: o arquivo do índice não diz o número do NTFS.
        let mut pastas: HashMap<(u32, &[u8]), u64> = HashMap::with_capacity(self.mapa.s.pastas as usize + self.s.pastas.len());
        for i in 0..self.mapa.s.pastas as u32 + self.s.pastas.len() as u32 {
            if let (Some((nome, mae)), Some(f)) = (self.pasta(i), frn(i)) {
                pastas.insert((mae, nome), f);
            }
        }
        let mut por = |mae: u32, nome: &[u8], pasta: bool| {
            let Some(m) = frn(mae) else { return };
            match pasta {
                true => pastas.get(&(mae, nome)).into_iter().for_each(|f| o.por(*f, m, nome, true)),
                false => o.por(u64::MAX, m, nome, false),
            }
        };
        let (mut pos, mut i) = (0, 0u32);
        while let Some((nome, n, seguinte)) = self.mapa.nome_em(pos) {
            for a in i..i.saturating_add(n) {
                let Some(v) = self.mapa.arquivos().get(a as usize) else { break };
                if !self.s.mortos.contains(&a) {
                    por(v & !PASTA, nome, v & PASTA != 0);
                }
            }
            (pos, i) = (seguinte, i.saturating_add(n));
        }
        self.s.novos.iter().filter(|n| n.vivo).for_each(|n| por(n.mae, &n.nome, n.pasta));
        o
    }
}

/* ---------------- a busca ---------------- */

/// O que se digitou, já sem maiúscula nem acento.
pub struct Consulta {
    palavras: Vec<Vec<char>>,
    /// Tudo junto, para o nome igual.
    inteiro: Vec<char>,
    /// A palavra mais longa, que procura no texto; nenhuma, se há letra de outro alfabeto.
    agulha: Option<Vec<u8>>,
}

/// O acento que vem solto, depois da letra (nomes que nasceram num Mac).
fn solto(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c)
}

impl Consulta {
    /// `None`: ainda é pouco para procurar. Uma letra só está em quase todos os nomes.
    pub fn nova(texto: &str) -> Option<Consulta> {
        let palavras: Vec<Vec<char>> = texto.split_whitespace().map(|p| p.chars().filter(|c| !solto(*c)).map(fold).collect()).collect();
        if palavras.iter().map(Vec::len).max()? < 2 {
            return None;
        }
        let ascii = palavras.iter().flatten().all(char::is_ascii);
        let agulha = ascii.then(|| palavras.iter().max_by_key(|p| p.len()).unwrap().iter().map(|c| *c as u8).collect());
        Some(Consulta { inteiro: palavras.join(&' '), palavras, agulha })
    }

    /// Quanto o nome tem a ver com o que se digitou; `None`: falta alguma palavra.
    pub fn nota(&self, nome: &[u8]) -> Option<i32> {
        if nome.is_ascii() {
            if self.agulha.is_none() {
                return None;
            }
            return self.nota_de(nome.len(), |i| baixo(nome[i]) as char, |i| {
                let (a, b) = (nome[i - 1], nome[i]);
                !a.is_ascii_alphanumeric() || b.is_ascii_uppercase() && a.is_ascii_lowercase() || b.is_ascii_digit() && !a.is_ascii_digit()
            });
        }
        let cru: Vec<char> = String::from_utf8_lossy(nome).chars().filter(|c| !solto(*c)).collect();
        let dobrado: Vec<char> = cru.iter().map(|c| fold(*c)).collect();
        self.nota_de(cru.len(), |i| dobrado[i], |i| {
            let (a, b) = (cru[i - 1], cru[i]);
            !a.is_alphanumeric() || b.is_uppercase() && a.is_lowercase() || b.is_ascii_digit() && !a.is_ascii_digit()
        })
    }

    #[inline(always)]
    fn nota_de(&self, n: usize, letra: impl Fn(usize) -> char, comeca: impl Fn(usize) -> bool) -> Option<i32> {
        let esta = |i: usize, p: &[char]| i + p.len() <= n && p.iter().enumerate().all(|(k, c)| letra(i + k) == *c);
        let t = self.inteiro.len();
        let curto = n.min(150) as i32;
        // O nome igual, com ou sem a extensão.
        if esta(0, &self.inteiro) && (t == n || letra(t) == '.' && (t + 1..n).all(|i| letra(i) != '.')) {
            return Some(4000 - curto);
        }
        let mut soma = 0;
        for p in &self.palavras {
            let mut melhor = 0;
            for i in 0..(n + 1).saturating_sub(p.len()) {
                if esta(i, p) {
                    if i == 0 {
                        melhor = 3000;
                        break;
                    }
                    if comeca(i) {
                        melhor = 2000;
                        break;
                    }
                    melhor = 1000;
                }
            }
            if melhor == 0 {
                return None;
            }
            soma += melhor;
        }
        Some(soma / self.palavras.len() as i32 - curto)
    }
}

/// O mais que `extra` soma.
const MAIOR_EXTRA: i32 = 300;

/// Pastas, programas e documentos na frente; o que é do sistema, depois de tudo o que é da pessoa.
fn extra(nome: &[u8], pasta: bool, marca: u8) -> i32 {
    const PROGRAMAS: [&[u8]; 5] = [b"exe", b"lnk", b"msi", b"url", b"bat"];
    const DOCUMENTOS: [&[u8]; 32] = [
        b"pdf", b"doc", b"docx", b"xls", b"xlsx", b"ppt", b"pptx", b"odt", b"ods", b"txt", b"csv", b"jpg", b"jpeg", b"png", b"gif", b"webp", b"heic", b"mp4", b"mkv", b"avi", b"mov", b"mp3", b"flac", b"wav", b"zip", b"rar", b"7z",
        b"iso", b"torrent", b"psd", b"epub", b"md",
    ];
    let e = |l: &[&[u8]]| memchr::memrchr(b'.', nome).is_some_and(|p| l.iter().any(|x| nome[p + 1..].eq_ignore_ascii_case(x)));
    let tipo = if pasta { MAIOR_EXTRA } else if e(&PROGRAMAS) { 250 } else if e(&DOCUMENTOS) { 150 } else { 0 };
    tipo - if marca & LIXO != 0 { 3700 } else { 0 } - (marca & FUNDURA) as i32 * 6
}

/// Um candidato: a nota, e onde ele está. O maior é o melhor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Cand {
    nota: i32,
    volume: std::cmp::Reverse<usize>,
    /// O arquivo do índice, ou um dos novos (depois de todos eles).
    qual: std::cmp::Reverse<u32>,
    pos: u32,
}

/// Os melhores, sem guardar os outros.
struct Melhores<'a> {
    v: BinaryHeap<std::cmp::Reverse<Cand>>,
    limite: usize,
    /// A nota que as outras threads já exigem.
    corte: &'a AtomicI32,
}
impl Melhores<'_> {
    /// Uma nota destas ainda entra?
    fn entra(&self, nota: i32) -> bool {
        nota >= self.corte.load(Relaxed)
    }
    fn por(&mut self, c: Cand) {
        if self.v.len() < self.limite {
            self.v.push(std::cmp::Reverse(c));
        } else if self.v.peek().is_some_and(|p| c > p.0) {
            self.v.pop();
            self.v.push(std::cmp::Reverse(c));
        } else {
            return;
        }
        if self.v.len() == self.limite {
            self.corte.fetch_max(self.v.peek().unwrap().0.nota, Relaxed);
        }
    }
}

/// Chama `f` em cada lugar do texto em que a agulha está, sem ligar para maiúscula. `f` devolve de
/// onde continuar.
fn achar(texto: &[u8], agulha: &[u8], de: usize, ate: usize, mut f: impl FnMut(usize) -> usize) {
    let k = agulha.len();
    let mascara = |c: u8| if c.is_ascii_lowercase() { 0x20 } else { 0 };
    let (a, z) = (agulha[0], agulha[k - 1]);
    let (ma, mz) = (mascara(a), mascara(z));
    let confere = |i: usize| texto.get(i..i + k).is_some_and(|t| t.iter().zip(agulha).all(|(t, a)| baixo(*t) == *a));
    let (mut i, mut livre) = (de, de);
    #[cfg(target_feature = "avx2")]
    unsafe {
        use std::arch::x86_64::*;
        let v = |c: u8| _mm256_set1_epi8(c as i8);
        let (va, vz, vma, vmz) = (v(a), v(z), v(ma), v(mz));
        // SAFETY: os 32 bytes a partir de `i + k - 1` estão dentro do texto.
        while i < ate && i + k + 31 <= texto.len() {
            let p = texto.as_ptr().add(i);
            let x = _mm256_cmpeq_epi8(_mm256_or_si256(_mm256_loadu_si256(p.cast()), vma), va);
            let y = _mm256_cmpeq_epi8(_mm256_or_si256(_mm256_loadu_si256(p.add(k - 1).cast()), vmz), vz);
            let mut m = _mm256_movemask_epi8(_mm256_and_si256(x, y)) as u32;
            while m != 0 {
                let onde = i + m.trailing_zeros() as usize;
                m &= m - 1;
                if onde >= livre && onde < ate && confere(onde) {
                    livre = f(onde).max(onde + 1);
                }
            }
            i = (i + 32).max(livre);
        }
    }
    while i < ate.min(texto.len()) {
        if i >= livre && texto[i] | ma == a && confere(i) {
            livre = f(i).max(i + 1);
            i = livre;
        } else {
            i += 1;
        }
    }
}

impl Volume {
    /// Procura nos blocos `de..ate` do índice.
    fn procurar(&self, eu: usize, q: &Consulta, de: usize, ate: usize, m: &mut Melhores) {
        let Some(agulha) = &q.agulha else { return };
        let (b, texto) = (self.mapa.blocos(), self.mapa.texto());
        let Some(&comeco) = b.get(de * 2) else { return };
        let fim = b.get(ate * 2).map_or(texto.len(), |p| *p as usize);
        let mut bloco = de;
        let (mut pos, mut i) = (comeco as usize, b.get(de * 2 + 1).copied().unwrap_or(0));
        achar(texto, agulha, comeco as usize, fim, |onde| {
            // Chega ao nome: pelo marco mais perto e, dele, de nome em nome.
            let mut salto = bloco + 1;
            while b.get(salto * 2).is_some_and(|p| *p as usize <= onde) {
                salto += 1;
            }
            if salto - 1 > bloco {
                bloco = salto - 1;
                (pos, i) = (b[bloco * 2] as usize, b.get(bloco * 2 + 1).copied().unwrap_or(0));
            }
            loop {
                let Some((nome, quantos, seguinte)) = self.mapa.nome_em(pos) else { return usize::MAX };
                if seguinte > onde {
                    // O que tem acento é da outra lista.
                    if nome.is_ascii() {
                        self.pesar(eu, q, nome, pos, i, quantos, m);
                    }
                    (pos, i) = (seguinte, i.saturating_add(quantos));
                    return seguinte;
                }
                (pos, i) = (seguinte, i.saturating_add(quantos));
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn pesar(&self, eu: usize, q: &Consulta, nome: &[u8], pos: usize, de: u32, quantos: u32, m: &mut Melhores) {
        let Some(nota) = q.nota(nome).filter(|n| m.entra(n + MAIOR_EXTRA)) else { return };
        let Some(v) = self.mapa.arquivos().get(de as usize..de.saturating_add(quantos) as usize) else { return };
        for (k, a) in v.iter().enumerate() {
            let (qual, mae) = (de + k as u32, a & !PASTA);
            if !self.s.mortos.is_empty() && self.s.mortos.contains(&qual) {
                continue;
            }
            let marca = if self.s.mudadas.contains_key(&mae) { self.marca(mae) } else { self.mapa.marca(mae).unwrap_or_else(|| self.marca(mae)) };
            let nota = nota + extra(nome, a & PASTA != 0, marca);
            if marca & LIXEIRA == 0 && m.entra(nota) {
                m.por(Cand { nota, volume: std::cmp::Reverse(eu), qual: std::cmp::Reverse(qual), pos: pos as u32 });
            }
        }
    }

    /// Os nomes com acento e os que mudaram: poucos, e um a um.
    fn procurar_no_resto(&self, eu: usize, q: &Consulta, m: &mut Melhores) {
        for e in self.mapa.especiais().chunks_exact(2) {
            if let Some((nome, quantos, _)) = self.mapa.nome_em(e[0] as usize) {
                self.pesar(eu, q, nome, e[0] as usize, e[1], quantos, m);
            }
        }
        for (i, n) in self.s.novos.iter().enumerate().filter(|n| n.1.vivo) {
            let Some(nota) = q.nota(&n.nome) else { continue };
            let marca = self.marca(n.mae);
            let nota = nota + extra(&n.nome, n.pasta, marca);
            if marca & LIXEIRA == 0 && m.entra(nota) {
                m.por(Cand { nota, volume: std::cmp::Reverse(eu), qual: std::cmp::Reverse(self.mapa.s.arquivos as u32 + i as u32), pos: 0 });
            }
        }
    }

    fn achado(&self, c: &Cand) -> Option<Achado> {
        let qual = c.qual.0;
        let (nome, mae, pasta) = match qual.checked_sub(self.mapa.s.arquivos as u32) {
            Some(n) => self.s.novos.get(n as usize).map(|n| (&n.nome[..], n.mae, n.pasta))?,
            None => {
                let a = *self.mapa.arquivos().get(qual as usize)?;
                (self.mapa.nome_em(c.pos as usize)?.0, a & !PASTA, a & PASTA != 0)
            }
        };
        let caminho = self.caminho(mae, nome)?;
        if self.confere && !existe(&caminho) {
            return None;
        }
        Some(Achado { nome: String::from_utf16_lossy(&em_largo(nome)), caminho: std::os::windows::ffi::OsStringExt::from_wide(&caminho), pasta })
    }
}

fn existe(caminho: &[u16]) -> bool {
    use windows::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
    // Com o prefixo, o Windows aceita caminhos longos e nomes que ele mesmo não deixaria criar.
    let v: Vec<u16> = r"\\?\".encode_utf16().chain(caminho.iter().copied()).chain([0]).collect();
    unsafe { GetFileAttributesW(windows::core::PCWSTR(v.as_ptr())) != INVALID_FILE_ATTRIBUTES }
}

/// Um resultado da busca.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Achado {
    pub nome: String,
    pub caminho: std::ffi::OsString,
    pub pasta: bool,
}

/// Quantos blocos uma thread pega por vez: perto de 1 MB de nomes.
const PUNHADO: usize = 512;

/// Procura em todos os volumes, o melhor primeiro. `parar`: a pessoa já digitou outra letra.
pub fn buscar(volumes: &[&Volume], q: &Consulta, limite: usize, threads: usize, parar: &AtomicBool) -> Vec<Achado> {
    let mut tarefas = Vec::new();
    for (v, vol) in volumes.iter().enumerate() {
        let blocos = vol.mapa.blocos().len() / 2;
        tarefas.push((v, 0, 0));
        tarefas.extend((0..blocos).step_by(PUNHADO).filter(|_| q.agulha.is_some()).map(|de| (v, de, (de + PUNHADO).min(blocos))));
    }
    let (vez, corte) = (AtomicUsize::new(0), AtomicI32::new(i32::MIN));
    // Um que já não existe dá o lugar ao seguinte.
    let folga = limite + limite / 2 + 8;
    let trabalho = || {
        let mut m = Melhores { v: BinaryHeap::new(), limite: folga, corte: &corte };
        while let Some(&(v, de, ate)) = tarefas.get(vez.fetch_add(1, Relaxed)).filter(|_| !parar.load(Relaxed)) {
            match ate {
                0 => volumes[v].procurar_no_resto(v, q, &mut m),
                _ => volumes[v].procurar(v, q, de, ate, &mut m),
            }
        }
        m.v
    };
    let mut todos: Vec<Cand> = std::thread::scope(|s| {
        let outras: Vec<_> = (1..threads.min(tarefas.len())).filter_map(|_| std::thread::Builder::new().name("matrix-busca-parte".into()).spawn_scoped(s, || {
            devagar();
            trabalho()
        }).ok()).collect();
        let meus = trabalho();
        meus.into_iter().chain(outras.into_iter().filter_map(|t| t.join().ok()).flatten()).map(|c| c.0).collect()
    });
    if parar.load(Relaxed) {
        return Vec::new();
    }
    todos.sort_unstable_by(|a, b| b.cmp(a));
    todos.iter().filter_map(|c| volumes[c.volume.0].achado(c)).take(limite).collect()
}

/// Nunca na frente do jogo nem do desenho.
pub fn devagar() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAIZ: u64 = 5 | 5 << 48;

    fn montar(onde: &Path, itens: &[(u64, u64, &str, bool)]) -> Volume {
        let mut o = Obra::nova(RAIZ, itens.len());
        itens.iter().for_each(|(f, m, n, p)| o.por(*f, *m, n.as_bytes(), *p));
        o.gravar(onde, Cabeca { serie: 9, diario: 7, usn: 1234, quando: 5 }).unwrap();
        Volume::novo("X:".into(), false, Mapa::abrir(onde).unwrap())
    }
    fn arquivo(nome: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("matrix-indice-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d.join(nome)
    }
    fn acha(v: &Volume, q: &str) -> Vec<String> {
        let Some(q) = Consulta::nova(q) else { return Vec::new() };
        buscar(&[v], &q, 50, 3, &AtomicBool::new(false)).into_iter().map(|a| a.caminho.into_string().unwrap()).collect()
    }
    fn ev(poe: bool, frn: u64, mae: u64, nome: &str, pasta: bool) -> Evento {
        Evento { poe, pasta, frn, mae, nome: nome.as_bytes().to_vec() }
    }

    #[test]
    fn o_nome_vai_e_volta_ate_com_meia_letra() {
        for n in [vec![0x61, 0xe9, 0x20ac], "😀a".encode_utf16().collect(), vec![0x61, 0xd800, 0x62], vec![0xdc00]] {
            assert_eq!(em_largo(&em_bytes(&n)), n);
        }
        assert!(em_bytes(&[0xd800, 0xdfff, 0xffff]).iter().all(|b| *b < 0xf8 && *b != 0), "as marcas do arquivo não se confundem com texto");
    }

    #[test]
    fn acha_em_ordem_e_sem_acento() {
        let f = arquivo("ordem.idx");
        let v = montar(&f, &[
            (30, RAIZ, "Relatório", true),
            (31, 30, "relatorio.pdf", false),
            (32, 30, "Meu Relatório 2024.docx", false),
            (33, 30, "xrelatoriox.bin", false),
            (40, RAIZ, "Windows", true),
            (41, 40, "relatorio.dll", false),
            (42, RAIZ, "$Recycle.Bin", true),
            (43, 42, "relatorio.txt", false),
            (50, 77, "relatorio de orfao.txt", false),
        ]);
        assert_eq!(acha(&v, "RELATORIO"), [r"X:\Relatório", r"X:\Relatório\relatorio.pdf", r"X:\Relatório\Meu Relatório 2024.docx", r"X:\Relatório\xrelatoriox.bin", r"X:\Windows\relatorio.dll"]);
        assert_eq!(acha(&v, "relatório"), acha(&v, "relatorio"));
        assert_eq!(acha(&v, "2024 rel"), [r"X:\Relatório\Meu Relatório 2024.docx"], "cada pedaço em qualquer ordem");
        assert!(acha(&v, "r").is_empty() && acha(&v, "").is_empty() && acha(&v, "relatoria").is_empty());
        // O acento solto, como o Mac escreve.
        let mut v = v;
        v.aplicar(&ev(true, 60, RAIZ, "Sa\u{303}o.txt", false));
        assert_eq!(acha(&v, "são").len(), 1);
        assert_eq!(v.mapa.cabeca, Cabeca { serie: 9, diario: 7, usn: 1234, quando: 5 });
        drop(v);
        let _ = std::fs::remove_file(f);
    }

    #[test]
    fn renomear_mover_e_apagar() {
        let f = arquivo("muda.idx");
        let mut v = montar(&f, &[(30, RAIZ, "Fotos", true), (31, 30, "praia.jpg", false), (32, RAIZ, "Viagem", true), (33, 30, "Album", true), (34, 33, "neve.jpg", false)]);
        // Renomear um arquivo.
        v.aplicar(&ev(false, 31, 30, "praia.jpg", false));
        v.aplicar(&ev(true, 31, 30, "mar.jpg", false));
        assert_eq!((acha(&v, "praia"), acha(&v, "mar")), (vec![], vec![r"X:\Fotos\mar.jpg".to_string()]));
        // Mover a pasta leva o que há nela.
        v.aplicar(&ev(false, 33, 30, "Album", true));
        v.aplicar(&ev(true, 33, 32, "Inverno", true));
        assert_eq!(acha(&v, "neve"), [r"X:\Viagem\Inverno\neve.jpg"]);
        assert_eq!((acha(&v, "album"), acha(&v, "inverno")), (vec![], vec![r"X:\Viagem\Inverno".to_string()]));
        // Uma pasta nova, com o filho antes dela no diário.
        v.aplicar(&ev(true, 41, 40, "bilhete.txt", false));
        assert!(acha(&v, "bilhete").is_empty(), "sem a mãe não há caminho");
        v.aplicar(&ev(true, 40, 33, "Papeis", true));
        assert_eq!(acha(&v, "bilhete"), [r"X:\Viagem\Inverno\Papeis\bilhete.txt"]);
        // Apagar, e criar outra vez no mesmo lugar.
        v.aplicar(&ev(false, 34, 33, "neve.jpg", false));
        assert!(acha(&v, "neve").is_empty());
        v.aplicar(&ev(true, 90, 33, "neve.jpg", false));
        assert_eq!(acha(&v, "neve").len(), 1);
        v.aplicar(&ev(false, 41, 40, "bilhete.txt", false));
        assert!(acha(&v, "bilhete").is_empty());
        // Para a lixeira: some.
        v.aplicar(&ev(true, 95, RAIZ, "$Recycle.Bin", true));
        v.aplicar(&ev(false, 33, 32, "Inverno", true));
        v.aplicar(&ev(true, 33, 95, "$R1", true));
        assert!(acha(&v, "neve").is_empty());
        v.aplicar(&ev(false, 33, 95, "$R1", true));
        v.aplicar(&ev(true, 33, 32, "Inverno", true));
        // Remontado com o que mudou, responde igual e já não deve nada.
        let g = arquivo("muda2.idx");
        v.refazer().gravar(&g, v.mapa.cabeca).unwrap();
        let w = Volume::novo("X:".into(), false, Mapa::abrir(&g).unwrap());
        assert_eq!(w.mudancas(), 0);
        for q in ["neve", "mar", "praia", "inverno", "album", "papeis", "bilhete", "fotos", "viagem", "jpg"] {
            assert_eq!(acha(&w, q), acha(&v, q), "{q}");
        }
        drop((v, w));
        let _ = (std::fs::remove_file(f), std::fs::remove_file(g));
    }

    /// Muitos nomes, repetidos e parecidos, contra a conta feita um a um.
    #[test]
    fn a_busca_rapida_acha_o_mesmo_que_a_simples() {
        let f = arquivo("muitos.idx");
        let mut n = 12345u64;
        let mut sorte = |m: u64| { n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (n >> 33) % m };
        let pedacos = ["Ab", "ba", "_x", "Foto", "ção", "9", " ", ".TXT", "aB", "zz"];
        let mut itens: Vec<(u64, u64, String, bool)> = (0..40).map(|i| (100 + i, if i == 0 { RAIZ } else { 100 + sorte(i) }, format!("pasta{i}"), true)).collect();
        for i in 0..6000 {
            let nome: String = (0..1 + sorte(9)).map(|_| pedacos[sorte(10) as usize]).collect();
            itens.push((1000 + i, 100 + sorte(40), nome, false));
        }
        let v = montar(&f, &itens.iter().map(|i| (i.0, i.1, &i.2[..], i.3)).collect::<Vec<_>>());
        assert_eq!(v.mapa.quantos(), itens.len());
        for q in ["ab", "abba", "bab", "foto", "ção ab", "9ab 9", ".txt", "x_", "zzz", "ba.txt", "pasta1"] {
            let c = Consulta::nova(q).unwrap();
            let espero = itens.iter().filter(|i| c.nota(i.2.as_bytes()).is_some()).count();
            assert_eq!(buscar(&[&v], &c, 10_000, 4, &AtomicBool::new(false)).len(), espero, "{q}");
            // Com limite, vêm os melhores, na mesma ordem.
            let todos = buscar(&[&v], &c, 10_000, 1, &AtomicBool::new(false));
            assert_eq!(buscar(&[&v], &c, 15, 4, &AtomicBool::new(false)), todos[..espero.min(15)], "{q}");
        }
        assert!(buscar(&[&v], &Consulta::nova("ab").unwrap(), 9, 2, &AtomicBool::new(true)).is_empty(), "parou no meio");
        drop(v);
        let _ = std::fs::remove_file(f);
    }

    #[test]
    fn um_arquivo_estragado_nao_derruba_nada() {
        let f = arquivo("ruim.idx");
        drop(montar(&f, &[(30, RAIZ, "Fotos", true), (31, 30, "praia.jpg", false), (32, 30, "ônibus.jpg", false)]));
        let bom = std::fs::read(&f).unwrap();
        for corte in [0, 8, TOPO, bom.len() - 1] {
            std::fs::write(&f, &bom[..corte]).unwrap();
            assert!(Mapa::abrir(&f).is_err());
        }
        // O miolo trocado, byte a byte: pode achar menos, nunca parar o Matrix.
        for i in 0..bom.len() {
            for troca in [0u8, 0xff, 0xf9] {
                let mut b = bom.clone();
                b[i] = troca;
                std::fs::write(&f, &b).unwrap();
                if let Ok(m) = Mapa::abrir(&f) {
                    let mut v = Volume::novo("X:".into(), false, m);
                    acha(&v, "praia");
                    acha(&v, "onibus");
                    v.aplicar(&ev(false, 31, 30, "praia.jpg", false));
                    v.aplicar(&ev(true, 30, 30, "Volta", true));
                    acha(&v, "jpg");
                    v.refazer();
                }
            }
        }
        let _ = std::fs::remove_file(f);
    }
}

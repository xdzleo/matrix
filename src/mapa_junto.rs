//! TEXTO → NÚMERO, SEM UMA ALOCAÇÃO POR NOME. Os índices de nomes (Steam, LaunchBox) têm centenas
//! de milhares de entradas; num `HashMap<String, _>` cada uma custa o texto, o cabeçalho do bloco
//! no heap, os 24 bytes da `String` e a vaga da tabela, e os blocos pequenos espalhados não voltam
//! ao Windows. Aqui os nomes ficam um atrás do outro num bloco só, e a tabela guarda só onde cada
//! um começa. O achado confere o nome inteiro: dois nomes de mesma conta não se confundem.

/// Um número em 7 bits por byte: um byte até 127, que é quase todo tamanho.
pub fn por_tamanho(b: &mut Vec<u8>, mut n: usize) {
    while n >= 0x80 {
        b.push(n as u8 | 0x80);
        n >>= 7;
    }
    b.push(n as u8);
}

/// Lê o que `por_tamanho` escreveu em `*em`, e anda.
pub fn tirar_tamanho(b: &[u8], em: &mut usize) -> usize {
    let (mut n, mut casa) = (0usize, 0);
    while let Some(&x) = b.get(*em) {
        *em += 1;
        n |= ((x & 0x7f) as usize) << casa;
        casa += 7;
        if x < 0x80 || casa > 56 { break; }
    }
    n
}

pub fn por_texto(b: &mut Vec<u8>, t: &str) {
    por_tamanho(b, t.len());
    b.extend_from_slice(t.as_bytes());
}

pub fn tirar_texto<'a>(b: &'a [u8], em: &mut usize) -> &'a str {
    let n = tirar_tamanho(b, em);
    let t = b.get(*em..em.saturating_add(n)).unwrap_or_default();
    *em += t.len();
    std::str::from_utf8(t).unwrap_or_default()
}

/// Um texto de JSON sem copiar: aponta para o arquivo lido, e só vira cópia quando tem escape. O
/// `Cow` do serde só empresta sozinho num campo direto; dentro de `Vec` e `Option` ele copia.
#[derive(Default)]
pub struct Fio<'a>(std::borrow::Cow<'a, str>);

impl std::ops::Deref for Fio<'_> {
    type Target = str;
    fn deref(&self) -> &str { &self.0 }
}

impl<'de: 'a, 'a> serde::Deserialize<'de> for Fio<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = std::borrow::Cow<'de, str>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("a string") }
            fn visit_borrowed_str<E>(self, t: &'de str) -> Result<Self::Value, E> { Ok(t.into()) }
            fn visit_str<E>(self, t: &str) -> Result<Self::Value, E> { Ok(t.to_string().into()) }
            fn visit_string<E>(self, t: String) -> Result<Self::Value, E> { Ok(t.into()) }
        }
        d.deserialize_str(V).map(Fio)
    }
}

/// Trechos de bytes guardados em blocos que não mudam mais de lugar: guardar mais um nunca copia os
/// de antes, e o bloco grande volta ao Windows inteiro quando é solto.
#[derive(Default)]
pub struct Blocos(Vec<Vec<u8>>);

impl Blocos {
    const BITS: u32 = 20;

    /// Guarda e diz onde ficou.
    pub fn guardar(&mut self, b: &[u8]) -> u32 {
        if self.0.last().is_none_or(|u| u.len() >= 1 << Self::BITS || u.len() + b.len() > u.capacity()) {
            // O trecho maior que um bloco tem um só para ele, e começa no zero.
            self.0.push(Vec::with_capacity((1 << Self::BITS).max(b.len())));
        }
        let n = self.0.len() - 1;
        let onde = (n as u32) << Self::BITS | self.0[n].len() as u32;
        self.0[n].extend_from_slice(b);
        onde
    }

    /// Do começo do trecho até o fim do bloco: quem lê sabe onde parar.
    pub fn de(&self, onde: u32) -> &[u8] {
        self.0.get((onde >> Self::BITS) as usize).and_then(|b| b.get(onde as usize & ((1 << Self::BITS) - 1)..)).unwrap_or_default()
    }

    /// Um byte de um trecho, para trocar no lugar.
    pub fn byte(&mut self, onde: u32, qual: usize) -> Option<&mut u8> {
        self.0.get_mut((onde >> Self::BITS) as usize)?.get_mut((onde as usize & ((1 << Self::BITS) - 1)) + qual)
    }

    /// Os blocos como são, para o disco, e de volta.
    pub fn inteiros(&self) -> &[Vec<u8>] { &self.0 }
    pub fn de_inteiros(blocos: Vec<Vec<u8>>) -> Self { Self(blocos) }

    #[cfg(test)]
    pub fn bytes(&self) -> usize { self.0.iter().map(Vec::len).sum() }
}

/// A conta de um texto, de oito em oito bytes. Só espalha: quem decide é a comparação do texto.
pub fn conta(t: &[u8]) -> u64 {
    const M: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut h = (t.len() as u64).wrapping_mul(M);
    let mut partes = t.chunks_exact(8);
    for p in &mut partes {
        h = (h.rotate_left(23) ^ u64::from_le_bytes(p.try_into().unwrap())).wrapping_mul(M);
    }
    let mut fim = [0u8; 8];
    fim[..partes.remainder().len()].copy_from_slice(partes.remainder());
    h = (h.rotate_left(23) ^ u64::from_le_bytes(fim)).wrapping_mul(M);
    h ^ (h >> 32)
}

/// `HashMap<String, u32>` num bloco só. Só cresce: nada aqui é apagado.
#[derive(Default)]
pub struct MapaJunto {
    /// Valor (4 bytes), tamanho e texto de cada nome.
    nomes: Vec<u8>,
    /// Onde cada nome começa em `nomes`, mais um; zero é vaga livre. Potência de dois.
    vagas: Vec<u32>,
    quantos: usize,
}

impl MapaJunto {
    pub fn para(quantos: usize) -> Self {
        Self { nomes: Vec::new(), vagas: vec![0; (quantos * 4 / 3 + 1).next_power_of_two().max(16)], quantos: 0 }
    }

    pub fn len(&self) -> usize { self.quantos }
    pub fn is_empty(&self) -> bool { self.quantos == 0 }

    fn nome_em(&self, onde: usize) -> &[u8] {
        let mut em = onde + 4;
        let n = tirar_tamanho(&self.nomes, &mut em);
        &self.nomes[em..em + n]
    }

    /// A vaga do nome: a dele, ou a livre onde ele entraria.
    fn vaga(&self, nome: &[u8]) -> usize {
        let mascara = self.vagas.len() - 1;
        let mut i = conta(nome) as usize & mascara;
        while self.vagas[i] != 0 && self.nome_em(self.vagas[i] as usize - 1) != nome {
            i = (i + 1) & mascara;
        }
        i
    }

    fn valor_em(&self, onde: usize) -> u32 { u32::from_le_bytes(self.nomes[onde..onde + 4].try_into().unwrap()) }

    pub fn get(&self, nome: &str) -> Option<u32> {
        if self.quantos == 0 { return None; }
        match self.vagas[self.vaga(nome.as_bytes())] { 0 => None, onde => Some(self.valor_em(onde as usize - 1)) }
    }

    /// Entra se não houver. Havendo, `juntar(o de antes, o novo)` diz qual fica.
    pub fn por(&mut self, nome: &str, valor: u32, juntar: impl FnOnce(u32, u32) -> u32) {
        if (self.quantos + 1) * 4 > self.vagas.len() * 3 { self.crescer(); }
        let i = self.vaga(nome.as_bytes());
        match self.vagas[i] {
            0 => {
                // Quatro gigabytes de nomes não existem; e, se existissem, o nome só não entra.
                let Ok(onde) = u32::try_from(self.nomes.len() + 1) else { return };
                self.nomes.extend_from_slice(&valor.to_le_bytes());
                por_texto(&mut self.nomes, nome);
                self.vagas[i] = onde;
                self.quantos += 1;
            }
            onde => {
                let onde = onde as usize - 1;
                let fica = juntar(self.valor_em(onde), valor);
                self.nomes[onde..onde + 4].copy_from_slice(&fica.to_le_bytes());
            }
        }
    }

    fn crescer(&mut self) {
        let velhas = std::mem::take(&mut self.vagas);
        self.vagas = vec![0; (velhas.len() * 2).max(16)];
        let mascara = self.vagas.len() - 1;
        for onde in velhas.into_iter().filter(|v| *v != 0) {
            let mut i = conta(self.nome_em(onde as usize - 1)) as usize & mascara;
            while self.vagas[i] != 0 { i = (i + 1) & mascara; }
            self.vagas[i] = onde;
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, u32)> {
        let mut em = 0;
        std::iter::from_fn(move || {
            if em >= self.nomes.len() { return None; }
            let valor = self.valor_em(em);
            em += 4;
            Some((tirar_texto(&self.nomes, &mut em), valor))
        })
    }

    /// Devolve o que sobrou do crescimento, quando o índice está pronto.
    pub fn enxugar(&mut self) { self.nomes.shrink_to_fit(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O mesmo que o `HashMap` de antes responderia, com nomes que crescem a tabela várias vezes.
    #[test]
    fn responde_como_o_mapa_de_antes() {
        let mut antes: std::collections::HashMap<String, u32> = Default::default();
        let mut agora = MapaJunto::default();
        assert_eq!(agora.get("nada"), None);
        let nome = |i: u32| match i % 4 { 0 => format!("jogo {i}"), 1 => format!("ção{i}"), 2 => "x".repeat(i as usize % 400), _ => String::new() };
        for i in 0..20_000u32 {
            let (n, v) = (nome(i.wrapping_mul(7919) % 9000), i ^ 0x55);
            antes.entry(n.clone()).and_modify(|e| *e = (*e).min(v)).or_insert(v);
            agora.por(&n, v, u32::min);
        }
        agora.enxugar();
        assert_eq!(agora.len(), antes.len());
        assert!(antes.iter().all(|(n, v)| agora.get(n) == Some(*v)));
        assert_eq!(agora.iter().map(|(n, v)| (n.to_string(), v)).collect::<std::collections::HashMap<_, _>>(), antes);
        assert_eq!(agora.get("jogo que não existe"), None);
    }

    #[test]
    fn os_blocos_devolvem_cada_trecho() {
        let mut b = Blocos::default();
        let trechos: Vec<Vec<u8>> = [0usize, 1, 700_000, 400_000, (1 << 20) - 1, 1, 3_000_000, 5, 1 << 20].iter().enumerate().map(|(i, n)| vec![i as u8; *n]).collect();
        let onde: Vec<u32> = trechos.iter().map(|t| b.guardar(t)).collect();
        for (t, o) in trechos.iter().zip(onde) { assert_eq!(&b.de(o)[..t.len()], &t[..]); }
        assert!(b.de(u32::MAX).is_empty());
        assert_eq!(b.bytes(), trechos.iter().map(Vec::len).sum::<usize>());
    }

    #[test]
    fn tamanhos_vao_e_voltam() {
        for n in [0, 1, 127, 128, 300, 16_383, 16_384, 5_000_000] {
            let mut b = Vec::new();
            por_tamanho(&mut b, n);
            let mut em = 0;
            assert_eq!((tirar_tamanho(&b, &mut em), em), (n, b.len()));
        }
        // Cortado no meio: nada de pânico.
        assert_eq!(tirar_texto(&[200], &mut 0), "");
    }
}

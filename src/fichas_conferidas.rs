//! As fichas que a busca ao fundo já abriu e achou inteiras. Eram 54 mil arquivos abertos e
//! interpretados a cada abertura do Matrix só para saber que não faltava nada. A pasta diz o tamanho
//! e a data de todos numa listagem: igual ao da última conferência, a ficha não é aberta de novo.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Tamanho e data (em nanossegundos) do arquivo.
pub(crate) type Selo = (u64, u64);

pub struct Conferidas {
    arquivo: PathBuf,
    na_pasta: HashMap<u32, Selo>,
    inteiras: HashMap<u32, Selo>,
    novas: usize,
}

/// Outra versão do Matrix pode ler a ficha de outro jeito: ela confere tudo uma vez.
fn cabeca() -> String { format!("fichas conferidas 1 {}", env!("CARGO_PKG_VERSION")) }

fn selo(m: &std::fs::Metadata) -> Option<Selo> {
    Some((m.len(), m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64))
}

pub(crate) fn listar(pasta: &Path) -> HashMap<u32, Selo> {
    // No Windows o tamanho e a data vêm na própria listagem, sem voltar ao disco por arquivo.
    std::fs::read_dir(pasta).into_iter().flatten().flatten().filter_map(|e| {
        let nome = e.file_name();
        let texto = nome.to_str()?.strip_suffix(".json")?;
        let id: u32 = texto.parse().ok()?;
        // "007.json" não é a ficha 7.
        if id.to_string() != texto { return None; }
        Some((id, selo(&e.metadata().ok()?)?))
    }).collect()
}

/// Linha cortada ou estranha: vale como nenhuma, e tudo é conferido de novo.
fn ler(arquivo: &Path) -> Option<HashMap<u32, Selo>> {
    let texto = std::fs::read_to_string(arquivo).ok()?;
    let mut linhas = texto.lines();
    if linhas.next()? != cabeca() { return None; }
    let quantas: usize = linhas.next()?.parse().ok()?;
    let mut r = HashMap::with_capacity(quantas.min(1 << 20));
    for l in linhas {
        let mut p = l.split(' ');
        let (id, tam, data) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.parse().ok()?);
        if p.next().is_some() { return None; }
        r.insert(id, (tam, data));
    }
    (r.len() == quantas && texto.ends_with('\n')).then_some(r)
}

impl Conferidas {
    pub fn abrir(raiz: &Path) -> Self {
        let arquivo = raiz.join("fichas-conferidas.txt");
        Self { inteiras: ler(&arquivo).unwrap_or_default(), arquivo, na_pasta: HashMap::new(), novas: 0 }
    }

    /// Lista a pasta de novo. O que mudou desde a conferência deixa de valer.
    pub fn olhar(&mut self, pasta: &Path) {
        self.na_pasta = listar(pasta);
        let na_pasta = &self.na_pasta;
        self.inteiras.retain(|id, s| na_pasta.get(id) == Some(s));
    }

    pub fn existe(&self, id: u32) -> bool { self.na_pasta.contains_key(&id) }
    /// Só depois de `olhar`: sem a listagem de agora, nenhuma vale.
    pub fn inteira(&self, id: u32) -> bool { self.na_pasta.get(&id).is_some_and(|s| self.inteiras.get(&id) == Some(s)) }

    /// A ficha foi aberta e está inteira. Vale o selo da listagem, tirado ANTES da leitura: trocada
    /// no meio, a próxima listagem não bate e ela é aberta outra vez.
    pub fn conferi(&mut self, id: u32) {
        let Some(s) = self.na_pasta.get(&id) else { return };
        if self.inteiras.insert(id, *s) != Some(*s) { self.novas += 1; }
        // Fechado no meio da primeira conferência, o Matrix não recomeça do zero.
        if self.novas >= 10_000 { self.guardar(); }
    }

    pub fn guardar(&mut self) {
        if self.novas == 0 { return; }
        self.novas = 0;
        use std::fmt::Write;
        let mut t = format!("{}\n{}\n", cabeca(), self.inteiras.len());
        for (id, (tam, data)) in &self.inteiras { let _ = writeln!(t, "{id} {tam} {data}"); }
        let parcial = self.arquivo.with_extension("parcial");
        if std::fs::write(&parcial, t).is_ok() { let _ = std::fs::rename(&parcial, &self.arquivo); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raiz(nome: &str) -> PathBuf {
        let r = std::env::temp_dir().join(format!("vitrine-conferidas-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        std::fs::create_dir_all(r.join("f")).unwrap();
        r
    }

    #[test]
    fn so_vale_a_que_nao_mudou() {
        let r = raiz("muda");
        let f = r.join("f");
        for id in 1..=5 { std::fs::write(f.join(format!("{id}.json")), "{\"a\":1}").unwrap(); }
        std::fs::write(f.join("sem-ficha.txt"), "9\n").unwrap();
        std::fs::write(f.join("007.json"), "x").unwrap();
        let mut c = Conferidas::abrir(&r);
        c.olhar(&f);
        assert!((1..=5).all(|i| c.existe(i) && !c.inteira(i)) && !c.existe(7) && !c.existe(9));
        for id in 1..=4 { c.conferi(id); }
        c.conferi(99);
        c.guardar();
        // Mesmo tamanho e outra data; outro tamanho; apagada.
        let outra = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options().write(true).open(f.join("2.json")).unwrap().set_modified(outra).unwrap();
        std::fs::write(f.join("3.json"), "{\"a\":1,\"b\":2}").unwrap();
        std::fs::remove_file(f.join("4.json")).unwrap();
        let mut c = Conferidas::abrir(&r);
        assert!(!c.inteira(1));
        c.olhar(&f);
        assert_eq!([1, 2, 3, 4, 5, 99].map(|i| c.inteira(i)), [true, false, false, false, false, false]);
        assert!(!c.existe(4));
        let _ = std::fs::remove_dir_all(&r);
    }

    /// Só lê a pasta dada; a lista das conferidas vai para uma pasta temporária.
    #[test]
    #[ignore = "medição: MATRIX_FICHAS com a pasta das fichas"]
    fn medir_a_conferencia() {
        let pasta = PathBuf::from(std::env::var_os("MATRIX_FICHAS").expect("a pasta das fichas"));
        let r = raiz("medida");
        let ids: Vec<u32> = listar(&pasta).into_keys().collect();
        let abrir = |id: &u32| std::fs::read(pasta.join(format!("{id}.json"))).ok().and_then(|b| serde_json::from_slice::<crate::sources::GameInfo>(&b).ok()).is_some_and(|g| !g.parcial);
        for volta in 0..3 {
            let t = std::time::Instant::now();
            let faltam = ids.iter().filter(|id| !pasta.join(format!("{id}.json")).exists()).count();
            let boas: std::collections::BTreeSet<u32> = ids.iter().copied().filter(|id| abrir(id)).collect();
            let antes = t.elapsed();
            if volta == 0 {
                let mut c = Conferidas::abrir(&r);
                c.olhar(&pasta);
                for id in &boas { c.conferi(*id); }
                c.guardar();
            }
            let t = std::time::Instant::now();
            let mut c = Conferidas::abrir(&r);
            c.olhar(&pasta);
            let faltam_agora = ids.iter().filter(|id| !c.existe(**id)).count();
            let puladas: std::collections::BTreeSet<u32> = ids.iter().copied().filter(|id| c.inteira(*id)).collect();
            let agora = t.elapsed();
            assert_eq!((faltam, &boas), (faltam_agora, &puladas));
            println!("MEDIDA {} fichas, {} inteiras: antes {:.0} ms, agora {:.1} ms, {:.0}x", ids.len(), boas.len(), antes.as_secs_f64() * 1e3, agora.as_secs_f64() * 1e3, antes.as_secs_f64() / agora.as_secs_f64());
        }
        let _ = std::fs::remove_dir_all(&r);
    }

    #[test]
    fn lista_estragada_ou_de_outra_versao_nao_vale() {
        let r = raiz("estragada");
        let f = r.join("f");
        for id in 1..=3 { std::fs::write(f.join(format!("{id}.json")), "{}").unwrap(); }
        let mut c = Conferidas::abrir(&r);
        c.olhar(&f);
        for id in 1..=3 { c.conferi(id); }
        c.guardar();
        let a = r.join("fichas-conferidas.txt");
        let boa = std::fs::read_to_string(&a).unwrap();
        assert_eq!(ler(&a).unwrap().len(), 3);
        for ruim in [boa[..boa.len() - 1].to_string(), boa[..boa.len() / 2].to_string(), boa.replacen("conferidas 1", "conferidas 0", 1), boa.replacen("\n3\n", "\n4\n", 1), format!("{boa}lixo\n"), String::new()] {
            std::fs::write(&a, &ruim).unwrap();
            assert!(ler(&a).is_none(), "{ruim:?}");
        }
        let _ = std::fs::remove_dir_all(&r);
    }
}

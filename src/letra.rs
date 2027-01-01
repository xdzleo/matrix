//! A LETRA DA MÚSICA QUE TOCA, verso por verso, no cartão de música do centro de controle.
//!
//! DESLIGADA DE FÁBRICA, porque precisa perguntar a um site: ligada, o nome da música e o do artista (e mais nada)
//! vão para o lrclib.net, um acervo aberto de letras. Só com o cartão na tela, e uma vez por música.
//!
//! NADA VAI PARA O DISCO: a letra fica na memória até a próxima música.
//!
//! A ideia e a escolha do acervo são do DeskBox (GPL-3.0, Tianyu Zhu).
use std::sync::{Arc, Mutex};

/// O que se sabe da letra de uma música.
#[derive(Clone, Debug, PartialEq)]
enum Achada {
    Procurando,
    Nenhuma,
    /// O instante de cada verso, em milissegundos.
    Versos(Vec<(u32, String)>),
}

#[derive(Default)]
pub struct Letra {
    /// O título e o artista da última pedida.
    faixa: (String, String),
    achada: Option<Arc<Mutex<Achada>>>,
}

impl Letra {
    /// O verso deste instante. Uma música nova começa a ser procurada, e a resposta fica para as próximas vezes.
    pub fn verso(&mut self, titulo: &str, artista: &str, duracao_ms: u32, agora_ms: u32) -> String {
        if self.achada.is_none() || (self.faixa.0.as_str(), self.faixa.1.as_str()) != (titulo, artista) {
            self.faixa = (titulo.into(), artista.into());
            let onde = Arc::new(Mutex::new(Achada::Procurando));
            self.achada = Some(onde.clone());
            let (t, a) = self.faixa.clone();
            let _ = std::thread::Builder::new().name("vitrine-letra".into()).spawn(move || {
                let r = procurar(&t, &a, duracao_ms).map_or(Achada::Nenhuma, Achada::Versos);
                *onde.lock().unwrap_or_else(|e| e.into_inner()) = r;
            });
        }
        let Some(a) = &self.achada else { return String::new() };
        match &*a.lock().unwrap_or_else(|e| e.into_inner()) {
            Achada::Procurando => "Procurando a letra…".into(),
            Achada::Nenhuma => "Sem letra para esta música".into(),
            Achada::Versos(v) => em(v, agora_ms).to_string(),
        }
    }
    /// Desligou: esquece.
    pub fn largar(&mut self) {
        *self = Letra::default();
    }
}

fn procurar(titulo: &str, artista: &str, duracao_ms: u32) -> Option<Vec<(u32, String)>> {
    // Sem artista (um vídeo do navegador), o título sozinho acharia qualquer coisa.
    if titulo.trim().is_empty() || artista.trim().is_empty() {
        return None;
    }
    let p = crate::conquistas_extra::percent;
    let url = format!("https://lrclib.net/api/search?track_name={}&artist_name={}", p(titulo.trim()), p(artista.trim()));
    let (codigo, corpo) = crate::winhttp::pegar(&url, "Matrix")?;
    (codigo == 200).then(|| escolher(&serde_json::from_slice(&corpo).ok()?, duracao_ms)).flatten()
}

/// Das respostas com os instantes marcados, a de duração mais perto. A de outra gravação, com outro tempo, não serve.
fn escolher(v: &serde_json::Value, duracao_ms: u32) -> Option<Vec<(u32, String)>> {
    const FOLGA_MS: f64 = 4000.;
    v.as_array()?
        .iter()
        .filter_map(|x| {
            let versos = ler_lrc(x["syncedLyrics"].as_str()?);
            let longe = if duracao_ms == 0 { 0. } else { (x["duration"].as_f64()? * 1000. - duracao_ms as f64).abs() };
            (!versos.is_empty() && longe <= FOLGA_MS).then_some((longe, versos))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|x| x.1)
}

/// `[01:02.34]Verso`, com uma ou mais marcas por linha. O que não é isso é pulado.
fn ler_lrc(s: &str) -> Vec<(u32, String)> {
    let instante = |m: &str| -> Option<u32> {
        let (min, seg) = m.split_once(':')?;
        let (min, seg) = (min.trim().parse::<u32>().ok()?, seg.trim().replace(':', ".").parse::<f64>().ok()?);
        (min < 600 && (0. ..60.).contains(&seg)).then(|| min * 60_000 + (seg * 1000.).round() as u32)
    };
    let mut v = Vec::new();
    for linha in s.lines().take(5000) {
        let (mut resto, mut quando) = (linha.trim(), Vec::new());
        while let Some((marca, depois)) = resto.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let Some(t) = instante(marca) else { break };
            quando.push(t);
            resto = depois.trim_start();
        }
        v.extend(quando.into_iter().map(|t| (t, resto.chars().take(200).collect())));
    }
    v.sort_by_key(|x: &(u32, String)| x.0);
    v
}

/// O verso deste instante. Antes do primeiro, e nas pausas, uma nota.
fn em(v: &[(u32, String)], agora: u32) -> &str {
    let i = v.partition_point(|x| x.0 <= agora);
    i.checked_sub(1).map(|i| v[i].1.as_str()).filter(|s| !s.is_empty()).unwrap_or("♪")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_versos_e_os_instantes() {
        let v = ler_lrc("[ar:Alguém]\n[00:10.50] Um\n[00:20.00][01:00.5]Refrão\n[00:30.00]\nsolto\n[99:99.00]x\n[00:12:25]Dois");
        assert_eq!(v, [(10_500, "Um".into()), (12_250, "Dois".into()), (20_000, "Refrão".into()), (30_000, String::new()), (60_500, "Refrão".into())]);
        assert_eq!([0, 10_499, 10_500, 19_999, 31_000, 999_999].map(|t| em(&v, t)), ["♪", "♪", "Um", "Dois", "♪", "Refrão"]);
        assert_eq!(em(&[], 5), "♪");
        assert!(ler_lrc("[[[[:]").is_empty() && ler_lrc("").is_empty());
    }

    /// `-- --ignored a_letra_do_acervo --nocapture`: pergunta ao site de verdade.
    #[test]
    #[ignore = "usa a rede"]
    fn a_letra_do_acervo() {
        let v = procurar("Yellow", "Coldplay", 269_000).expect("o acervo respondeu com a letra");
        eprintln!("{} versos, o primeiro em {} ms", v.len(), v[0].0);
        assert!(v.len() > 10 && v.windows(2).all(|p| p[0].0 <= p[1].0));
    }

    #[test]
    fn so_serve_a_gravacao_do_mesmo_tamanho() {
        let v = serde_json::json!([
            { "duration": 300.0, "syncedLyrics": "[00:01.00]ao vivo" },
            { "duration": 201.0, "syncedLyrics": "[00:01.00]a certa" },
            { "duration": 200.0, "syncedLyrics": null, "plainLyrics": "sem os instantes" },
            { "duration": 203.0, "syncedLyrics": "[00:01.00]quase" },
        ]);
        assert_eq!(escolher(&v, 200_000).unwrap()[0].1, "a certa");
        assert_eq!(escolher(&v, 100_000), None);
        assert!(escolher(&v, 0).is_some() && escolher(&serde_json::json!({ "erro": 1 }), 0).is_none());
        assert_eq!((procurar("Vídeo", "", 0), procurar(" ", "x", 0)), (None, None), "sem artista nem pergunta");
    }
}

//! CADA PROGRAMA REABRE ONDE A PESSOA O DEIXOU: o tamanho, a posição na tela e se estava maximizado. Muitos programas
//! já fazem isso, e uns esquecem o tamanho, outros a tela, outros tudo.
//!
//! SÓ O QUE ELA MEXEU É LEMBRADO. Uma janela que acabou de nascer ainda está onde o Windows a pôs, e isso não é
//! escolha de ninguém: conta o que mudou depois de ela já estar à vista.
//!
//! A TELA EM QUE NASCE CONTINUA SENDO A DA PESSOA (`nasce_aqui`): daqui vem o lugar dentro dela.
//!
//! Aqui só a decisão e o arquivo, sem chamar o Windows. Quem lê e move as janelas é `encaixe`.
use std::collections::HashMap;
use std::path::PathBuf;

/// O retângulo solto, contado do canto da área livre da tela, e a escala dela.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lugar {
    pub r: [i32; 4],
    pub maxima: bool,
    pub escala: f32,
}

/// Os que não se abrem há mais tempo saem.
const MAXIMO: usize = 300;

#[derive(Default)]
pub struct Lugares {
    arquivo: Option<PathBuf>,
    /// Por programa e tipo de janela: o lugar, e quando foi visto por último (para saber quem sai).
    mapa: HashMap<String, (Lugar, u64)>,
    vivas: HashMap<usize, (String, Lugar)>,
    vez: u64,
    mudou: bool,
}

impl Lugares {
    pub fn abrir(arquivo: PathBuf) -> Lugares {
        let mut l = Lugares { arquivo: Some(arquivo), ..Default::default() };
        let texto = l.arquivo.as_ref().and_then(|a| std::fs::read_to_string(a).ok()).unwrap_or_default();
        for linha in texto.lines() {
            let v: Vec<&str> = linha.split('\t').collect();
            let [chave, x, y, w, h, m, e] = v[..] else { continue };
            let n = |s: &str| s.parse::<i32>().ok();
            if let (Some(x), Some(y), Some(w), Some(h), Ok(escala)) = (n(x), n(y), n(w), n(h), e.parse::<f32>()) {
                if w > 0 && h > 0 && (0.5..10.).contains(&escala) {
                    l.vez += 1;
                    l.mapa.insert(chave.into(), (Lugar { r: [x, y, w, h], maxima: m == "1", escala }, l.vez));
                }
            }
        }
        l
    }

    /// As janelas de agora: (qual, chave, lugar). As minimizadas ficam de fora, e continuam valendo como estavam.
    pub fn olhar(&mut self, agora: Vec<(usize, String, Lugar)>, existe: impl Fn(usize) -> bool) {
        self.vivas.retain(|h, _| existe(*h));
        for (h, chave, lugar) in agora {
            let era = self.vivas.insert(h, (chave.clone(), lugar));
            let mexeu = era.is_some_and(|(c, l)| c == chave && l != lugar);
            if mexeu || !self.mapa.contains_key(&chave) {
                self.vez += 1;
                self.mapa.insert(chave, (lugar, self.vez));
                self.mudou = true;
            }
        }
    }

    /// Onde esta janela nova deve ficar. Com outra igual já aberta, quem sabe é o programa.
    pub fn de_quem_nasce(&mut self, h: usize, chave: &str) -> Option<Lugar> {
        if self.vivas.iter().any(|(j, (c, _))| *j != h && c == chave) {
            return None;
        }
        self.vez += 1;
        let vez = self.vez;
        self.mapa.get_mut(chave).map(|l| {
            l.1 = vez;
            l.0
        })
    }

    /// Grava se algo mudou. Num arquivo ao lado, trocado no fim: uma queda no meio não perde o que havia.
    pub fn guardar(&mut self) {
        let Some(a) = self.arquivo.clone().filter(|_| std::mem::take(&mut self.mudou)) else { return };
        let mut v: Vec<_> = self.mapa.iter().filter(|(c, _)| !c.contains(['\t', '\n', '\r'])).collect();
        v.sort_by_key(|(_, l)| l.1);
        let fora = v.len().saturating_sub(MAXIMO);
        let texto: String = v[fora..].iter().map(|(c, (l, _))| format!("{c}\t{}\t{}\t{}\t{}\t{}\t{}\n", l.r[0], l.r[1], l.r[2], l.r[3], l.maxima as u8, l.escala)).collect();
        let sai: Vec<String> = v[..fora].iter().map(|(c, _)| (*c).clone()).collect();
        for c in sai {
            self.mapa.remove(&c);
        }
        let novo = a.with_extension("novo");
        if let Err(e) = std::fs::write(&novo, texto).and_then(|()| std::fs::rename(&novo, &a)) {
            eprintln!("lugar dos apps: não gravou ({e})");
        }
    }
}

/// O retângulo (posição e tamanho) numa área livre deste tamanho e escala: sempre inteiro à vista.
pub fn cabe(l: Lugar, (w, h): (i32, i32), escala: f32) -> [i32; 4] {
    let k = escala / l.escala;
    let m = |v: i32| (v as f32 * k).round() as i32;
    let (lw, lh) = (m(l.r[2]).min(w), m(l.r[3]).min(h));
    [m(l.r[0]).clamp(0, w - lw), m(l.r[1]).clamp(0, h - lh), lw, lh]
}

#[cfg(test)]
mod testes {
    use super::*;
    const fn l(x: i32, w: i32) -> Lugar {
        Lugar { r: [x, 20, w, 600], maxima: false, escala: 1. }
    }

    #[test]
    fn so_o_que_a_pessoa_mexeu_e_lembrado() {
        let a = std::env::temp_dir().join(format!("matrix-lugares-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&a);
        let mut m = Lugares::abrir(a.clone());
        let k = || "c:\\a.exe|classe".to_string();
        assert_eq!(m.de_quem_nasce(1, &k()), None, "nunca visto");
        m.olhar(vec![(1, k(), l(10, 800))], |_| true);
        m.olhar(vec![(1, k(), l(300, 900))], |_| true);
        // Outra igual aberta: não se mexe nela, nem o lugar dela apaga o da primeira.
        m.olhar(vec![(1, k(), l(300, 900)), (2, k(), l(50, 500))], |_| true);
        assert_eq!(m.de_quem_nasce(3, &k()), None);
        // Fechadas as duas, a próxima nasce onde a primeira foi deixada.
        m.olhar(vec![], |_| false);
        m.guardar();
        let mut m = Lugares::abrir(a.clone());
        assert_eq!(m.de_quem_nasce(4, &k()), Some(l(300, 900)));
        // Onde o Windows a pôs ao nascer não vira a escolha.
        m.olhar(vec![(4, k(), l(0, 640))], |_| true);
        m.olhar(vec![], |_| false);
        assert_eq!(m.de_quem_nasce(5, &k()), Some(l(300, 900)));
        std::fs::write(&a, "torto\nx\t1\t2\t0\t4\t0\t1\ny\t1\t2\t3\t4\t1\t1.5\n").unwrap();
        assert_eq!(Lugares::abrir(a.clone()).mapa.len(), 1, "linha estragada não conta");
        let _ = std::fs::remove_file(&a);
    }

    #[test]
    fn cabe_em_qualquer_tela() {
        assert_eq!(cabe(l(300, 900), (3840, 2040), 1.), [300, 20, 900, 600]);
        assert_eq!(cabe(l(300, 900), (3840, 2040), 2.), [600, 40, 1800, 1200], "noutra escala, o mesmo tamanho aos olhos");
        assert_eq!(cabe(l(3000, 900), (1920, 1040), 1.), [1020, 20, 900, 600]);
        assert_eq!(cabe(l(-50, 5000), (1920, 1040), 1.), [0, 20, 1920, 600]);
    }

    #[test]
    fn a_lista_nao_cresce_sem_fim() {
        let a = std::env::temp_dir().join(format!("matrix-lugares-muitos-{}.txt", std::process::id()));
        let mut m = Lugares::abrir(a.clone());
        for i in 0..400 {
            m.olhar(vec![(i, format!("{i}"), l(1, 100))], |_| true);
        }
        m.guardar();
        let m = Lugares::abrir(a.clone());
        assert!(m.mapa.len() == MAXIMO && m.mapa.contains_key("399") && !m.mapa.contains_key("0"));
        let _ = std::fs::remove_file(&a);
    }
}

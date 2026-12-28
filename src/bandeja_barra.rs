//! OS ÍCONES PERTO DO RELÓGIO, NA BARRA (`barra_console`): quais aparecem, e o que o mouse, o teclado e o
//! controle fazem neles. Quem os recebe é `bandeja`; quem os pinta, `barra_vidro`.
//!
//! CABEM SEIS de cada vez. Com mais, o último lugar passa para os seguintes, e dá a volta: ninguém fica
//! escondido num menu.
//!
//! O CONTROLE E O TECLADO: a maioria dos programas abre o menu onde o cursor está, e não onde o ícone
//! está. Por isso o cursor vai para o ícone antes de o dono ser avisado, e o menu nasce ao lado dele.
use crate::bandeja::{gesto, icones};
use crate::bandeja_dados::{Botao, Gesto, Icone};
use crate::barra_vidro::Miudo;
use std::cell::Cell;
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::*;

const CABEM: usize = 6;
/// Quanto o cursor para num deles antes de o nome aparecer.
pub const PARADO: Duration = Duration::from_millis(350);

thread_local! {
    static PAGINA: Cell<usize> = const { Cell::new(0) };
    static SOBRE: Cell<u32> = const { Cell::new(0) };
    /// O último botão que desceu: em quem, qual e quando. O segundo a tempo é um clique duplo.
    static DESCEU: Cell<Option<(u32, Botao, Instant)>> = const { Cell::new(None) };
    static APERTADO: Cell<Option<(u32, Botao)>> = const { Cell::new(None) };
    #[cfg(test)]
    pub static EXEMPLO: std::cell::RefCell<Vec<Miudo>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Quais dos `n` ficam nesta página, e se há o lugar que passa para a seguinte.
fn da_pagina(n: usize, pagina: usize) -> (std::ops::Range<usize>, bool) {
    if n <= CABEM {
        return (0..n, false);
    }
    let cada = CABEM - 1;
    let de = pagina % n.div_ceil(cada) * cada;
    (de..(de + cada).min(n), true)
}

/// O que a ilha mostra agora.
pub fn a_mostrar() -> Vec<Miudo> {
    #[cfg(test)]
    if EXEMPLO.with(|e| !e.borrow().is_empty()) {
        return EXEMPLO.with(|e| e.borrow().clone());
    }
    let todos = icones();
    let (quais, mais) = da_pagina(todos.len(), PAGINA.get());
    let mut v: Vec<Miudo> = todos[quais].iter().map(|i| Miudo { id: i.id, imagem: i.imagem.clone() }).collect();
    if mais {
        v.push(Miudo::default());
    }
    v
}

/// O nome para mostrar em cima do ícone. Com o mouse, o dono da versão 4 mostra o dele.
pub fn dica(id: u32, pelo_controle: bool) -> Option<String> {
    if id == 0 {
        return Some("Mais ícones".into());
    }
    icones().iter().find(|i| i.id == id).and_then(|i| texto_da_dica(i, pelo_controle))
}

fn texto_da_dica(i: &Icone, pelo_controle: bool) -> Option<String> {
    (!i.dica.is_empty() && (pelo_controle || !i.dica_do_dono())).then(|| i.dica.clone())
}

fn duplo(antes: Option<(u32, Botao, Instant)>, id: u32, b: Botao, agora: Instant, a_tempo: Duration) -> bool {
    antes.is_some_and(|(i, q, t)| (i, q) == (id, b) && agora.duration_since(t) <= a_tempo)
}

/// O cursor andou pela barra, ou saiu dela. `em`: o ícone debaixo dele.
pub fn passou(em: Option<u32>, onde: (i32, i32)) {
    let id = em.unwrap_or(0);
    let antes = SOBRE.replace(id);
    if antes != id {
        if antes != 0 {
            gesto(antes, Gesto::Saiu, onde);
        }
        if id != 0 {
            gesto(id, Gesto::Chegou, onde);
        }
    } else if id != 0 {
        gesto(id, Gesto::Andou, onde);
    }
}

/// Um botão do mouse desceu ou subiu neste lugar. `true`: a página mudou.
pub fn botao(m: u32, id: u32, onde: (i32, i32)) -> bool {
    let (b, desceu) = match m {
        WM_LBUTTONDOWN => (Botao::Esquerdo, true),
        WM_RBUTTONDOWN => (Botao::Direito, true),
        WM_MBUTTONDOWN => (Botao::Meio, true),
        WM_LBUTTONUP => (Botao::Esquerdo, false),
        WM_RBUTTONUP => (Botao::Direito, false),
        _ => (Botao::Meio, false),
    };
    if desceu {
        APERTADO.set(Some((id, b)));
        if id != 0 {
            let agora = Instant::now();
            let a_tempo = Duration::from_millis(unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() } as u64);
            let segundo = duplo(DESCEU.get(), id, b, agora, a_tempo);
            DESCEU.set((!segundo).then_some((id, b, agora)));
            gesto(id, if segundo { Gesto::Duplo(b) } else { Gesto::Desceu(b) }, onde);
        }
        return false;
    }
    // Só vale o que desceu e subiu no mesmo.
    if APERTADO.take() != Some((id, b)) {
        return false;
    }
    if id == 0 {
        PAGINA.set(PAGINA.get().wrapping_add(1));
        return true;
    }
    gesto(id, Gesto::Subiu(b), onde);
    false
}

/// O A (ou o X, que pede o menu) do controle num deles. `true`: a página mudou.
pub fn controle(id: u32, menu: bool, onde: (i32, i32)) -> bool {
    if id == 0 {
        PAGINA.set(PAGINA.get().wrapping_add(1));
        return true;
    }
    unsafe {
        let _ = SetCursorPos(onde.0, onde.1);
    }
    gesto(id, if menu { Gesto::TeclaDoMenu } else { Gesto::Tecla }, onde);
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ninguem_fica_sem_aparecer() {
        assert_eq!(da_pagina(0, 5), (0..0, false));
        assert_eq!(da_pagina(6, 3), (0..6, false));
        for n in 7..40 {
            let mut vistos = vec![0; n];
            for p in 0..n.div_ceil(CABEM - 1) {
                let (r, mais) = da_pagina(n, p);
                assert!(mais && r.len() < CABEM && !r.is_empty());
                r.for_each(|i| vistos[i] += 1);
            }
            assert!(vistos.iter().all(|v| *v == 1), "{n}: {vistos:?}");
            assert_eq!(da_pagina(n, 0), da_pagina(n, n.div_ceil(CABEM - 1)), "dá a volta");
        }
    }

    #[test]
    fn o_clique_duplo_e_do_mesmo_icone_e_a_tempo() {
        let t = Instant::now();
        let (meio, longe) = (t + Duration::from_millis(300), t + Duration::from_millis(900));
        let a = Some((1, Botao::Esquerdo, t));
        let limite = Duration::from_millis(500);
        assert!(duplo(a, 1, Botao::Esquerdo, meio, limite));
        assert!(!duplo(a, 2, Botao::Esquerdo, meio, limite) && !duplo(a, 1, Botao::Direito, meio, limite) && !duplo(a, 1, Botao::Esquerdo, longe, limite) && !duplo(None, 1, Botao::Esquerdo, meio, limite));
    }

    #[test]
    fn passar_de_pagina_so_no_clique_inteiro() {
        assert!(!botao(WM_LBUTTONUP, 0, (0, 0)), "subiu sem ter descido");
        assert!(!botao(WM_LBUTTONDOWN, 0, (0, 0)));
        assert!(!botao(WM_LBUTTONUP, 9, (0, 0)), "subiu noutro");
        botao(WM_LBUTTONDOWN, 0, (0, 0));
        assert!(botao(WM_LBUTTONUP, 0, (0, 0)));
        assert!(controle(0, false, (0, 0)));
    }
}

//! O APP NASCE NA TELA EM QUE A PESSOA ESTÁ. O Windows abre cada programa onde ele estava da última vez:
//! quem clica numa tela vê o app aparecer na outra.
//!
//! A TELA É A DO CURSOR NA HORA EM QUE O PROGRAMA COMEÇOU, e não na hora em que a janela apareceu: um
//! programa demora segundos para abrir, e nesse meio tempo a pessoa já pode estar em outro lugar.
//!
//! SÓ O QUE A PESSOA ABRIU. Programa que começa sem ninguém ter mexido no PC (o que abre com o Windows, um
//! aviso) fica onde nasceu, e o que ela mesma abre de dentro de um programa (outra janela do navegador)
//! também: ali quem sabe o lugar é o programa. Cada janela é levada uma vez; depois é da pessoa.
//!
//! Aqui só a decisão, sem chamar o Windows. Quem ouve as janelas nascerem é `arrasto`.
use std::collections::VecDeque;

/// Um segundo, na unidade em que o Windows conta a hora dos processos.
pub const SEGUNDO: u64 = 10_000_000;
/// Quanto antes do programa a pessoa tem de ter apertado algo para ele ser dela.
const MEXEU: u64 = 3 * SEGUNDO;
/// Até quando a janela de um programa ainda é a de abertura.
const NOVO: u64 = 60 * SEGUNDO;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Passo {
    quando: u64,
    tela: isize,
    /// A hora do último toque no mouse, no teclado ou no controle.
    toque: u64,
}

/// Por onde o cursor andou no último minuto.
#[derive(Default)]
pub struct Rastro(VecDeque<Passo>);

impl Rastro {
    pub fn anotar(&mut self, quando: u64, tela: isize, toque: u64) {
        if self.0.back().is_some_and(|p| p.quando > quando) {
            // O relógio do PC foi acertado para trás.
            self.0.clear();
        }
        while self.0.len() > 1 && self.0[1].quando + NOVO < quando {
            self.0.pop_front();
        }
        self.0.push_back(Passo { quando, tela, toque });
    }
    /// Em que tela a pessoa estava em `quando`, se tinha acabado de mexer em algo.
    fn tela_em(&self, quando: u64) -> Option<isize> {
        let i = self.0.iter().rposition(|p| p.quando <= quando)?;
        // O toque que abriu o programa pode só ter sido visto na olhada seguinte.
        let perto = [self.0.get(i), self.0.get(i + 1)];
        perto.iter().flatten().any(|p| p.toque <= quando + SEGUNDO && p.toque + MEXEU >= quando).then_some(self.0[i].tela)
    }
}

/// O que se sabe de uma janela que acabou de aparecer.
#[derive(Clone, Copy, Debug)]
pub struct Nova {
    pub tela: isize,
    pub agora: u64,
    /// Quando o programa dela começou.
    pub nasceu: u64,
    /// Quem estava na frente era o mesmo programa.
    pub do_mesmo: bool,
}

/// Para que tela a janela vai; `None`: fica onde nasceu.
pub fn destino(n: Nova, rastro: &Rastro) -> Option<isize> {
    let novo = n.nasceu + NOVO >= n.agora;
    let tela = if novo {
        rastro.tela_em(n.nasceu)
    } else if n.do_mesmo {
        None
    } else {
        // O programa já estava aberto e foi chamado de fora (um atalho, um link): vale agora.
        rastro.tela_em(n.agora)
    }?;
    (tela != n.tela).then_some(tela)
}

#[cfg(test)]
mod tests {
    use super::*;
    const S: u64 = SEGUNDO;
    const AQUI: isize = 1;
    const LA: isize = 2;

    fn rastro(passos: &[(u64, isize, u64)]) -> Rastro {
        let mut r = Rastro::default();
        for &(q, t, toque) in passos {
            r.anotar(q, t, toque);
        }
        r
    }

    #[test]
    fn o_app_vem_para_a_tela_de_quem_o_abriu() {
        // Clicou aos 100 s aqui; o programa começou logo depois, e a janela só veio aos 108, já com o cursor lá.
        let r = rastro(&[(99 * S, AQUI, 99 * S), (100 * S, AQUI, 100 * S), (101 * S, AQUI, 100 * S), (107 * S, LA, 107 * S)]);
        let n = Nova { tela: LA, agora: 108 * S, nasceu: 100 * S + S / 5, do_mesmo: false };
        assert_eq!(destino(n, &r), Some(AQUI));
        assert_eq!(destino(Nova { tela: AQUI, ..n }, &r), None, "já está certa");
    }

    #[test]
    fn o_que_abre_sozinho_fica_onde_nasceu() {
        let r = rastro(&[(100 * S, AQUI, 40 * S), (101 * S, AQUI, 40 * S)]);
        assert_eq!(destino(Nova { tela: LA, agora: 102 * S, nasceu: 101 * S, do_mesmo: false }, &r), None);
        assert_eq!(destino(Nova { tela: LA, agora: 102 * S, nasceu: 101 * S, do_mesmo: false }, &Rastro::default()), None);
    }

    #[test]
    fn programa_ja_aberto_so_vem_se_foi_chamado_de_fora() {
        let r = rastro(&[(500 * S, AQUI, 500 * S)]);
        let n = Nova { tela: LA, agora: 501 * S, nasceu: S, do_mesmo: false };
        assert_eq!(destino(n, &r), Some(AQUI));
        assert_eq!(destino(Nova { do_mesmo: true, ..n }, &r), None, "outra janela do próprio navegador");
    }

    #[test]
    fn o_rastro_nao_cresce_nem_se_perde_com_o_relogio() {
        let mut r = Rastro::default();
        for i in 0..5000u64 {
            r.anotar(i * S / 2, AQUI, i * S / 2);
        }
        assert!(r.0.len() < 130, "{}", r.0.len());
        r.anotar(S, LA, S);
        assert_eq!((r.0.len(), r.tela_em(S)), (1, Some(LA)));
    }
}

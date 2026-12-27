//! Em que pé está a tela de bloqueio e o que cada acontecimento faz. Não desenha nem chama o
//! Windows: é aqui que se prova que ninguém entra sem a senha.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Estado {
    /// O relógio.
    #[default]
    Trancada,
    /// O painel da senha.
    Pedindo,
    /// A senha está sendo conferida, noutra thread.
    Conferindo,
    /// Entrou: só falta a animação.
    Abrindo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fato {
    /// Uma tecla, um clique, um botão do controle.
    Chamou,
    /// O B, o Esc ou ninguém mexeu por um tempo.
    Desistiu,
    Enviou,
    Certa,
    Errada,
    /// O bloqueio do Windows, por cima do nosso, foi aberto com a senha dele.
    WindowsAbriu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ordem {
    Pedir,
    Recolher,
    Conferir,
    Recusar,
    Abrir,
}

/// `livre`: a pessoa escolheu entrar sem senha.
pub fn passo(e: Estado, f: Fato, livre: bool) -> (Estado, Option<Ordem>) {
    use {Estado::*, Fato::*};
    match (e, f) {
        (Abrindo, _) => (Abrindo, None),
        (_, WindowsAbriu) => (Abrindo, Some(Ordem::Abrir)),
        (Trancada, Chamou) if livre => (Abrindo, Some(Ordem::Abrir)),
        (Trancada, Chamou) => (Pedindo, Some(Ordem::Pedir)),
        (Pedindo, Desistiu) => (Trancada, Some(Ordem::Recolher)),
        (Pedindo, Enviou) => (Conferindo, Some(Ordem::Conferir)),
        (Conferindo, Certa) => (Abrindo, Some(Ordem::Abrir)),
        (Conferindo, Errada) => (Pedindo, Some(Ordem::Recusar)),
        (e, _) => (e, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_entra_quem_acerta_a_senha() {
        // Todos os caminhos de até sete acontecimentos: sem uma resposta certa a uma pergunta feita,
        // e sem o Windows, a tela não abre.
        let fatos = [Fato::Chamou, Fato::Desistiu, Fato::Enviou, Fato::Certa, Fato::Errada];
        fn andar(e: Estado, resta: u32, fatos: &[Fato], perguntou: bool) {
            for &f in fatos {
                let (para, ordem) = passo(e, f, false);
                if para == Estado::Abrindo {
                    assert!(perguntou && f == Fato::Certa, "{e:?} {f:?}");
                    continue;
                }
                assert_ne!(ordem, Some(Ordem::Abrir));
                if resta > 0 {
                    andar(para, resta - 1, fatos, ordem == Some(Ordem::Conferir) || perguntou && para == Estado::Conferindo);
                }
            }
        }
        andar(Estado::Trancada, 6, &fatos, false);
    }

    #[test]
    fn uma_resposta_atrasada_nao_abre() {
        assert_eq!(passo(Estado::Trancada, Fato::Certa, false), (Estado::Trancada, None));
        assert_eq!(passo(Estado::Pedindo, Fato::Certa, false), (Estado::Pedindo, None));
    }

    #[test]
    fn sem_senha_qualquer_tecla_abre_e_o_windows_vale() {
        assert_eq!(passo(Estado::Trancada, Fato::Chamou, true).1, Some(Ordem::Abrir));
        for e in [Estado::Trancada, Estado::Pedindo, Estado::Conferindo] {
            assert_eq!(passo(e, Fato::WindowsAbriu, false), (Estado::Abrindo, Some(Ordem::Abrir)));
        }
        assert_eq!(passo(Estado::Abrindo, Fato::WindowsAbriu, false).1, None, "uma vez só");
    }
}

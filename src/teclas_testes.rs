//! A decisão de cada tecla, sem gancho nenhum no PC de quem roda. A prova inteira fica em `troca_vidro`.
use super::*;

/// Quem viria para a frente, e quantos milissegundos depois do aperto.
pub static TROCAS: Mutex<Vec<(usize, f64)>> = Mutex::new(Vec::new());

/// Como o Win+Tab.
pub fn fixar() {
    FIXA.store(true, Ordering::Release);
    ATIVA.store(true, Ordering::Release);
    assert!(recado(COMECA, 1, 1));
}

const TODAS: u8 = ALT_TAB | WIN_V | WIN_R;
const NADA: Presas = Presas { alt: false, ctrl: false, shift: false, win: false };
const ALT: Presas = Presas { alt: true, ..NADA };
const WIN: Presas = Presas { win: true, ..NADA };
fn vk(k: VIRTUAL_KEY) -> u32 {
    k.0 as u32
}

#[test]
fn so_os_atalhos_ligados_sao_nossos() {
    let d = |o, k, p| decide(false, o, vk(k), true, false, p);
    assert_eq!(d(TODAS, VK_TAB, ALT), Faz::Comeca(1));
    assert_eq!(d(TODAS, VK_TAB, Presas { shift: true, ..ALT }), Faz::Comeca(-1));
    assert_eq!(d(TODAS, VK_V, WIN), Faz::Abre(WIN_V));
    assert_eq!(d(TODAS, VK_R, WIN), Faz::Abre(WIN_R));
    // Desligado, cada um volta a ser do Windows.
    assert_eq!((d(WIN_V | WIN_R, VK_TAB, ALT), d(ALT_TAB | WIN_R, VK_V, WIN), d(ALT_TAB | WIN_V, VK_R, WIN)), (Faz::Passa, Faz::Passa, Faz::Passa));
    assert_eq!((d(TODAS, VK_TAB, WIN), d(WIN_V, VK_TAB, WIN)), (Faz::Fixa, Faz::Passa));
    // Ctrl+Alt+Tab, Win+Ctrl+Tab, Win+Shift+V, Win+Ctrl+R, Ctrl+V e as letras sozinhas.
    for (k, p) in [(VK_TAB, Presas { ctrl: true, ..ALT }), (VK_TAB, Presas { ctrl: true, ..WIN }), (VK_TAB, NADA), (VK_V, Presas { shift: true, ..WIN }), (VK_R, Presas { ctrl: true, ..WIN }), (VK_V, Presas { ctrl: true, ..NADA }), (VK_R, NADA)] {
        assert_eq!(d(TODAS, k, p), Faz::Passa, "{k:?} {p:?}");
    }
}

#[test]
fn as_setas_so_com_a_tecla_windows_sozinha() {
    let d = |o, k, p| decide(false, o, vk(k), true, false, p);
    assert_eq!([VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN].map(|k| d(WIN_SETAS, k, WIN)), [Direction::Left, Direction::Right, Direction::Up, Direction::Down].map(Faz::Seta));
    let shift = Presas { shift: true, ..WIN };
    assert_eq!([d(WIN_SETAS, VK_LEFT, shift), d(WIN_SETAS, VK_M, shift), d(WIN_SETAS, VK_D, WIN), d(WIN_SETAS, VK_HOME, WIN), d(WIN_SETAS, VK_RETURN, WIN)], [Faz::Janela(Atalho::Tela(-1)), Faz::Janela(Atalho::DevolverTudo), Faz::Janela(Atalho::AreaDeTrabalho), Faz::Janela(Atalho::SoEsta), Faz::Janela(Atalho::TelaCheia)]);
    assert_eq!([d(WIN_SETAS, VK_1, WIN), d(WIN_SETAS, VK_0, WIN), d(WIN_SETAS, VK_1, NADA), d(TODAS, VK_D, WIN), d(WIN_SETAS, VK_D, shift)], [Faz::Numero(1), Faz::Numero(10), Faz::Passa, Faz::Passa, Faz::Passa]);
    // Win+Ctrl+seta (as áreas virtuais) são do Windows, e a seta sozinha é do jogo.
    for (o, p) in [(TODAS, WIN), (WIN_SETAS, NADA), (WIN_SETAS, Presas { ctrl: true, ..WIN }), (WIN_SETAS, ALT)] {
        assert_eq!(d(o, VK_LEFT, p), Faz::Passa, "{o} {p:?}");
    }
    assert_eq!(decide(false, WIN_SETAS, vk(VK_LEFT), true, true, WIN), Faz::Engole, "segurada, um passo só");
}

#[test]
fn com_a_escolha_aberta() {
    let d = |k, p| decide(true, TODAS, vk(k), true, false, p);
    assert_eq!((d(VK_TAB, ALT), d(VK_TAB, Presas { shift: true, ..ALT })), (Faz::Passo(1), Faz::Passo(-1)));
    assert_eq!((d(VK_LEFT, ALT), d(VK_DOWN, ALT)), (Faz::Anda(-1, 0), Faz::Anda(0, 1)));
    assert_eq!((d(VK_DELETE, ALT), d(VK_ESCAPE, ALT), d(VK_RETURN, ALT)), (Faz::Fecha, Faz::Desiste, Faz::Escolhe));
    assert_eq!(decide(true, TODAS, vk(VK_DELETE), true, true, ALT), Faz::Engole, "segurado, o Delete fecha uma só");
    assert_eq!(d(VK_F4, ALT), Faz::Engole, "Alt+F4 aqui fecharia a janela de trás");
    assert_eq!((d(VK_LSHIFT, ALT), d(VK_LMENU, ALT)), (Faz::Passa, Faz::Passa));
    assert_eq!(decide(true, TODAS, vk(VK_LMENU), false, false, NADA), Faz::Solta);
    // A subida é de quem ficou com a descida, mesmo com a escolha já acabada.
    assert_eq!((decide(false, TODAS, vk(VK_TAB), false, true, NADA), decide(false, TODAS, vk(VK_TAB), false, false, NADA)), (Faz::Engole, Faz::Passa));
    assert_eq!(decide(false, TODAS, vk(VK_TAB), true, true, ALT), Faz::Engole, "a repetição não abre outra escolha");
}

#[test]
fn a_ordem_e_a_de_uso() {
    let usadas = [3, 2, 9];
    assert_eq!(ordenar(vec![1, 2, 3, 4], 3, &usadas, |h| h == 1), [3, 2, 4, 1], "a da frente, as usadas, as outras e a sempre no topo");
    assert_eq!(ordenar(vec![1, 2, 3, 4], 4, &[], |_| false), [4, 1, 2, 3]);
    assert_eq!((primeira(&[3, 2, 4], 3, 1), primeira(&[3, 2, 4], 3, -1), primeira(&[3, 2, 4], 0, 1)), (1, 2, 0));
    assert_eq!((primeira(&[3], 3, 1), primeira(&[], 3, 1), primeira(&[], 3, -1)), (0, 0, 0));
    assert_eq!((proxima(2, 3, 1, false), proxima(2, 3, 1, true), proxima(0, 3, -1, false), proxima(0, 0, 1, false)), (0, 2, 2, 0));
    let mut u = vec![1, 2];
    usou(&mut u, 2);
    usou(&mut u, 5);
    assert_eq!(u, [5, 2, 1]);
}

#[test]
fn a_tecla_devolvida_e_um_alt_tab_inteiro() {
    let t = |alt, shift| toque_devolvido(alt, shift).map(|(k, s)| (k.0, s)).collect::<Vec<_>>();
    let (tab, alt, shift) = (VK_TAB.0, VK_LMENU.0, VK_LSHIFT.0);
    assert_eq!(t(false, false), [(tab, false), (tab, true)]);
    assert_eq!(t(true, false), [(alt, false), (tab, false), (tab, true), (alt, true)]);
    assert_eq!(t(false, true), [(shift, false), (tab, false), (tab, true), (shift, true)]);
}

#[test]
fn a_pasta_do_jogo_e_o_anti_cheat_dentro_dela() {
    assert_eq!(raiz_do_jogo(r"d:\jogos\tal\binaries\win64\tal.exe"), std::path::PathBuf::from(r"d:\jogos\tal"));
    assert_eq!(raiz_do_jogo(r"d:\jogos\tal\tal.exe"), std::path::PathBuf::from(r"d:\jogos\tal"));
    let p = std::env::temp_dir().join(format!("matrix-teclas-{}", std::process::id()));
    std::fs::create_dir_all(p.join("EasyAntiCheat")).unwrap();
    assert!(crate::dlss5_ficha::anti_cheat(&[Some(&p)]).is_some());
    std::fs::remove_dir_all(&p).unwrap();
}

#[test]
fn as_opcoes_sao_as_da_pessoa() {
    let mut ui = crate::layout::UiState::default();
    assert_eq!(opcoes(&ui), 0, "de fábrica, tudo é do Windows");
    (ui.alt_tab, ui.executar) = (true, true);
    assert_eq!(opcoes(&ui), ALT_TAB | WIN_R);
}

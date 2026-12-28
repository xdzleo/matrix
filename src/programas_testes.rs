//! Nada aqui desinstala um programa de verdade: o desinstalador é um processo de mentira nosso, e o painel só abre
//! na área separada.
use super::*;

fn p(nome: &str, tamanho: u64, data: u32) -> Programa {
    Programa { chave: nome.into(), nome: nome.into(), versao: "1.2".into(), de_quem: "Quem Fez".into(), tamanho, data, icone: Icone::Nenhum, como: Como::Comando { exe: r"C:\nao-existe.exe".into(), args: String::new() }, pasta: None }
}

#[test]
fn ordena_e_acha() {
    let v = [p("Ação", 5, 20260101), p("Bloco", 50, 0), p("Coração", 0, 20261228)];
    assert_eq!(escolher(&v, Ordem::Nome, ""), [0, 1, 2]);
    assert_eq!(escolher(&v, Ordem::Tamanho, ""), [1, 0, 2]);
    assert_eq!(escolher(&v, Ordem::Data, ""), [2, 0, 1]);
    assert_eq!(escolher(&v, Ordem::Nome, "ACAO"), [0, 2], "sem acento e sem maiúscula");
    assert_eq!(escolher(&v, Ordem::Nome, "quem blo"), [1]);
    assert!(escolher(&v, Ordem::Nome, "xyz").is_empty());
    assert_eq!((data(20260105), data(0)), ("05/01/2026".into(), String::new()));
    assert_eq!(detalhe(&v[0]), "1.2  ·  Quem Fez");
}

fn bombear(ms: u64) {
    let ate = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < ate {
        let mut m = MSG::default();
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn bombear_ate(o_que: &str, f: impl Fn() -> bool) {
    let ate = Instant::now() + Duration::from_secs(25);
    while !f() {
        assert!(Instant::now() < ate, "não aconteceu: {o_que}");
        bombear(5);
    }
}

/// Só na área separada (`scripts/area-separada.py`). Com a lista deste PC, e um programa de mentira nela.
#[test]
#[ignore = "só na área de trabalho separada"]
fn o_painel_de_desinstalar() {
    use crate::input::{Direction, Kind};
    use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTOPRIMARY};
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    unsafe {
        crate::covers::init_com();
        let tela = MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY);
        crate::barra_console::atualizar(tela, true, false);
        bombear(600);
        let ancora = || ancora_solta(tela.0 as isize).unwrap();
        let mut abrir_em = Vec::new();
        let mut lista_em = Vec::new();
        for _ in 0..7 {
            let t = Instant::now();
            assert!(super::abrir(ancora(), ""));
            abrir_em.push(t.elapsed().as_secs_f64() * 1e3);
            bombear_ate("a lista", || com(|p| p.lista.is_some()) == Some(true));
            lista_em.push(t.elapsed().as_secs_f64() * 1e3);
            super::fechar();
            bombear(500);
            assert!(com(|_| ()).is_none(), "fechado, tudo se foi");
        }
        eprintln!("abrir {abrir_em:.1?} ms; com a lista {lista_em:.1?} ms");
        assert!(super::abrir(ancora(), ""));
        bombear_ate("a lista", || com(|p| p.lista.is_some()) == Some(true));
        // O de mentira, no lugar de um de verdade: nenhum programa do PC é usado daqui em diante.
        com(|p| {
            p.leitura = None;
            p.lista.as_mut().unwrap().insert(0, super::tests::p("Aaa de mentira", 1 << 30, 20261228));
            p.reordenar();
            p.repintar();
            p.controle = true;
        });
        bombear(1200);
        esvaziar();
        assert!(com(|p| !p.icones.is_empty()).unwrap(), "os ícones chegaram");
        entrada(Kind::Move(Direction::Down));
        entrada(Kind::Move(Direction::Up));
        assert_eq!(com(|p| p.foco.clone()).unwrap().as_deref(), Some("Aaa de mentira"));
        entrada(Kind::Accept);
        entrada(Kind::Accept);
        assert!(com(|p| p.armado.is_some() && p.saindo.is_empty()).unwrap(), "dois toques seguidos são um só");
        entrada(Kind::Back);
        assert!(aberto() && com(|p| p.armado.is_none()).unwrap(), "o B desiste");
        entrada(Kind::Accept);
        bombear(700);
        entrada(Kind::Move(Direction::Down));
        entrada(Kind::Move(Direction::Up));
        assert!(com(|p| p.armado.is_none()).unwrap(), "andar também");
        entrada(Kind::Accept);
        bombear(700);
        entrada(Kind::Accept);
        assert!(com(|p| p.saindo.contains_key("Aaa de mentira")).unwrap());
        // Quem chama o desinstalador é o laço, e aqui não há laço: o pedido está na fila dele.
        assert!(matches!(crate::barra_console::cliques().as_slice(), [Acao::Desinstalar(p)] if p.nome == "Aaa de mentira"));
        // Saiu da lista: o recado diz.
        let resto = com(|p| p.lista.clone().unwrap()[1..].to_vec()).unwrap();
        entregar(Volta::Lista(resto));
        bombear_ate("o recado", || com(|p| p.recado.contains("foi desinstalado")).unwrap());
        // Procurar pelo teclado.
        let h = com(|p| p.hwnd).unwrap();
        for c in "zzzzqq".chars() {
            SendMessageW(h, WM_CHAR, WPARAM(c as usize), LPARAM(0));
        }
        assert!(com(|p| p.ordem_a_vista.is_empty()).unwrap());
        entrada(Kind::Accept);
        SendMessageW(h, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
        assert!(aberto() && com(|p| p.busca.is_empty() && !p.ordem_a_vista.is_empty()).unwrap());
        for o in [Ordem::Tamanho, Ordem::Data] {
            entrada(Kind::TabNext);
            assert_eq!(com(|p| p.ordem).unwrap(), o);
        }
        entrada(Kind::Back);
        assert!(!aberto());
        bombear(500);
        assert!(!IsWindow(h).as_bool());
        destruir();
        crate::barra_console::destruir();
    }
}

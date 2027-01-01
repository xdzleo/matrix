use super::*;
use crate::input::{Direction, Kind};
use crate::vidro_solto::prova::*;

/// Sem a área de transferência: a lista é enchida à mão, e colar não tem quem ouça.
/// `python -I scripts/area-separada.py saida.txt <teste>.exe --ignored --exact copiados_vidro::testes::a_lista_de_verdade --nocapture`
#[test]
#[ignore = "só na área de trabalho separada"]
fn a_lista_de_verdade() {
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    unsafe {
        crate::covers::init_com();
        // No Matrix o compositor já está ligado, pela barra: sem ele a conta seria a dele.
        crate::barra_vidro::compositor().unwrap();
        bombear(1500);
        let zero = memoria();
        abrir();
        assert!(aberto(), "abre vazia também");
        bombear(500);
        let tirar = |nome: &str| {
            let (raiz, t) = com(|p| (p.s.raiz.clone(), (p.s.janela.right - p.s.janela.left, p.s.janela.bottom - p.s.janela.top))).unwrap();
            fotografar(&raiz, t, nome);
        };
        tirar("copiados-vazio.bmp");
        // A lista que chega com o painel aberto aparece.
        copiados::testes::encher();
        chegou();
        bombear_ate("a lista chegar", || com(|p| p.lista.len() == 11).unwrap());
        bombear(300);
        tirar("copiados.bmp");
        let h = com(|p| p.s.hwnd).unwrap();
        let tecla = |k: VIRTUAL_KEY| {
            SendMessageW(h, WM_KEYDOWN, WPARAM(k.0 as usize), LPARAM(0));
        };
        let estado = || com(|p| (p.foco, p.topo, p.lista.len())).unwrap();
        (0..20).for_each(|_| tecla(VK_DOWN));
        assert_eq!(estado(), (10, 5, 11));
        tecla(VK_HOME);
        assert_eq!(estado(), (0, 0, 11));
        // Fixar, apagar uma e apagar o resto.
        entrada(Kind::Move(Direction::Down));
        let imagem = com(|p| (p.lista[1].id, p.lista[1].mostra.mini.is_some())).unwrap();
        assert!(imagem.1);
        tecla(VK_F2);
        assert!(com(|p| p.lista[1].fixo).unwrap());
        // Digitar acha; o Esc limpa a busca sem fechar.
        for u in "PAGINA".encode_utf16() {
            SendMessageW(h, WM_CHAR, WPARAM(u as usize), LPARAM(0));
        }
        assert_eq!(estado(), (0, 0, 1));
        SendMessageW(h, WM_CHAR, WPARAM('?' as usize), LPARAM(0));
        assert_eq!(estado().2, 0);
        SendMessageW(h, WM_CHAR, WPARAM(8), LPARAM(0));
        assert_eq!(estado().2, 1);
        tirar("copiados-busca.bmp");
        tecla(VK_ESCAPE);
        assert!(aberto() && estado() == (0, 0, 11));
        tecla(VK_DOWN);
        tecla(VK_UP);
        tecla(VK_DELETE);
        assert_eq!(estado(), (0, 0, 10));
        let clica = |o: Onde| {
            let r = com(|p| p.s.na_janela(p.quadro(o).unwrap())).unwrap();
            // Longe dos botões da linha.
            let l = LPARAM((r.x + r.w * if matches!(o, Onde::Item(_)) { 0.3 } else { 0.5 }) as isize | (r.cy() as isize) << 16);
            for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
                SendMessageW(h, m, WPARAM(0), l);
            }
        };
        clica(Onde::Apagar(2));
        assert_eq!(estado().2, 9);
        clica(Onde::Fixar(3));
        assert!(com(|p| p.lista[3].fixo).unwrap());
        bombear(300);
        tirar("copiados-fixados.bmp");
        clica(Onde::Tudo);
        assert_eq!(estado().2, 2, "os fixados ficam");
        assert!(com(|p| p.lista.iter().any(|c| c.id == imagem.0)).unwrap());
        bombear(1200);
        eprintln!("aberto e parado: {:.3} ms de processador por segundo", parado(3000));
        clica(Onde::Item(1));
        assert!(!aberto(), "escolher fecha");
        bombear(700);

        copiados::testes::encher();
        bombear(3000);
        let antes = memoria();
        let mut v = Vec::new();
        for _ in 0..25 {
            let t = Instant::now();
            abrir();
            let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            v.push(t.elapsed().as_secs_f64() * 1e3);
            bombear(60);
            fechar();
            bombear(350);
            assert!(PAINEL.with(|p| p.borrow().is_none()));
        }
        medida("do pedido à lista na tela", v);
        bombear(3000);
        eprintln!("memória, fechado: a primeira vez {:+.1} MB, mais 25 vezes {:+.1} MB", antes - zero, memoria() - antes);
        copiados::apagar_tudo();
        copiados::apagar_tudo();
    }
}

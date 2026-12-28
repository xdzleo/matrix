use super::*;
use crate::input::{Direction, Kind};
use crate::vidro_solto::prova::*;

/// Nada se abre: a cópia de teste é barrada em `launch`.
/// `python -I scripts/area-separada.py saida.txt <teste>.exe --ignored --exact executar_vidro::testes::o_campo_de_verdade --nocapture`
#[test]
#[ignore = "só na área de trabalho separada"]
fn o_campo_de_verdade() {
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    unsafe {
        crate::covers::init_com();
        // No Matrix o compositor já está ligado, pela barra: sem ele a conta seria a dele.
        crate::barra_vidro::compositor().unwrap();
        bombear(1500);
        let zero = memoria();
        abrir();
        assert!(aberto());
        let h = com(|p| p.s.hwnd).unwrap();
        let tirar = |nome: &str| {
            bombear(350);
            let (raiz, t) = com(|p| (p.s.raiz.clone(), (p.s.janela.right - p.s.janela.left, p.s.janela.bottom - p.s.janela.top))).unwrap();
            fotografar(&raiz, t, nome);
        };
        let escrever = |s: &str| s.encode_utf16().for_each(|c| { SendMessageW(h, WM_CHAR, WPARAM(c as usize), LPARAM(0)); });
        let tecla = |k: VIRTUAL_KEY| { SendMessageW(h, WM_KEYDOWN, WPARAM(k.0 as usize), LPARAM(0)); };
        let campo = || com(|p| p.campo.texto()).unwrap();
        bombear(300);
        tirar("executar-vazio.bmp");
        let t = Instant::now();
        escrever("not");
        bombear_ate("as sugestões", || com(|p| p.linhas.iter().any(|l| l.eq_ignore_ascii_case("notepad"))).unwrap());
        eprintln!("da primeira letra às sugestões, lendo os programas: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        let mut v = Vec::new();
        for n in 0..40 {
            let t = Instant::now();
            escrever(if n % 2 == 0 { "e" } else { "\u{8}" });
            let vez = com(|p| p.vez).unwrap();
            com(|p| p.linhas.clear());
            bombear_ate("as sugestões", || com(|p| !p.linhas.is_empty() && p.vez == vez).unwrap());
            v.push(t.elapsed().as_secs_f64() * 1e3);
        }
        medida("de uma letra às sugestões dela", v);
        entrada(Kind::Move(Direction::Down));
        assert!(campo() != "not" && com(|p| p.foco) == Some(Some(0)));
        tirar("executar-sugestoes.bmp");
        entrada(Kind::Move(Direction::Up));
        assert_eq!(campo(), "not", "acima da primeira volta o que se escreveu");

        // Um texto comprido: o cursor fica à vista nas duas pontas.
        com(|p| p.campo.tudo());
        escrever(&"c:\\uma pasta 😀 comprida\\".repeat(12));
        assert!(campo().contains('😀') && com(|p| p.inicio > 0).unwrap());
        tirar("executar-comprido.bmp");
        tecla(VK_HOME);
        assert_eq!(com(|p| p.inicio), Some(0));
        // O clique põe o cursor na letra.
        let r = com(|p| p.s.na_janela(p.letras())).unwrap();
        let em = |x: f32| LPARAM(x as isize | (r.cy() as isize) << 16);
        SendMessageW(h, WM_LBUTTONDOWN, WPARAM(1), em(r.x + r.w / 2.));
        let meio = com(|p| p.campo.cursor()).unwrap();
        assert!(meio > 10);
        SendMessageW(h, WM_MOUSEMOVE, WPARAM(1), em(r.x));
        assert_eq!(com(|p| p.campo.escolha()), Some((0, meio)));
        SendMessageW(h, WM_LBUTTONUP, WPARAM(0), em(r.x));

        // O que não existe fica no campo, com o recado.
        com(|p| p.campo.tudo());
        escrever("isto-não-existe");
        tecla(VK_RETURN);
        bombear_ate("o recado", || com(|p| p.recado.contains("não achou")).unwrap());
        assert!(aberto() && campo() == "isto-não-existe" && !com(|p| p.abrindo).unwrap());
        tirar("executar-nao-achou.bmp");
        // O que existe chega até abrir, que aqui é barrado.
        com(|p| p.campo.tudo());
        escrever("cmd /k ver");
        tecla(VK_RETURN);
        bombear_ate("a resposta de abrir", || com(|p| p.recado.contains("não conseguiu")).unwrap());
        eprintln!("aberto e parado: {:.3} ms de processador por segundo", parado(3000));
        tecla(VK_ESCAPE);
        assert!(!aberto());
        bombear(600);
        assert!(PAINEL.with(|p| p.borrow().is_none()));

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
        }
        medida("do pedido ao campo na tela", v);
        bombear(3000);
        eprintln!("memória, fechado: a primeira vez {:+.1} MB, mais 25 vezes {:+.1} MB", antes - zero, memoria() - antes);

        // Uma pasta, com a barra à vista: os arquivos do Matrix, já nela.
        use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTOPRIMARY};
        crate::barra_console::atualizar(MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY), true, false);
        bombear(500);
        for pasta in [r"C:\Windows", r"C:\Windows\Fonts"] {
            abrir();
            let h = com(|p| p.s.hwnd).unwrap();
            pasta.encode_utf16().for_each(|c| { SendMessageW(h, WM_CHAR, WPARAM(c as usize), LPARAM(0)); });
            SendMessageW(h, WM_KEYDOWN, WPARAM(VK_RETURN.0 as usize), LPARAM(0));
            bombear_ate("a pasta abrir", || !aberto() && crate::arquivos::pasta_aberta().is_some_and(|p| p == std::path::Path::new(pasta)));
            bombear(400);
        }
        crate::arquivos::destruir();
        crate::barra_console::destruir();
    }
}

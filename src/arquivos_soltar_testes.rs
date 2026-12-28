//! OS TESTES DO ARRASTO E DOS OUTROS PROGRAMAS, na janela de verdade. Só na área de trabalho separada: lá não há
//! mouse, e quem anda são as mensagens dele. Os que falam com o ajudante querem MATRIX_EXE.
use super::testes::*;
use super::*;

/// Uma pasta de teste com o que se arrasta, apagada no fim.
struct Pasta(PathBuf);
impl Pasta {
    fn nova(nome: &str) -> Pasta {
        let p = std::env::temp_dir().join(format!("matrix-soltar-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        for d in ["Destino", "Outra", r"Destino\Dentro"] {
            std::fs::create_dir_all(p.join(d)).unwrap();
        }
        for n in ["a.txt", "b.txt", "c.txt", "d.txt"] {
            std::fs::write(p.join(n), n).unwrap();
        }
        Pasta(p)
    }
    fn tem(&self, n: &str) -> bool {
        self.0.join(n).exists()
    }
}
impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// O meio de `o`, nos pontos da janela.
fn meio(o: Onde) -> (f32, f32) {
    em_dia();
    com(|j| {
        let r = j.painel.cena.as_ref().unwrap().lugar(o).unwrap_or_else(|| panic!("{o:?} não se vê"));
        (r.cx() + j.medidas.canto.0, r.cy() + j.medidas.canto.1)
    })
    .unwrap()
}
fn mouse(m: u32, p: (f32, f32)) {
    let h = com(|j| j.hwnd).unwrap();
    let apertado = (m != WM_LBUTTONUP) as usize;
    unsafe { SendMessageW(h, m, WPARAM(apertado), LPARAM((p.0 as i32 as u16 as isize) | (p.1 as i32 as u16 as isize) << 16)) };
}
fn item(n: &str) -> Onde {
    Onde::Item(com(|j| j.achar(std::ffi::OsStr::new(n))).unwrap().unwrap_or_else(|| panic!("{n} na lista")))
}
fn pegar(n: &str) {
    let p = meio(item(n));
    mouse(WM_LBUTTONDOWN, p);
    mouse(WM_MOUSEMOVE, (p.0 + 20., p.1));
}
fn faz() -> String {
    com(|j| j.dito_do_arrasto().map(|d| d.1)).unwrap().unwrap_or_default()
}
fn segurar(k: VIRTUAL_KEY, sim: bool) {
    unsafe {
        let mut t = [0u8; 256];
        GetKeyboardState(&mut t).unwrap();
        t[k.0 as usize] = if sim { 0x80 } else { 0 };
        SetKeyboardState(&t).unwrap();
        let h = com(|j| j.hwnd).unwrap();
        SendMessageW(h, if sim { WM_KEYDOWN } else { WM_KEYUP }, WPARAM(k.0 as usize), LPARAM(0));
    }
}

#[test]
#[ignore = "só na área de trabalho separada"]
fn arrastar_dentro_da_janela() {
    separada();
    let p = Pasta::nova("dentro");
    abrir_em(&p.0, ancora(1920, 1080, 60), None, false);
    ate(pronta);
    com(|j| j.lugares = vec![Lugar { nome: "Outra".into(), caminho: p.0.join("Outra"), grupo: Grupo::Seus, sinal: "", espaco: None }]);
    com(Janela::repintar);

    // Tremer o botão não é arrastar.
    let a = meio(item("a.txt"));
    mouse(WM_LBUTTONDOWN, a);
    mouse(WM_MOUSEMOVE, (a.0 + 2., a.1 + 1.));
    assert!(com(|j| j.arrasto.is_none()).unwrap());
    mouse(WM_LBUTTONUP, a);
    assert_eq!(foco(), Some(item("a.txt")));

    // Para uma pasta da lista: move.
    let i = Instant::now();
    pegar("b.txt");
    println!("começar o arrasto: {:.2} ms", ms(i.elapsed()));
    assert!(faz().contains("Leve até"), "a própria pasta não é destino: {}", faz());
    mouse(WM_MOUSEMOVE, meio(item("Destino")));
    assert_eq!(faz(), "Mover para Destino");
    segurar(VK_CONTROL, true);
    assert_eq!(faz(), "Copiar para Destino");
    segurar(VK_CONTROL, false);
    assert_eq!(faz(), "Mover para Destino");
    mouse(WM_LBUTTONUP, meio(item("Destino")));
    ate(|j| j.achar(std::ffi::OsStr::new("b.txt")).is_none());
    assert!(p.tem(r"Destino\b.txt") && !p.tem("b.txt") && aberto());

    // Vários de uma vez, para um lugar da coluna, com Ctrl.
    com(|j| {
        let (a, c) = (j.achar(std::ffi::OsStr::new("a.txt")).unwrap(), j.achar(std::ffi::OsStr::new("c.txt")).unwrap());
        j.alternar_escolha(a);
        j.alternar_escolha(c);
        j.repintar();
    });
    segurar(VK_CONTROL, true);
    pegar("c.txt");
    mouse(WM_MOUSEMOVE, meio(Onde::Lugar(0)));
    assert_eq!((faz().as_str(), com(|j| j.arrasto.as_ref().unwrap().itens.len()).unwrap()), ("Copiar para Outra", 2));
    mouse(WM_LBUTTONUP, meio(Onde::Lugar(0)));
    segurar(VK_CONTROL, false);
    let t = Instant::now();
    while !(p.tem(r"Outra\a.txt") && p.tem(r"Outra\c.txt")) && t.elapsed() < Duration::from_secs(10) {
        bombear(20);
    }
    assert!(p.tem(r"Outra\a.txt") && p.tem(r"Outra\c.txt") && p.tem("a.txt") && p.tem("c.txt"));

    // Esc desiste, e soltar depois não faz nada.
    bombear(300);
    pegar("d.txt");
    mouse(WM_MOUSEMOVE, meio(item("Destino")));
    apertar(VK_ESCAPE);
    mouse(WM_LBUTTONUP, meio(item("Destino")));
    bombear(300);
    assert!(p.tem("d.txt") && !p.tem(r"Destino\d.txt") && aberto());

    // Uma pasta não entra nela mesma, nem numa de dentro dela.
    pegar("Destino");
    assert!(faz().contains("Leve até"));
    // Parado em cima de outra, ela abre; e solta-se no vazio dela.
    mouse(WM_MOUSEMOVE, meio(item("Outra")));
    assert_eq!(faz(), "Mover para Outra");
    ate(|j| j.aqui().ends_with("Outra") && pronta(j));
    assert!(com(|j| j.arrasto.is_some()).unwrap());
    let l = com(|j| (j.medidas.lista.x + j.medidas.canto.0 + 50., j.medidas.lista.bottom() + j.medidas.canto.1 - 60.)).unwrap();
    mouse(WM_MOUSEMOVE, l);
    assert_eq!(faz(), "Mover para Outra", "o vazio da lista é a pasta aberta");
    mouse(WM_LBUTTONUP, l);
    ate(|j| j.achar(std::ffi::OsStr::new("Destino")).is_some());
    assert!(p.tem(r"Outra\Destino\Dentro") && !p.tem("Destino"));

    // Para outra aba.
    clicar(Onde::NovaAba);
    ate(pronta);
    com(|j| {
        j.ir(p.0.clone(), false);
        j.repintar();
    });
    ate(pronta);
    pegar("d.txt");
    mouse(WM_MOUSEMOVE, meio(Onde::Aba(0)));
    assert_eq!(faz(), "Mover para Outra");
    mouse(WM_LBUTTONUP, meio(Onde::Aba(0)));
    ate(|j| j.achar(std::ffi::OsStr::new("d.txt")).is_none());
    assert!(p.tem(r"Outra\d.txt"));

    // Outro programa toma o mouse: o arrasto acaba sem fazer nada.
    pegar("a.txt");
    mouse(WM_CAPTURECHANGED, (0., 0.));
    assert!(com(|j| j.arrasto.is_none()).unwrap() && p.tem("a.txt"));
    fechar();
    bombear(400);
}

#[test]
#[ignore = "mede, na área de trabalho separada"]
fn medir_o_arrasto() {
    separada();
    let p = raiz();
    for n in ["100", "100000"] {
        abrir_em(&p.join(n), ancora(1920, 1080, 60), None, false);
        ate(pronta);
        bombear(300);
        let mut medir = |nome: &str, todos: bool| {
            let (mut comecos, mut passos) = (Vec::new(), Vec::new());
            for _ in 0..15 {
                if todos {
                    com(|j| j.escolhidos = j.a.vistos.iter().copied().collect());
                }
                let a = meio(Onde::Item(3));
                mouse(WM_LBUTTONDOWN, a);
                let t = Instant::now();
                mouse(WM_MOUSEMOVE, (a.0 + 20., a.1));
                comecos.push(ms(t.elapsed()));
                assert!(com(|j| j.arrasto.is_some()).unwrap());
                for i in 0..40 {
                    let t = Instant::now();
                    mouse(WM_MOUSEMOVE, (a.0 + i as f32 * 5., a.1 + (i % 9) as f32 * 40.));
                    passos.push(ms(t.elapsed()));
                    passar();
                }
                apertar(VK_ESCAPE);
                mouse(WM_LBUTTONUP, a);
                com(Janela::largar_a_escolha);
                bombear(30);
            }
            resumo(&format!("{n}, {nome}: começar o arrasto (ms)"), comecos);
            resumo(&format!("{n}, {nome}: um passo dele (ms)"), passos);
        };
        medir("um arquivo", false);
        medir("todos", true);
    }
    encerrar();
}

/* ---------------- com o ajudante ---------------- */

/// O ajudante é um programa comum, e a área separada é de administrador: ela passa a ser de todos.
fn abrir_a_area() {
    use windows::Win32::Security::{Authorization::*, DACL_SECURITY_INFORMATION};
    use windows::Win32::System::{StationsAndDesktops::GetThreadDesktop, Threading::GetCurrentThreadId};
    assert!(std::env::var_os("MATRIX_EXE").is_some(), "MATRIX_EXE: o vitrine.exe");
    unsafe {
        let d = GetThreadDesktop(GetCurrentThreadId()).unwrap();
        assert!(SetSecurityInfo(HANDLE(d.0), SE_WINDOW_OBJECT, DACL_SECURITY_INFORMATION, None, None, None, None).is_ok());
    }
}
fn nomes_dos_botoes() -> Vec<String> {
    com(|j| j.botoes()).unwrap()
}
fn achar_botao(f: impl Fn(&str) -> bool) -> usize {
    let v = nomes_dos_botoes();
    v.iter().position(|s| f(s)).unwrap_or_else(|| panic!("{v:?}"))
}

/// "Mais opções" de verdade, com as extensões deste PC. Nenhuma é usada.
#[test]
#[ignore = "MATRIX_EXE, na área de trabalho separada"]
fn as_opcoes_dos_programas() {
    separada();
    abrir_a_area();
    let p = Pasta::nova("programas");
    abrir_em(&p.0, ancora(1920, 1080, 60), None, false);
    ate(pronta);
    let mut t = Vec::new();
    for volta in 0..8 {
        com(|j| {
            j.foco = j.achar(std::ffi::OsStr::new("a.txt")).map(Onde::Item);
            j.abrir_menu();
            j.repintar();
        });
        let b = achar_botao(|s| s == "Mais opções…");
        let i = Instant::now();
        com(|j| {
            j.responder_pergunta(b);
            j.repintar();
        });
        let na_tela = ms(i.elapsed());
        assert_eq!(nomes_dos_botoes(), ["Cancelar"], "enquanto se espera, dá para desistir");
        ate(|j| !matches!(&j.pergunta, Some(Questao::Programas(_, v)) if v.is_empty()));
        t.push(ms(i.elapsed()));
        if volta == 0 {
            println!("a janela ficou presa {na_tela:.2} ms; as opções: {:?}", nomes_dos_botoes());
        }
        if volta < 7 {
            com(|j| drop(j.voltar()));
            assert!(com(|j| j.pergunta.is_none() && j.programas.is_none()).unwrap());
        }
    }
    println!("a primeira vez: {:.0} ms", t[0]);
    resumo("abrir Mais opções (ms)", t);
    // Um menu de dentro, e a volta.
    let fora = nomes_dos_botoes();
    assert!(!fora.iter().any(|s| s == "Excluir" || s == "Delete"), "apagar é só pela nossa Lixeira: {fora:?}");
    let b = achar_botao(|s| s.ends_with('›'));
    com(|j| j.usar_programa(b));
    ate(|j| matches!(&j.pergunta, Some(Questao::Programas(_, v)) if v.len() == 2));
    println!("dentro de {}: {:?}", fora[b], nomes_dos_botoes());
    assert_eq!(nomes_dos_botoes()[0], "‹ Voltar");
    com(|j| assert!(!j.voltar()));
    assert_eq!(nomes_dos_botoes(), fora);
    com(|j| drop(j.voltar()));

    // A pasta aberta também tem as dela.
    com(|j| {
        j.foco = None;
        j.mais_opcoes();
    });
    ate(|j| !matches!(&j.pergunta, Some(Questao::Programas(_, v)) if v.is_empty()));
    println!("da pasta: {:?}", nomes_dos_botoes());

    // O ajudante cai: a janela diz, e segue.
    com(|j| drop(j.voltar()));
    com(|j| {
        j.foco = j.achar(std::ffi::OsStr::new("a.txt")).map(Onde::Item);
        j.mais_opcoes();
    });
    ate(|j| !matches!(&j.pergunta, Some(Questao::Programas(_, v)) if v.is_empty()));
    ajudante::derrubar_todos();
    ate(|j| j.pergunta.is_none());
    println!("caiu: {}", com(|j| j.recado.clone()).unwrap());
    assert!(aberto() && com(|j| j.recado.contains("caiu")).unwrap());
    fechar();
    bombear(400);
}

/// As Propriedades, de verdade: a janela do Windows aparece, e o ajudante acaba quando ela fecha.
#[test]
#[ignore = "MATRIX_EXE, na área de trabalho separada"]
fn as_propriedades_abrem_e_o_ajudante_acaba() {
    separada();
    abrir_a_area();
    let p = Pasta::nova("propriedades");
    for quantos in [1, 2] {
        abrir_em(&p.0, ancora(1920, 1080, 60), None, false);
        ate(pronta);
        com(|j| {
            j.foco = j.achar(std::ffi::OsStr::new("a.txt")).map(Onde::Item);
            if quantos == 2 {
                (0..2).for_each(|i| j.alternar_escolha(i));
            }
            j.opcao(Opcao::Propriedades);
        });
        let t = Instant::now();
        let h = loop {
            bombear(20);
            if let Some(h) = ajudante::janela_de_um() {
                break h;
            }
            assert!(t.elapsed() < Duration::from_secs(15), "a janela das propriedades");
        };
        println!("propriedades de {quantos}: {:.0} ms", ms(t.elapsed()));
        // Fechar a nossa não fecha a dela.
        fechar();
        bombear(1500);
        unsafe {
            assert!(IsWindow(h).as_bool() && ajudante::quantos_vivos() == 1);
            PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        }
        let t = Instant::now();
        while ajudante::quantos_vivos() > 0 && t.elapsed() < Duration::from_secs(10) {
            bombear(50);
        }
        assert_eq!(ajudante::quantos_vivos(), 0, "ninguém fica para trás");
    }
}

/// O arrasto do Windows inteiro, entre processos: outra thread faz o papel do outro programa, e o alvo é o do
/// ajudante. Aqui não há mouse: a janela é que se põe debaixo de onde o cursor está.
#[test]
#[ignore = "MATRIX_EXE, na área de trabalho separada"]
fn o_que_vem_de_outro_programa() {
    use windows::Win32::System::{Com::*, Ole::*, SystemServices::*, Threading::GetCurrentThreadId};
    #[implement(IDropSource)]
    struct Origem(Cell<u32>, bool);
    #[allow(non_snake_case)]
    impl IDropSource_Impl for Origem_Impl {
        fn QueryContinueDrag(&self, _: BOOL, _: MODIFIERKEYS_FLAGS) -> HRESULT {
            self.0.set(self.0.get() + 1);
            if self.0.get() < 25 { S_OK } else if self.1 { DRAGDROP_S_DROP } else { DRAGDROP_S_CANCEL }
        }
        fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }
    separada();
    abrir_a_area();
    let p = Pasta::nova("fora");
    let de = Pasta::nova("origem");
    abrir_em(&p.0, ancora(1920, 1080, 60), None, false);
    ate(pronta);
    let area = unsafe { windows::Win32::System::StationsAndDesktops::GetThreadDesktop(GetCurrentThreadId()) }.unwrap().0 as isize;
    let arrastar = |itens: Vec<PathBuf>, solta: bool, deixa: DROPEFFECT| {
        let (diz, soube) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || unsafe {
            windows::Win32::System::StationsAndDesktops::SetThreadDesktop(windows::Win32::System::StationsAndDesktops::HDESK(area as *mut _)).unwrap();
            OleInitialize(None).unwrap();
            let d: IDataObject = programas::da_casca(&itens).unwrap().BindToHandler(None, &windows::Win32::UI::Shell::BHID_DataObject).unwrap();
            let id = GetCurrentThreadId();
            diz.send(id).unwrap();
            let mut e = DROPEFFECT_NONE;
            let t = Instant::now();
            let r = DoDragDrop(&d, &IDropSource::from(Origem(Cell::new(0), solta)), deixa, &mut e);
            (r, e, t.elapsed())
        });
        let id = soube.recv().unwrap();
        // As mensagens do mouse que não há.
        let t0 = Instant::now();
        while !t.is_finished() && t0.elapsed() < Duration::from_secs(12) {
            unsafe {
                let mut g = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
                if GetGUIThreadInfo(id, &mut g).is_ok() && !g.hwndCapture.0.is_null() {
                    let _ = PostMessageW(g.hwndCapture, WM_MOUSEMOVE, WPARAM(1), LPARAM(0));
                }
            }
            bombear(8);
        }
        t.is_finished().then(|| t.join().unwrap())
    };
    let por_debaixo = |o: Onde| {
        let m = meio(o);
        let mut c = POINT::default();
        let r = unsafe { GetCursorPos(&mut c) };
        com(|j| {
            j.lugar.left = c.x - m.0 as i32;
            j.lugar.top = c.y - m.1 as i32;
            j.levador = None;
            j.chamar_levador();
            j.por_o_alvo();
        });
        println!("cursor {c:?} {r:?}");
        bombear(1200);
        let h = unsafe { WindowFromPoint(c) };
        assert!(ajudante::e_dele(h), "o alvo está debaixo do cursor: {h:?}");
    };
    // No mesmo disco move, e quem arrastou não é avisado de "movido": senão apagaria o original.
    por_debaixo(item("Destino"));
    std::fs::write(de.0.join("vem.txt"), "veio").unwrap();
    let r = arrastar(vec![de.0.join("vem.txt")], true, DROPEFFECT_COPY | DROPEFFECT_MOVE);
    println!("soltar: {r:?}");
    let (r, e, _) = r.expect("o arrasto acabou");
    assert_eq!((r, e), (DRAGDROP_S_DROP, DROPEFFECT_NONE));
    let t = Instant::now();
    while !p.tem(r"Destino\vem.txt") && t.elapsed() < Duration::from_secs(5) {
        bombear(20);
    }
    assert!(std::fs::read_to_string(p.0.join(r"Destino\vem.txt")).is_ok_and(|s| s == "veio") && !de.tem("vem.txt") && aberto());

    // Só copiar é permitido: copia, e quem arrastou só segue com a cópia pronta.
    por_debaixo(item("Outra"));
    let r = arrastar(vec![de.0.join("a.txt"), de.0.join("b.txt")], true, DROPEFFECT_COPY);
    println!("copiar: {r:?}");
    let (r, e, _) = r.expect("o arrasto acabou");
    assert_eq!((r, e), (DRAGDROP_S_DROP, DROPEFFECT_COPY));
    assert!(p.tem(r"Outra\a.txt") && p.tem(r"Outra\b.txt") && de.tem("a.txt") && de.tem("b.txt"), "a resposta só vai com a cópia pronta");

    // Desistir não faz nada, e a janela volta ao que era.
    por_debaixo(item("Outra"));
    let r = arrastar(vec![de.0.join("c.txt")], false, DROPEFFECT_COPY);
    assert_eq!(r.expect("o arrasto acabou").0, DRAGDROP_S_CANCEL);
    bombear(200);
    assert!(!p.tem(r"Outra\c.txt") && com(|j| j.arrasto.is_none()).unwrap() && aberto());
    fechar();
    bombear(400);
    let t = Instant::now();
    while ajudante::quantos_vivos() > 0 && t.elapsed() < Duration::from_secs(8) {
        bombear(50);
    }
    assert_eq!(ajudante::quantos_vivos(), 0, "ninguém fica para trás");
}

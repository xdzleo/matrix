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
    abrir_na_pasta(&p.0, ancora(1920, 1080, 60), None, false);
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
    // Sem mexer o mouse, soltar ali já vale para a pasta que abriu.
    bombear(200);
    assert_eq!(faz(), "Mover para Outra");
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
        abrir_na_pasta(&p.join(n), ancora(1920, 1080, 60), None, false);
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

/* ---------------- escolher para o Matrix ---------------- */

fn escolha_em(p: &Path, tipo: Tipo, tipos: &'static [&'static str], nome: &str) -> std::sync::mpsc::Receiver<Option<Vec<PathBuf>>> {
    let (diz, soube) = std::sync::mpsc::channel();
    abrir_na_pasta(p, ancora(1920, 1080, 60), None, false);
    com(|j| {
        j.escolha = Some((Escolha { titulo: "Escolha", tipo, tipos, nome: nome.into() }, diz));
        j.ler_pasta(None);
        if tipo == Tipo::Salvar {
            j.nome_para_salvar();
        }
        j.repintar();
    });
    ate(pronta);
    soube
}
fn botao() -> (String, bool) {
    em_dia();
    com(|j| j.painel.cena.as_ref().unwrap().confirmar.clone()).unwrap().unwrap()
}

#[test]
#[ignore = "só na área de trabalho separada"]
fn escolher_para_o_matrix() {
    use crate::input::{Direction, Kind};
    separada();
    let p = Pasta::nova("escolher");
    std::fs::write(p.0.join("som.MP3"), "x").unwrap();
    std::fs::write(p.0.join("programa.exe"), "x").unwrap();
    let nomes = || com(|j| (0..j.total()).map(|i| j.caminho_do(i).unwrap().file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>()).unwrap();

    // Um só, com filtro: dois cliques entregam, e nada roda.
    let r = escolha_em(&p.0, Tipo::Um, &["txt", "mp3"], "");
    assert_eq!(nomes(), ["Destino", "Outra", "a.txt", "b.txt", "c.txt", "d.txt", "som.MP3"], "só o que serve, e as pastas");
    assert!(!botao().1);
    clicar(item("Destino"));
    assert!(!botao().1, "uma pasta não é um arquivo");
    clicar(item("som.MP3"));
    assert_eq!(botao(), ("Escolher".into(), true));
    // As teclas que mexem em arquivo não valem aqui.
    apertar(VK_DELETE);
    apertar(VK_F2);
    assert!(com(|j| j.pergunta.is_none() && j.edita.is_none()).unwrap());
    clicar(item("som.MP3"));
    assert_eq!(r.try_recv(), Ok(Some(vec![p.0.join("som.MP3")])));
    assert!(!aberto() && crate::barra_console::cliques().is_empty());
    bombear(400);

    // Vários, pelo controle: marca dois e confirma lá embaixo.
    let r = escolha_em(&p.0, Tipo::Varios, &["txt"], "");
    com(|j| j.foco = Some(Onde::Item(2)));
    entrada(Kind::Menu);
    let b = achar_botao(|s| s == "Escolher vários");
    com(|j| drop(j.responder_pergunta(b)));
    entrada(Kind::Move(Direction::Down));
    entrada(Kind::Accept);
    assert_eq!(botao(), ("Escolher 2".into(), true));
    (0..5).for_each(|_| drop(entrada(Kind::Move(Direction::Down))));
    assert_eq!(foco(), Some(Onde::Confirmar));
    entrada(Kind::Accept);
    assert_eq!(r.try_recv(), Ok(Some(vec![p.0.join("a.txt"), p.0.join("b.txt")])));
    bombear(400);

    // Uma pasta, com o controle: o botão é o da pasta aberta, e o menu, o da que está em foco.
    let r = escolha_em(&p.0, Tipo::Pasta, &[], "");
    assert_eq!(nomes(), ["Destino", "Outra"]);
    com(|j| j.foco = Some(Onde::Item(1)));
    assert!(botao().0.starts_with("Usar matrix-soltar-escolher"), "{}", botao().0);
    entrada(Kind::Menu);
    let b = achar_botao(|s| s == "Usar o escolhido");
    com(|j| j.foco = Some(Onde::Botao(b)));
    entrada(Kind::Accept);
    assert_eq!(r.try_recv(), Ok(Some(vec![p.0.join("Outra")])));
    bombear(400);

    // Com o mouse: a apontada.
    let r = escolha_em(&p.0, Tipo::Pasta, &[], "");
    clicar(item("Destino"));
    assert_eq!(botao().0, "Usar Destino");
    clicar(Onde::Confirmar);
    assert_eq!(r.try_recv(), Ok(Some(vec![p.0.join("Destino")])));
    bombear(400);

    // Salvar: a extensão se completa, e o que já existe se pergunta.
    let r = escolha_em(&p.0, Tipo::Salvar, &["txt"], "a");
    apertar(VK_RETURN);
    assert!(com(|j| matches!(&j.pergunta, Some(Questao::Trocar(q)) if q.ends_with("a.txt")) && j.foco == Some(Onde::Botao(1))).unwrap());
    apertar(VK_RETURN);
    assert!(aberto() && com(|j| j.edita.is_some()).unwrap(), "de volta ao nome");
    (0..20).for_each(|_| escrever("\u{8}"));
    escrever("novo?");
    clicar(Onde::Confirmar);
    assert!(aberto() && com(|j| !j.recado.is_empty()).unwrap(), "esse nome não serve");
    escrever("\u{8}");
    clicar(Onde::Confirmar);
    assert_eq!(r.try_recv(), Ok(Some(vec![p.0.join("novo.txt")])));
    assert!(!p.tem("novo.txt"), "quem salva é o Matrix");
    bombear(400);

    // Desistir larga quem espera, e as abas da pessoa ficam como estavam.
    let r = escolha_em(&p.0, Tipo::Um, &[], "");
    clicar(Onde::Desistir);
    bombear(500);
    assert_eq!(r.recv_timeout(Duration::from_secs(1)), Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
    assert!(MEMORIA.with(|m| m.borrow().abas.is_empty()));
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
    abrir_na_pasta(&p.0, ancora(1920, 1080, 60), None, false);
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
        abrir_na_pasta(&p.0, ancora(1920, 1080, 60), None, false);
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

/// O Windows pergunta do que já existe: a janela fica, o rodapé conta, e dá para parar.
#[test]
#[ignore = "MATRIX_EXE, na área de trabalho separada"]
fn a_pergunta_do_windows_nao_fecha_a_janela() {
    separada();
    abrir_a_area();
    let p = Pasta::nova("pergunta");
    std::fs::write(p.0.join(r"Destino\a.txt"), "o de lá").unwrap();
    abrir_na_pasta(&p.0, ancora(1920, 1080, 60), None, false);
    ate(pronta);
    com(|j| j.fazer_em(p.0.join("Destino"), Fazer::Copiar, vec![p.0.join("a.txt"), p.0.join("b.txt")], String::new(), None, None));
    let t = Instant::now();
    let h = loop {
        bombear(20);
        if let Some(h) = ajudante::janela_de_um() {
            break h;
        }
        assert!(t.elapsed() < Duration::from_secs(15), "a pergunta do Windows");
    };
    println!("a pergunta apareceu em {:.0} ms", ms(t.elapsed()));
    conferir_a_frente();
    bombear(300);
    assert!(aberto() && com(|j| j.rodape()).unwrap().starts_with("Copiando"), "{}", com(|j| j.rodape()).unwrap());
    // Aqui ninguém pode ter a frente, e a janela não a teria de volta: chega de perguntar por ela.
    unsafe {
        let _ = KillTimer(com(|j| j.hwnd).unwrap(), RELOGIO_DA_FRENTE);
    }
    unsafe { PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap() };
    ate(|_| obras().is_empty());
    bombear(100);
    println!("fechada a pergunta: {}", com(|j| j.rodape()).unwrap());
    assert_eq!(std::fs::read_to_string(p.0.join(r"Destino\a.txt")).unwrap(), "o de lá", "sem resposta, nada se troca");
    assert!(p.tem("a.txt") && p.tem("b.txt") && aberto());

    // Uma cópia grande: o andamento anda, e "Parar" para.
    std::fs::write(p.0.join("grande.bin"), vec![1u8; 700 << 20]).unwrap();
    com(|j| j.fazer_em(p.0.join("Outra"), Fazer::Copiar, vec![p.0.join("grande.bin")], String::new(), None, None));
    ate(|j| j.andamento().is_some_and(|a| a > 0.02));
    println!("no meio: {}", com(|j| j.rodape()).unwrap());
    com(|j| j.abrir_menu());
    let b = achar_botao(|s| s == "Parar o que está sendo feito");
    com(|j| drop(j.responder_pergunta(b)));
    ate(|_| obras().is_empty());
    bombear(100);
    println!("parada: {}", com(|j| j.rodape()).unwrap());
    // Ou nem ficou, ou já tinha acabado: um pedaço com cara de arquivo inteiro, nunca.
    let ficou = std::fs::read(p.0.join(r"Outra\grande.bin")).ok();
    println!("o grande no destino: {:?}", ficou.as_ref().map(|b| (b.len() >> 20, b.iter().all(|b| *b == 1))));
    assert!(p.tem("grande.bin") && ficou.is_none_or(|b| b.len() == 700 << 20 && b.iter().all(|b| *b == 1)));

    // Muitos: os que faltavam não vão, e os que foram estão inteiros.
    let muitos: Vec<PathBuf> = (0..400).map(|i| p.0.join(format!("m{i}.bin"))).collect();
    muitos.iter().for_each(|m| std::fs::write(m, vec![2u8; 2 << 20]).unwrap());
    com(|j| j.fazer_em(p.0.join(r"Destino\Dentro"), Fazer::Copiar, muitos.clone(), String::new(), None, None));
    ate(|j| j.andamento().is_some_and(|a| a > 0.05));
    obras().iter().for_each(|o| o.3.parar());
    ate(|_| obras().is_empty());
    let foram: Vec<Vec<u8>> = muitos.iter().filter_map(|m| std::fs::read(p.0.join(r"Destino\Dentro").join(m.file_name().unwrap())).ok()).collect();
    println!("parado no meio de 400: {} foram", foram.len());
    assert!(foram.len() < 400 && foram.iter().all(|b| b.len() == 2 << 20 && b.iter().all(|b| *b == 2)));
    assert!(muitos.iter().all(|m| m.exists()));
    fechar();
    bombear(400);
}

/// Daqui para fora: o ajudante leva, com o botão do mouse passado ao puxador. Aqui não há mouse, e o arrasto do
/// Windows acaba logo; o que se prova é a conversa inteira, e que ninguém fica preso.
#[test]
#[ignore = "MATRIX_EXE, na área de trabalho separada"]
fn o_que_sai_daqui() {
    separada();
    abrir_a_area();
    let p = Pasta::nova("sai");
    let itens = [p.0.join("a.txt"), p.0.join("b.txt")];
    let (diz, soube) = std::sync::mpsc::channel();
    let i = Instant::now();
    let d = Distante::novo("arrasto", move |r| drop(diz.send(r)));
    // `mexe`: o puxador, que recebe as mensagens do mouse que não há, com o botão apertado e depois solto.
    let alvo = p.0.join("Destino");
    let espera = |o_que: &str, mexe: Option<HWND>| {
        let t = Instant::now();
        let mut n = 0;
        loop {
            assert!(t.elapsed() < Duration::from_secs(10), "faltou {o_que}");
            if let Some(h) = mexe {
                unsafe {
                    let id = GetWindowThreadProcessId(h, None);
                    let mut g = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
                    if GetGUIThreadInfo(id, &mut g).is_ok() && !g.hwndCapture.0.is_null() {
                        n += 1;
                        let _ = PostMessageW(g.hwndCapture, WM_MOUSEMOVE, WPARAM((n < 40) as usize), LPARAM(n));
                    }
                }
            }
            let Ok(r) = soube.recv_timeout(Duration::from_millis(10)) else { continue };
            let r: ajudante::Recado = r.expect("o ajudante caiu");
            println!("{:.0} ms: {:?}", ms(i.elapsed()), r.iter().take(4).collect::<Vec<_>>());
            if r[0] == "sobre" {
                d.dizer(crate::recado!["pode", r[1].clone(), "1", alvo.clone()]);
            }
            if r[0] == "soltou" {
                assert_eq!(ajudante::caminhos(&r, 2), itens);
            }
            if r[0] == o_que {
                break r;
            }
        }
    };
    d.dizer(crate::recado!["alvo", "0", "0", "400", "400"]);
    d.dizer(crate::recado!["levar"].into_iter().chain(itens.iter().map(|i| i.clone().into())).collect());
    let puxador = HWND(ajudante::dito(&espera("pegue", None), 1).parse::<isize>().unwrap() as *mut _);
    assert!(ajudante::e_dele(puxador));
    unsafe { PostMessageW(puxador, WM_LBUTTONDOWN, WPARAM(1), LPARAM(0)).unwrap() };
    espera("levado", Some(puxador));
    // O botão nunca chega: ele desiste sozinho. E o que não existe não se leva.
    d.dizer(crate::recado!["levar"].into_iter().chain(itens.iter().map(|i| i.clone().into())).collect());
    espera("pegue", None);
    espera("levado", None);
    d.dizer(crate::recado!["levar", p.0.join("nao ha.txt")]);
    espera("levado", None);
    drop(d);

    // Pela janela, com a pessoa já sem o botão apertado: o arrasto se larga, e nada muda.
    abrir_na_pasta(&p.0, ancora(1920, 1080, 60), None, false);
    ate(pronta);
    pegar("a.txt");
    com(Janela::passar_para_o_windows);
    ate(|j| j.arrasto.is_none());
    assert!(aberto() && p.tem("a.txt") && p.tem("b.txt"));
    fechar();
    let t = Instant::now();
    while ajudante::quantos_vivos() > 0 && t.elapsed() < Duration::from_secs(10) {
        bombear(50);
    }
    assert_eq!(ajudante::quantos_vivos(), 0, "ninguém fica para trás");
}

/// O arrasto do Windows inteiro, entre processos: outra thread faz o papel do outro programa, e o alvo é o do
/// ajudante. Aqui não há mouse: a janela é que se põe debaixo de onde o cursor está.
#[test]
#[ignore = "MATRIX_EXE, na área de trabalho separada"]
fn o_que_vem_de_outro_programa() {
    use windows::Win32::System::{Com::*, Ole::*, SystemServices::*, Threading::GetCurrentThreadId};
    #[implement(IDropSource)]
    struct Origem(Cell<u32>, bool, u32);
    #[allow(non_snake_case)]
    impl IDropSource_Impl for Origem_Impl {
        fn QueryContinueDrag(&self, _: BOOL, _: MODIFIERKEYS_FLAGS) -> HRESULT {
            self.0.set(self.0.get() + 1);
            if self.0.get() < self.2 { S_OK } else if self.1 { DRAGDROP_S_DROP } else { DRAGDROP_S_CANCEL }
        }
        fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }
    separada();
    abrir_a_area();
    let p = Pasta::nova("fora");
    let de = Pasta::nova("origem");
    abrir_na_pasta(&p.0, ancora(1920, 1080, 60), None, false);
    ate(pronta);
    let area = unsafe { windows::Win32::System::StationsAndDesktops::GetThreadDesktop(GetCurrentThreadId()) }.unwrap().0 as isize;
    let arrastar_por = |itens: Vec<PathBuf>, solta: bool, deixa: DROPEFFECT, passos: u32| {
        let (diz, soube) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || unsafe {
            windows::Win32::System::StationsAndDesktops::SetThreadDesktop(windows::Win32::System::StationsAndDesktops::HDESK(area as *mut _)).unwrap();
            OleInitialize(None).unwrap();
            let d: IDataObject = programas::da_casca(&itens).unwrap().BindToHandler(None, &windows::Win32::UI::Shell::BHID_DataObject).unwrap();
            let id = GetCurrentThreadId();
            diz.send(id).unwrap();
            let mut e = DROPEFFECT_NONE;
            let t = Instant::now();
            let r = DoDragDrop(&d, &IDropSource::from(Origem(Cell::new(0), solta, passos)), deixa, &mut e);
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
    let arrastar = |itens, solta, deixa| arrastar_por(itens, solta, deixa, 25);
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

    // Parado em cima de uma pasta ela abre, e soltar sem mexer o mouse cai dentro dela.
    por_debaixo(item("Outra"));
    let r = arrastar_por(vec![de.0.join("d.txt")], true, DROPEFFECT_COPY, 250);
    println!("com a pasta abrindo: {r:?}");
    assert!(com(|j| j.aqui().ends_with("Outra")).unwrap());
    assert_eq!(r.map(|r| (r.0, r.1)), Some((DRAGDROP_S_DROP, DROPEFFECT_COPY)));
    assert!(p.tem(r"Outra\d.txt") && de.tem("d.txt"));
    fechar();
    bombear(400);
    let t = Instant::now();
    while ajudante::quantos_vivos() > 0 && t.elapsed() < Duration::from_secs(8) {
        bombear(50);
    }
    assert_eq!(ajudante::quantos_vivos(), 0, "ninguém fica para trás");
}

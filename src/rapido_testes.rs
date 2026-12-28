//! Nada aqui muda o som, a rede, o Bluetooth, o brilho nem a energia deste PC: os pedidos vão a um PC de mentira,
//! que os anota. O painel só abre na área separada.
use super::*;
use crate::brilho::Telas;
use crate::painel_prova::{bombear, bombear_ate, foto, gasto, medida, memoria, por_thread, threads};
use crate::rapido_pc::{Dente, Feito, SemFio, Som};
use crate::system_network::Radio;
use std::sync::Arc;

type Diario = Arc<Mutex<Vec<String>>>;

/// Um PC com tudo: três programas, quatro redes, cinco aparelhos e duas telas.
#[derive(Clone)]
struct Mentira {
    diario: Diario,
    dados: Arc<Mutex<Dados>>,
}
struct Dados {
    saidas: Vec<Output>,
    programas: Vec<Programa>,
    rede: Rede,
    bluetooth: bluetooth::Estado,
    telas: Vec<Tela>,
}

fn rede(nome: &str, signal: u32, profile: &str, connected: bool) -> Network {
    Network { interface: GUID::zeroed(), ssid: nome.as_bytes().to_vec(), name: nome.into(), profile: profile.into(), signal, connected, auth: 7, cipher: 4, connectable: true }
}
fn aparelho(id: &str, nome: &str, tipo: Tipo, conectado: bool, economico: bool, com_som: bool) -> Aparelho {
    Aparelho { id: id.into(), nome: nome.into(), tipo, conectado, economico, com_som }
}
fn saida(id: &str, name: &str, em_uso: bool) -> Output {
    Output { id: id.into(), name: name.into(), console: em_uso, media: em_uso }
}

impl Mentira {
    fn novo() -> Mentira {
        let programa = |exe: &str, nome: &str, volume, mudo, tocando| Programa { exe: exe.into(), nome: nome.into(), volume, mudo, tocando };
        Mentira {
            diario: Diario::default(),
            dados: Arc::new(Mutex::new(Dados {
                saidas: vec![saida("tv", "TV da sala (HDMI)", true), saida("fone", "Fone sem fio", false)],
                programas: vec![programa("musica.exe", "Música", 80, false, true), programa("voz.exe", "Conversa", 55, true, false), programa("nav.exe", "Navegador", 100, false, false)],
                rede: Rede { radio: Radio { tem: true, ligado: true, travado: false }, redes: vec![rede("Casa", 92, "Casa", true), rede("Visitas", 70, "", false), rede("Antiga", 45, "Antiga", false), Network { auth: 6, ..rede("Empresa", 20, "", false) }], erro: String::new() },
                bluetooth: bluetooth::Estado { ligado: Some(true), aparelhos: vec![aparelho("a1", "Fone", Tipo::Som, true, false, true), aparelho("a2", "Controle", Tipo::Controle, true, true, false), aparelho("a3", "Caixa da sala", Tipo::Som, false, false, true), aparelho("a4", "Teclado", Tipo::Teclado, false, false, false)] },
                telas: vec![Tela { id: "tv".into(), nome: "TV da sala".into(), brilho: 60 }, Tela { id: "mesa".into(), nome: "Monitor da mesa".into(), brilho: 35 }],
            })),
        }
    }
    fn pc(&self) -> Pc {
        Pc { som: Box::new(self.clone()), rede: Box::new(self.clone()), bluetooth: Box::new(self.clone()), telas: Box::new(self.clone()), ensaio: true }
    }
    fn anotar(&self, s: String) {
        self.diario.lock().unwrap().push(s);
    }
    fn dados<T>(&self, f: impl FnOnce(&mut Dados) -> T) -> T {
        f(&mut self.dados.lock().unwrap())
    }
    /// Um estado com tudo já lido.
    fn estado(&self) -> Estado {
        self.dados(|d| Estado {
            volume: Some(Snapshot { device: "TV".into(), percent: 42, available: true, ..Default::default() }),
            saidas: d.saidas.clone(),
            programas: Some(d.programas.clone()),
            rede: Some(d.rede.clone()),
            bluetooth: Some(d.bluetooth.clone()),
            telas: Some(d.telas.clone()),
            ..Default::default()
        })
    }
}

impl Som for Mentira {
    fn saidas(&mut self) -> Vec<Output> {
        self.dados(|d| d.saidas.clone())
    }
    fn escolher(&mut self, id: &str) -> Feito<String> {
        self.anotar(format!("saida {id}"));
        self.dados(|d| d.saidas.iter_mut().for_each(|s| (s.console, s.media) = (s.id == id, s.id == id)));
        Ok("Som em outra saída".into())
    }
    fn programas(&mut self) -> Vec<Programa> {
        self.dados(|d| d.programas.clone())
    }
    fn mudar(&mut self, exe: &str, volume: Option<u8>, mudo: Option<bool>) -> Feito {
        self.anotar(format!("{exe} {volume:?} {mudo:?}"));
        self.dados(|d| {
            let p = d.programas.iter_mut().find(|p| p.exe == exe).ok_or("saiu")?;
            (p.volume, p.mudo) = (volume.unwrap_or(p.volume), mudo.unwrap_or(p.mudo));
            Ok(())
        })
    }
}
impl SemFio for Mentira {
    fn ler(&mut self, _: bool) -> Rede {
        self.dados(|d| if d.rede.radio.ligado { d.rede.clone() } else { Rede { radio: d.rede.radio, ..Default::default() } })
    }
    fn ligar(&mut self, quer: bool) -> Feito {
        self.anotar(format!("wifi {quer}"));
        self.dados(|d| d.rede.radio.ligado = quer);
        Ok(())
    }
    fn conectar(&mut self, r: &Network, senha: &str) -> Feito {
        self.anotar(format!("entrar {} {senha:?}", r.name));
        self.dados(|d| d.rede.redes.iter_mut().for_each(|n| n.connected = n.ssid == r.ssid));
        Ok(())
    }
    fn desconectar(&mut self, r: &Network) -> Feito {
        self.anotar(format!("sair {}", r.name));
        self.dados(|d| d.rede.redes.iter_mut().for_each(|n| n.connected = false));
        Ok(())
    }
}
impl Dente for Mentira {
    fn ler(&mut self) -> bluetooth::Estado {
        self.dados(|d| if d.bluetooth.ligado == Some(true) { d.bluetooth.clone() } else { bluetooth::Estado { ligado: d.bluetooth.ligado, ..Default::default() } })
    }
    fn ligar(&mut self, quer: bool) -> Feito {
        self.anotar(format!("bluetooth {quer}"));
        self.dados(|d| d.bluetooth.ligado = Some(quer));
        Ok(())
    }
    fn conectar(&mut self, a: &Aparelho, quer: bool) -> Feito {
        self.anotar(format!("aparelho {} {quer}", a.id));
        self.dados(|d| d.bluetooth.aparelhos.iter_mut().filter(|x| x.id == a.id).for_each(|x| x.conectado = quer));
        Ok(())
    }
}
impl Telas for Mentira {
    fn ler(&mut self) -> Vec<Tela> {
        self.dados(|d| d.telas.clone())
    }
    fn mudar(&mut self, id: &str, brilho: u8) -> Feito {
        self.anotar(format!("brilho {id} {brilho}"));
        self.dados(|d| d.telas.iter_mut().filter(|t| t.id == id).for_each(|t| t.brilho = brilho));
        Ok(())
    }
}

/* ---------------- sem janela ---------------- */

fn quem(v: &[Peca]) -> Vec<Que> {
    v.iter().filter_map(|p| p.que.clone()).collect()
}
fn linha(v: &[Peca], q: Que) -> (String, String, Option<bool>) {
    match &v.iter().find(|p| p.que == Some(q.clone())).unwrap_or_else(|| panic!("{q:?} não está")).cara {
        Cara::Linha { nome, detalhe, chave, .. } => (nome.clone(), detalhe.clone(), *chave),
        c => panic!("{c:?}"),
    }
}

#[test]
fn cada_pagina_mostra_o_que_ha() {
    let mut e = Mentira::novo().estado();
    let v = e.pecas();
    assert_eq!(quem(&v), [Que::Volume, Que::Abrir(Pagina::Som), Que::Brilho("tv".into()), Que::Brilho("mesa".into()), Que::Abrir(Pagina::Rede), Que::Abrir(Pagina::Bluetooth), Que::Energia(0), Que::Energia(1), Que::Energia(2), Que::Energia(3)]);
    assert_eq!(linha(&v, Que::Abrir(Pagina::Rede)), ("Wi-Fi".into(), "Casa".into(), Some(true)));
    assert_eq!(linha(&v, Que::Abrir(Pagina::Bluetooth)).1, "Fone, Controle");
    assert_eq!(linha(&v, Que::Abrir(Pagina::Som)).1, "TV da sala (HDMI)");
    e.pagina = Pagina::Rede;
    let v = e.pecas();
    assert_eq!(["Casa", "Visitas", "Antiga", "Empresa"].map(|n| linha(&v, Que::Rede(n.into())).1), ["Conectada", "Pede senha", "Conhecida", "Entre por ela uma vez nas Configurações do Windows"]);
    e.pagina = Pagina::Bluetooth;
    let v = e.pecas();
    assert!(linha(&v, Que::Aparelho("a2".into())).1.contains("só ele mesmo") && linha(&v, Que::Aparelho("a3".into())).1.contains("A conecta") && linha(&v, Que::Aparelho("a4".into())).1.contains("sozinho"));
    e.pagina = Pagina::Som;
    assert_eq!(quem(&e.pecas()).len(), 1 + 2 + 3);
    // Ninguém por cima de ninguém.
    for p in [Pagina::Inicio, Pagina::Som, Pagina::Rede, Pagina::Bluetooth, Pagina::Senha] {
        e.pagina = p;
        let v = e.pecas();
        for (i, a) in v.iter().enumerate() {
            assert!(a.r.x >= 0. && a.r.right() <= LARGURA);
            assert!(v[i + 1..].iter().all(|b| b.r.y >= a.r.bottom() || b.r.y == a.r.y && b.r.x >= a.r.right() - 0.01), "{p:?}: {a:?}");
        }
    }
}

#[test]
fn o_que_o_pc_nao_tem_e_dito() {
    let mut e = Estado::default();
    let v = e.pecas();
    assert_eq!((linha(&v, Que::Abrir(Pagina::Rede)).2, linha(&v, Que::Abrir(Pagina::Bluetooth)).2), (None, None), "sem leitura não há chave");
    e.rede = Some(Rede::default());
    e.bluetooth = Some(bluetooth::Estado::default());
    e.telas = Some(vec![]);
    e.volume = Some(Snapshot { message: "Saída de áudio indisponível".into(), ..Default::default() });
    let v = e.pecas();
    assert_eq!(linha(&v, Que::Abrir(Pagina::Rede)).1, "Este PC não tem Wi-Fi");
    assert!(linha(&v, Que::Abrir(Pagina::Bluetooth)).1.contains("não achou"));
    assert!(!quem(&v).contains(&Que::Volume) && v.iter().any(|p| matches!(&p.cara, Cara::Aviso(s) if s.contains("Nenhuma tela"))));
    e.rede = Some(Rede { radio: Radio { tem: true, ligado: false, travado: true }, ..Default::default() });
    assert_eq!(linha(&e.pecas(), Que::Abrir(Pagina::Rede)).2, None, "travado por uma chave do PC, daqui não se liga");
}

#[test]
fn a_barra_vai_de_ponta_a_ponta() {
    let v = Mentira::novo().estado().pecas();
    let b = &v[0];
    let t = b.trilho();
    assert_eq!([t.x - 50., t.x, t.cx(), t.right(), t.right() + 50.].map(|x| b.valor_em(x)), [0, 0, 50, 100, 100]);
    assert_eq!((b.parte((t.cx(), t.cy())), b.parte((b.mudo().cx(), b.mudo().cy())), b.parte((t.cx(), b.r.y + 6.))), (Parte::Trilho, Parte::Mudo, Parte::Tudo));
    let w = v.iter().find(|p| p.que == Some(Que::Abrir(Pagina::Rede))).unwrap();
    let c = w.chave().unwrap();
    assert_eq!((w.parte((c.cx(), c.cy())), w.parte((60., c.cy()))), (Parte::Chave, Parte::Tudo));
}

#[test]
fn o_foco_anda_e_a_lista_rola() {
    let e = Mentira::novo().estado();
    let v = e.pecas();
    let i = |q: Que| v.iter().position(|p| p.que == Some(q.clone())).unwrap();
    assert_eq!(vizinho(&v, i(Que::Volume), 0, 1), i(Que::Abrir(Pagina::Som)));
    assert_eq!(vizinho(&v, i(Que::Volume), 0, -1), i(Que::Volume), "no alto, fica");
    let (a, z) = (i(Que::Energia(0)), i(Que::Energia(3)));
    assert_eq!((vizinho(&v, a, 1, 0), vizinho(&v, a, -1, 0), vizinho(&v, z, 1, 0), vizinho(&v, z, 0, 1)), (a + 1, a, z, z));
    assert_eq!(vizinho(&v, z, 0, -1), i(Que::Abrir(Pagina::Bluetooth)));
    // Só o que cabe inteiro, e a de cima no lugar da primeira.
    let (a, mais) = a_vista(&v, 0, TOPO + BARRA + LINHA);
    assert!(a.len() == 2 && mais);
    let (a, mais) = a_vista(&v, 1, 10_000.);
    assert!(a.len() == v.len() - 1 && a[0].r.y == TOPO && !mais);
    assert_eq!(a_vista(&[], 0, 100.).0.len(), 0);
}

/* ---------------- a janela, na área separada ---------------- */

/// `python -I scripts/area-separada.py saida.txt <teste>.exe --ignored --exact rapido::tests::o_painel_de_verdade --nocapture`
/// Com `MATRIX_FOTOS`, guarda as fotos naquela pasta.
#[test]
#[ignore = "só na área de trabalho separada"]
fn o_painel_de_verdade() {
    use crate::barra_console as barra;
    use crate::input::{Direction, Kind};
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    let fotos = std::env::var_os("MATRIX_FOTOS").map(std::path::PathBuf::from);
    let fotografar = |nome: &str| {
        bombear(700);
        if let Some(f) = &fotos {
            let (raiz, janela) = com(|p| (p.c.raiz.clone(), p.c.janela)).unwrap();
            eprintln!("foto {nome}: {:?}", unsafe { foto(&raiz, janela, &f.join(nome)) });
        }
    };
    let pc = Mentira::novo();
    let diario = |pc: &Mentira| std::mem::take(&mut *pc.diario.lock().unwrap());
    unsafe {
        crate::covers::init_com();
        let tela = MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY);
        barra::atualizar(tela, true, false);
        bombear(500);
        let id = tela.0 as isize;
        let ancora = || barra::ancora_do_rapido(id).expect("a barra é de vidro, com o botão do painel rápido");
        let a = ancora();
        let no_botao = LPARAM((a.botao - a.faixa.left) as isize | ((a.faixa.bottom - a.faixa.top) as isize / 2) << 16);
        for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
            SendMessageW(HWND(a.barra as *mut _), m, WPARAM(0), no_botao);
        }
        assert_eq!(barra::cliques(), [barra::Acao::Rapido(id)]);

        assert!(abrir_com(ancora(), || pc.pc()));
        let h = com(|p| p.c.hwnd).unwrap();
        assert!(aberto() && e_ele(h.0 as usize) && na_tela(id) && IsWindowVisible(h).as_bool());
        bombear_ate("as quatro leituras e o som", || com(|p| p.e.volume.is_some() && p.e.programas.is_some() && p.e.rede.is_some() && p.e.bluetooth.is_some() && p.e.telas.is_some()).unwrap());
        fotografar("r1-inicio.bmp");
        assert!(diario(&pc).is_empty(), "abrir não muda nada");

        let recado = || com(|p| p.recado.clone()).unwrap();
        let volume = || com(|p| p.e.volume.clone().unwrap()).unwrap();
        let pagina = || com(|p| p.e.pagina).unwrap();
        let ate = |q: Que| {
            entrada(Kind::Move(Direction::Down));
            com(|p| p.foco = Some(q.clone()));
        };

        // O VOLUME, pelo controle: os lados mexem, o A cala, e mexer devolve o som.
        com(|p| (p.controle, p.foco) = (true, None));
        for _ in 0..5 {
            entrada(Kind::Move(Direction::Right));
        }
        assert_eq!(volume().percent, 52);
        entrada(Kind::Accept);
        assert!(volume().muted);
        entrada(Kind::Move(Direction::Left));
        assert_eq!((volume().percent, volume().muted), (50, false));
        bombear(1200);
        assert_eq!((volume().percent, volume().muted), (50, false), "o que o som contou depois é o mesmo");

        // O mouse arrasta: a barra segue mesmo fora dela, e o último valor é o que chega.
        let em = |q: Que, parte: Parte, f: f32| {
            com(|p| {
                let l = p.lugar();
                let x = p.pintada.as_ref().unwrap().pecas.iter().find(|x| x.que == Some(q.clone())).unwrap_or_else(|| panic!("{q:?} não está à vista")).clone();
                let r = match parte { Parte::Trilho => x.trilho(), Parte::Mudo => x.mudo(), Parte::Chave => x.chave().unwrap(), Parte::Tudo => rect(x.r.x + 60., x.r.y, 40., 20.) };
                LPARAM((l.x + (r.x + r.w * f) * p.c.k) as i32 as isize & 0xffff | ((l.y + r.cy() * p.c.k) as i32 as isize) << 16)
            }).unwrap()
        };
        let clicar = |q: Que, parte: Parte| {
            let onde = em(q, parte, 0.5);
            SendMessageW(h, WM_MOUSEMOVE, WPARAM(0), onde);
            SendMessageW(h, WM_LBUTTONDOWN, WPARAM(1), onde);
            SendMessageW(h, WM_LBUTTONUP, WPARAM(0), onde);
        };
        let tv = Que::Brilho("tv".into());
        SendMessageW(h, WM_LBUTTONDOWN, WPARAM(1), em(tv.clone(), Parte::Trilho, 0.2));
        for i in 2..=20 {
            SendMessageW(h, WM_MOUSEMOVE, WPARAM(1), em(tv.clone(), Parte::Trilho, i as f32 / 20. + 0.1));
        }
        SendMessageW(h, WM_LBUTTONUP, WPARAM(0), em(tv.clone(), Parte::Trilho, 1.1));
        bombear(300);
        let d = diario(&pc);
        assert_eq!(d.last().map(String::as_str), Some("brilho tv 100"));
        assert!(d.iter().all(|s| s.starts_with("brilho tv")), "{d:?}");
        clicar(Que::Volume, Parte::Mudo);
        assert!(volume().muted);
        clicar(Que::Volume, Parte::Tudo);
        assert!(volume().muted, "o nome da barra não é botão");

        // O SOM POR PROGRAMA e a saída.
        clicar(Que::Abrir(Pagina::Som), Parte::Tudo);
        assert_eq!(pagina(), Pagina::Som);
        bombear(300);
        fotografar("r2-som.bmp");
        clicar(Que::Programa("voz.exe".into()), Parte::Mudo);
        SendMessageW(h, WM_LBUTTONDOWN, WPARAM(1), em(Que::Programa("nav.exe".into()), Parte::Trilho, 0.25));
        SendMessageW(h, WM_LBUTTONUP, WPARAM(0), em(Que::Programa("nav.exe".into()), Parte::Trilho, 0.25));
        clicar(Que::Saida("fone".into()), Parte::Tudo);
        bombear(400);
        assert_eq!(diario(&pc), ["voz.exe None Some(false)", "nav.exe Some(25) None", "saida fone"]);
        assert!(com(|p| p.e.saidas[1].console).unwrap());
        // O que outro programa mudar aparece sozinho, com a página à vista.
        pc.dados(|d| d.programas[0].volume = 11);
        bombear_ate("a releitura", || com(|p| p.e.programas.as_ref().unwrap()[0].volume == 11).unwrap());
        entrada(Kind::Back);
        assert_eq!((pagina(), com(|p| p.foco.clone()).unwrap()), (Pagina::Inicio, Some(Que::Abrir(Pagina::Som))), "volta para quem a abriu");

        // O WI-FI: a chave pede dois apertos com a rede em uso.
        com(|p| p.foco = Some(Que::Abrir(Pagina::Rede)));
        entrada(Kind::Alternate);
        entrada(Kind::Alternate);
        bombear(200);
        assert!(diario(&pc).is_empty() && recado().contains("De novo"), "dois toques seguidos são um só");
        entrada(Kind::Back);
        assert!(aberto() && recado().is_empty(), "o B desiste");
        entrada(Kind::Accept);
        bombear(200);
        fotografar("r3-wifi.bmp");
        assert!(!com(|p| p.pintada.as_ref().unwrap().pe.contains("volume")).unwrap(), "a dica é de quem está em foco");
        // Uma rede com senha: a senha errada de tamanho não sai daqui.
        ate(Que::Rede(b"Visitas".to_vec()));
        entrada(Kind::Accept);
        assert_eq!(pagina(), Pagina::Senha);
        assert!(digitando() && teclado_pedido().is_some() && teclado_pedido().is_none(), "o teclado é pedido uma vez");
        assert!(entrada(Kind::Back).is_none() && pagina() == Pagina::Senha, "com o teclado aberto, os botões são dele");
        for c in "segredo".encode_utf16() {
            SendMessageW(h, WM_CHAR, WPARAM(c as usize), LPARAM(0));
        }
        SendMessageW(h, WM_KEYDOWN, WPARAM(VK_RETURN.0 as usize), LPARAM(0));
        assert!(recado().contains("8 a 63") && pagina() == Pagina::Senha);
        fotografar("r4-senha.bmp");
        for c in "xx\u{8}!1".encode_utf16() {
            SendMessageW(h, WM_CHAR, WPARAM(c as usize), LPARAM(0));
        }
        SendMessageW(h, WM_KEYDOWN, WPARAM(VK_RETURN.0 as usize), LPARAM(0));
        assert!(pagina() == Pagina::Rede && !digitando() && com(|p| p.e.senha.is_empty()).unwrap(), "a senha não fica");
        bombear_ate("entrar na rede", || recado() == "Conectado a Visitas");
        assert_eq!(diario(&pc), ["entrar Visitas \"segredox!1\""]);
        // Sair dela pede dois.
        let visitas = Que::Rede(b"Visitas".to_vec());
        ate(visitas.clone());
        entrada(Kind::Accept);
        bombear(600);
        assert!(diario(&pc).is_empty());
        entrada(Kind::Accept);
        bombear(300);
        assert_eq!(diario(&pc), ["sair Visitas"]);
        // A que o Matrix não sabe montar é dita, e não tentada.
        ate(Que::Rede(b"Empresa".to_vec()));
        entrada(Kind::Accept);
        assert!(recado().contains("não sabe") && diario(&pc).is_empty());
        // Fora de qualquer rede, a chave é direta.
        ate(Que::Wifi);
        entrada(Kind::Accept);
        bombear_ate("o Wi-Fi desligar", || com(|p| !p.e.rede.as_ref().unwrap().radio.ligado).unwrap());
        assert_eq!(diario(&pc), ["wifi false"]);
        entrada(Kind::Back);

        // O BLUETOOTH.
        com(|p| p.foco = Some(Que::Abrir(Pagina::Bluetooth)));
        entrada(Kind::Accept);
        bombear(200);
        fotografar("r5-bluetooth.bmp");
        ate(Que::Aparelho("a3".into()));
        entrada(Kind::Accept);
        ate(Que::Aparelho("a1".into()));
        entrada(Kind::Accept);
        bombear(300);
        assert_eq!(diario(&pc), ["aparelho a3 true", "aparelho a1 false"]);
        ate(Que::Aparelho("a2".into()));
        entrada(Kind::Accept);
        assert!(recado().contains("não deixa desconectar") && diario(&pc).is_empty(), "o que não se pode é dito");
        ate(Que::Bluetooth);
        entrada(Kind::Accept);
        assert!(recado().contains("De novo"));
        entrada(Kind::Back);
        entrada(Kind::Back);
        assert_eq!(pagina(), Pagina::Inicio);

        // A ENERGIA: desligar pede dois, e o pedido vai ao laço; aqui ninguém o executa.
        com(|p| p.foco = Some(Que::Energia(3)));
        assert!(entrada(Kind::Accept).is_none());
        fotografar("r6-desligar.bmp");
        entrada(Kind::Move(Direction::Left));
        assert!(recado().is_empty(), "andar desiste");
        entrada(Kind::Accept);
        bombear(600);
        assert_eq!(entrada(Kind::Accept), Some(Acao::Energia(PowerAction::Restart)));
        assert!(!aberto());
        bombear(2200);
        abrir_com(ancora(), || pc.pc());
        bombear(300);
        com(|p| (p.controle, p.foco) = (true, Some(Que::Energia(0))));
        assert_eq!(entrada(Kind::Accept), Some(Acao::Bloquear), "bloquear é direto");
        assert!(diario(&pc).is_empty());

        // Perder a frente fecha, e a janela se vai.
        bombear(500);
        abrir_com(ancora(), || pc.pc());
        bombear(300);
        let h = com(|p| p.c.hwnd).unwrap();
        SendMessageW(h, WM_ACTIVATE, WPARAM(WA_INACTIVE as usize), LPARAM(0));
        assert!(!aberto());
        bombear(1500);
        assert!(!IsWindow(h).as_bool() && com(|_| ()).is_none());
        destruir();
        barra::destruir();
    }
}

/// Quanto custa, lendo este PC de verdade, sem mudar nada nele (`ensaio`).
#[test]
#[ignore = "só na área de trabalho separada"]
fn quanto_custa() {
    use crate::barra_console as barra;
    use crate::input::{Direction, Kind};
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    unsafe {
        crate::covers::init_com();
        let tela = MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY);
        barra::atualizar(tela, true, false);
        bombear(1500);
        let id = tela.0 as isize;
        let ancora = || barra::ancora_do_rapido(id).unwrap();
        let parado = |quando: &str| {
            let (de, g, t) = (por_thread(), gasto(), Instant::now());
            bombear(6000);
            let mut quem: Vec<_> = por_thread().into_iter().map(|(id, (nome, c))| (c - de.get(&id).map_or(0, |d| d.1).min(c), id, nome)).collect();
            quem.sort_by(|a, b| b.cmp(a));
            eprintln!("  quem gastou, em mil ciclos: {:?}", quem.iter().take(6).map(|q| (q.0 / 1000, q.1, &q.2)).collect::<Vec<_>>());
            eprintln!("{quando}: {:.2} ms de processador por segundo, {:.1} MB, {} threads", (gasto() - g) / t.elapsed().as_secs_f64(), memoria(), threads());
        };
        parado("antes de abrir");
        let t = Instant::now();
        assert!(super::abrir(ancora(), true));
        eprintln!("abrir, a primeira vez: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        bombear_ate("o som, a rede e o Bluetooth", || com(|p| p.e.volume.is_some() && p.e.programas.is_some() && p.e.rede.is_some() && p.e.bluetooth.is_some()).unwrap());
        eprintln!("som, rede e Bluetooth lidos em {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        bombear_ate("as telas", || com(|p| p.e.telas.is_some()).unwrap());
        eprintln!("brilho lido em {:.0} ms ({} telas aceitam)", t.elapsed().as_secs_f64() * 1e3, com(|p| p.e.telas.as_ref().unwrap().len()).unwrap());
        bombear(1000);
        let pinturas = com(|p| p.pinturas).unwrap();
        parado("aberto, na primeira página");
        assert_eq!(com(|p| p.pinturas).unwrap(), pinturas, "parado, ele não se pinta");
        com(|p| (p.controle, p.foco) = (true, None));
        medida("um passo do foco", (0..60).map(|i| { let t = Instant::now(); entrada(Kind::Move(if i % 10 < 5 { Direction::Down } else { Direction::Up })); let v = t.elapsed().as_secs_f64() * 1e3; bombear(8); v }).collect());
        com(|p| p.foco = Some(Que::Volume));
        medida("um passo do volume (de ensaio)", (0..60).map(|i| { let t = Instant::now(); entrada(Kind::Move(if i % 20 < 10 { Direction::Right } else { Direction::Left })); let v = t.elapsed().as_secs_f64() * 1e3; bombear(8); v }).collect());
        com(|p| { p.ir(Pagina::Som); p.repintar(); });
        bombear(500);
        parado("aberto, na página do som");
        super::fechar();
        bombear(2500);
        parado("fechado");
        bombear(8000);
        parado("fechado há 17 s");
        let maos = || { let mut n = 0; let _ = windows::Win32::System::Threading::GetProcessHandleCount(windows::Win32::System::Threading::GetCurrentProcess(), &mut n); n };
        let antes = (memoria(), maos());
        medida("abrir de novo", (0..20).map(|i| { let t = Instant::now(); assert!(super::abrir(ancora(), true)); let v = t.elapsed().as_secs_f64() * 1e3; bombear(if i % 2 == 0 { 30 } else { 350 }); super::fechar(); bombear(if i % 3 == 0 { 20 } else { 350 }); v }).collect());
        bombear(4000);
        eprintln!("depois de abrir e fechar 20 vezes: {:.1} -> {:.1} MB, {} -> {} identificadores, {} threads", antes.0, memoria(), antes.1, maos(), threads());
        destruir();
        barra::destruir();
    }
}

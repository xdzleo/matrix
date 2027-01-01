use super::janela::*;
use super::*;

/// Uma pasta de mentira para cada teste.
struct Rascunho(PathBuf);
impl Rascunho {
    fn novo(nome: &str) -> Rascunho {
        let p = std::env::temp_dir().join(format!("matrix-area-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        for d in ["pessoa", "todos"] {
            std::fs::create_dir_all(p.join(d)).unwrap();
        }
        Rascunho(p)
    }
    fn pastas(&self) -> Vec<PathBuf> {
        vec![self.0.join("pessoa"), self.0.join("todos")]
    }
}
impl Drop for Rascunho {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn escolhas() -> Escolhas {
    Escolhas { especiais: [true, true, false, false, false], sem_icones: false, ocultos: false, do_sistema: false, sem_extensao: true, icone: 48 }
}

/// A área sem janela nenhuma: só os lugares, as escolhas e a pintura.
fn sem_janela(r: &Rascunho, telas: &[(RECT, f32)]) -> Area {
    crate::covers::init_com();
    let mut a = Area::nova(Some(r.pastas()), r.0.join("area.json"));
    a.telas = telas
        .iter()
        .enumerate()
        .map(|(i, (r, k))| Tela { hwnd: HWND::default(), id: format!("tela{i}"), principal: i == 0, r: *r, util: RECT { bottom: r.bottom - (48. * k) as i32, ..*r }, k: *k, papel: None, pintura: None, letras: Letras::novas(*k), animada: false })
        .collect();
    let e = escolhas();
    a.chegou_lista(motor::ler_em(&e, r.pastas()), e, false);
    a.vigias.clear();
    a
}

fn meio(a: &Area, chave: &str) -> (usize, (i32, i32)) {
    let (t, r) = a.quadro(chave).unwrap();
    (t, ((r.left + r.right) / 2, r.top + 30))
}
fn chave(r: &Rascunho, nome: &str) -> String {
    motor::chave_de(&r.0.join("pessoa").join(nome))
}

const TV: RECT = RECT { left: 0, top: 0, right: 3840, bottom: 2160 };
const LADO: RECT = RECT { left: -1920, top: 200, right: 0, bottom: 1280 };

fn com_arquivos(nome: &str, nomes: &[&str]) -> Rascunho {
    let r = Rascunho::novo(nome);
    for n in nomes {
        std::fs::write(r.0.join("pessoa").join(n), b"x").unwrap();
    }
    std::fs::create_dir(r.0.join("pessoa").join("Pasta")).unwrap();
    r
}

#[test]
fn escolher_com_o_mouse() {
    let r = com_arquivos("mouse", &["a.txt", "b.txt", "c.txt"]);
    let mut a = sem_janela(&r, &[(TV, 1.5)]);
    assert_eq!(a.coisas.len(), 6, "os dois do Windows, a pasta e os três");
    let (ka, kb, kc) = (chave(&r, "a.txt"), chave(&r, "b.txt"), chave(&r, "c.txt"));
    let clique = |a: &mut Area, k: &str, ctrl, shift| {
        let (t, p) = meio(a, k);
        a.desceu(t, p, ctrl, shift);
        assert!(a.subiu(t, p).is_none());
    };
    clique(&mut a, &ka, false, false);
    assert_eq!(a.escolhidos, HashSet::from([ka.clone()]));
    clique(&mut a, &kc, true, false);
    assert_eq!(a.escolhidos.len(), 2);
    clique(&mut a, &kc, false, false);
    assert_eq!(a.escolhidos, HashSet::from([kc.clone()]), "o clique solto num dos dois deixa só ele");
    clique(&mut a, &ka, false, true);
    assert_eq!(a.escolhidos, HashSet::from([ka.clone(), kb.clone(), kc.clone()]), "o Shift pega os do meio");
    // O vão desmarca, e o retângulo pega o que toca.
    a.desceu(0, (3000, 1500), false, false);
    assert!(a.escolhidos.is_empty());
    a.moveu(0, (0, 0));
    assert_eq!(a.escolhidos.len(), 6);
    a.moveu(0, (2900, 1400));
    assert!(a.escolhidos.is_empty(), "e larga o que deixa de tocar");
    a.subiu(0, (2900, 1400));
    assert!(a.laco.is_none());
}

#[test]
fn arrastar_muda_a_casa_e_guarda() {
    let r = com_arquivos("arrasto", &["a.txt", "b.txt"]);
    let mut a = sem_janela(&r, &[(TV, 1.5), (LADO, 1.)]);
    let (ka, kb) = (chave(&r, "a.txt"), chave(&r, "b.txt"));
    let era = a.onde[&kb];
    let pegar = |a: &mut Area, k: &str, para: (usize, (i32, i32))| {
        let (t, p) = meio(a, k);
        a.desceu(t, p, false, false);
        a.arrasto.as_mut().unwrap().andou = true;
        // O mouse fica com a janela em que desceu, mesmo por cima de outra.
        let (de, ate) = (a.telas[t].r, a.telas[para.0].r);
        let p = (para.1 .0 + ate.left - de.left, para.1 .1 + ate.top - de.top);
        a.moveu(t, p);
        a.subiu(t, p)
    };
    assert!(pegar(&mut a, &ka, (0, (2000, 1000))).is_none());
    let c = a.onde[&ka];
    let q = a.quadro(&ka).unwrap().1;
    assert!(c.tela == 0 && q.left <= 2000 && q.right >= 2000 && q.top <= 1000 && q.bottom >= 1000, "{q:?}");
    assert_eq!(a.onde[&kb], era, "os outros não andam");
    // Para o outro monitor, e em cima de um que já está lá.
    pegar(&mut a, &ka, (1, (900, 500)));
    assert_eq!(a.onde[&ka].tela, 1);
    pegar(&mut a, &kb, (1, (900, 500)));
    assert!(a.onde[&kb].tela == 1 && a.onde[&kb] != a.onde[&ka]);
    // Na pasta, muda de lugar no disco; na Lixeira, vai para ela.
    let pasta = meio(&a, &chave(&r, "pasta"));
    let p = pegar(&mut a, &ka, pasta).unwrap();
    assert!(p.fazer == Fazer::Mover && p.para == r.0.join("pessoa").join("Pasta") && p.itens == [r.0.join("pessoa").join("a.txt")]);
    let lixo = a.coisas.iter().find(|c| c.especial == Some(LIXEIRA)).unwrap().chave.clone();
    let lixo = meio(&a, &lixo);
    assert_eq!(pegar(&mut a, &kb, lixo).unwrap().fazer, Fazer::Lixeira);
    // O que foi guardado vale na próxima vez.
    let ate = Instant::now() + Duration::from_secs(5);
    while Guardado::ler(&r.0.join("area.json")) != a.guardado && Instant::now() < ate {
        std::thread::sleep(Duration::from_millis(5));
    }
    let b = sem_janela(&r, &[(TV, 1.5), (LADO, 1.)]);
    assert_eq!(b.onde, a.onde);
    // Sem o monitor do lado eles vêm para a principal, e voltam quando ele volta.
    assert!(sem_janela(&r, &[(TV, 1.5)]).onde.values().all(|c| c.tela == 0));
    assert_eq!(sem_janela(&r, &[(TV, 1.5), (LADO, 1.)]).onde, a.onde);
}

#[test]
fn o_teclado_anda_e_acha() {
    let r = com_arquivos("teclado", &["Carta.txt", "casa.txt", "zebra.txt"]);
    let mut a = sem_janela(&r, &[(TV, 1.5)]);
    a.andar(0, 1, false, false);
    assert_eq!(a.foco, a.coisas.first().map(|c| c.chave.clone()), "o primeiro toque acende o primeiro");
    a.andar(0, 1, false, false);
    assert_eq!(a.foco.as_ref(), Some(&a.coisas[1].chave));
    a.andar(0, 1, false, true);
    assert_eq!(a.escolhidos.len(), 2);
    a.andar(0, 1, true, false);
    assert_eq!(a.escolhidos.len(), 2, "com Ctrl só o foco anda");
    a.focar(a.coisas.first().map(|c| c.chave.clone()), false);
    a.procurar('C');
    assert_eq!(a.foco, Some(chave(&r, "Carta.txt")));
    a.procurar('a');
    a.procurar('s');
    assert_eq!(a.foco, Some(chave(&r, "casa.txt")));
    a.digitado.1 = Instant::now() - Duration::from_secs(2);
    a.procurar('c');
    assert_eq!(a.foco, Some(chave(&r, "Carta.txt")), "a mesma letra dá a volta");
    a.procurar('ç');
}

#[test]
fn o_menu_oferece_o_que_vale() {
    let r = com_arquivos("menu", &["a.txt", "b.exe"]);
    let mut a = sem_janela(&r, &[(TV, 1.)]);
    let tem = |a: &Area, s: &str| opcoes(a, false).iter().any(|o| o.1.starts_with(s) && o.2);
    assert!(tem(&a, "Nova pasta") && !tem(&a, "Colar") && !tem(&a, "Abrir"));
    a.escolher(&chave(&r, "b.exe"), false, false);
    assert!(tem(&a, "Abrir como administrador") && tem(&a, "Mudar o nome"));
    a.escolher(&chave(&r, "a.txt"), true, false);
    assert!(tem(&a, "Copiar") && !tem(&a, "Mudar o nome") && !tem(&a, "Abrir como"));
    let lixo = a.coisas.iter().find(|c| c.especial == Some(LIXEIRA)).unwrap().chave.clone();
    a.escolher(&lixo, false, false);
    assert!(!tem(&a, "Copiar") && !tem(&a, "Mandar") && opcoes(&a, false).iter().any(|o| o.1 == "Esvaziar a Lixeira" && !o.2));
}

#[test]
fn a_lista_que_muda_nao_perde_ninguem() {
    let r = com_arquivos("muda", &["a.txt", "b.txt"]);
    let mut a = sem_janela(&r, &[(TV, 1.5)]);
    let antes = a.onde.clone();
    let reler = |a: &mut Area| {
        let e = escolhas();
        a.chegou_lista(motor::ler_em(&e, r.pastas()), e, false);
        a.vigias.clear();
    };
    a.escolher(&chave(&r, "a.txt"), false, false);
    // Colado perto de um ponto: fica lá, escolhido.
    a.perto = Some((Casa { tela: 0, c: 9, l: 4 }, Instant::now() + Duration::from_secs(9)));
    std::fs::write(r.0.join("pessoa").join("colado.txt"), b"x").unwrap();
    reler(&mut a);
    assert_eq!(a.onde[&chave(&r, "colado.txt")], Casa { tela: 0, c: 9, l: 4 });
    assert_eq!(a.escolhidos, HashSet::from([chave(&r, "colado.txt")]));
    assert!(antes.iter().all(|(k, c)| a.onde[k] == *c));
    std::fs::remove_file(r.0.join("pessoa").join("a.txt")).unwrap();
    reler(&mut a);
    assert!(!a.onde.contains_key(&chave(&r, "a.txt")) && a.onde[&chave(&r, "b.txt")] == antes[&chave(&r, "b.txt")]);
    // A pasta que não abre não esvazia a área.
    a.chegou_lista(None, escolhas(), false);
    assert_eq!(a.coisas.len(), 5);
}

#[test]
fn a_pasta_que_nao_volta_e_tentada_cada_vez_menos() {
    assert_eq!([0, 1, 2, 3, 4, 40].map(espera_de_novo), [5000, 10_000, 20_000, 40_000, 60_000, 60_000]);
}

#[test]
fn o_animado_so_vale_se_cobre_a_tela() {
    assert!(cobre_quase(&TV, &TV) && cobre_quase(&RECT { left: -1920, ..TV }, &TV));
    assert!(!cobre_quase(&LADO, &TV) && !cobre_quase(&RECT { right: 400, bottom: 400, ..TV }, &TV));
}

/// A tela inteira, em memória.
fn foto(a: &Area, t: usize) -> (u32, u32, Vec<u8>) {
    let (w, h) = (a.telas[t].w(), a.telas[t].h());
    let mut px = vec![0u8; (w * h * 4) as usize];
    a.pintar(t, RECT { right: w, bottom: h, ..Default::default() }, |f, _, y, alto| {
        for (i, p) in f.px()[..(w * alto) as usize].iter().enumerate() {
            px[(y * w) as usize * 4 + i * 4..][..4].copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
        }
    });
    (w as u32, h as u32, px)
}

fn esperar_icones(a: &Area) {
    let ate = Instant::now() + Duration::from_secs(40);
    while a.pedidos.values().any(|(p, m)| a.icones.vem(&p.chave) || m.as_ref().is_some_and(|m| a.icones.vem(&m.chave))) && Instant::now() < ate {
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn papel_de_teste(r: &Rascunho, tela: RECT) -> Papel {
    let p = r.0.join("papel.png");
    if !p.exists() {
        let px: Vec<u8> = (0..1080u32).flat_map(|y| (0..1920u32).flat_map(move |x| [(x * 200 / 1920) as u8, (90 + y * 100 / 1080) as u8, (200 - x * 120 / 1920) as u8, 255])).collect();
        std::fs::write(&p, crate::cartuchos_arte::png(1920, 1080, &px)).unwrap();
    }
    let quatro = (tela.left, tela.top, tela.right, tela.bottom);
    Papel { arquivos: vec![(p.clone(), std::fs::metadata(&p).unwrap().modified().ok())], posicao: DWPOS_FILL.0, cor: [0; 3], tela: quatro, tudo: quatro }
}

fn duzentos(nome: &str) -> Rascunho {
    let r = Rascunho::novo(nome);
    let tipos = ["txt", "pdf", "docx", "zip", "url", "mp3", "json", "html"];
    for i in 0..198 {
        let p = r.0.join(if i % 5 == 0 { "todos" } else { "pessoa" }).join(format!("Arquivo de teste número {i}.{}", tipos[i % tipos.len()]));
        std::fs::write(&p, if i % tipos.len() == 4 { "[InternetShortcut]\r\nURL=https://localhost/\r\n" } else { "x" }).unwrap();
    }
    r
}

/// MATRIX_FOTO=pasta: grava a área pintada, para olhar.
#[test]
fn a_pintura_mostra_tudo() {
    let r = com_arquivos("pintura", &["Relatório de vendas do ano.pdf", "a.txt", "Um nome comprido demais para caber em duas linhas embaixo do ícone.txt", "foto.png"]);
    let mut a = sem_janela(&r, &[(RECT { right: 1920, bottom: 1080, ..Default::default() }, 1.5)]);
    let p = papel_de_teste(&r, a.telas[0].r);
    a.telas[0].pintura = papel::ler(&p);
    a.telas[0].papel = Some(p);
    a.acertar_seta();
    esperar_icones(&a);
    let lisa = {
        let coisas = std::mem::take(&mut a.coisas);
        let f = foto(&a, 0);
        a.coisas = coisas;
        f
    };
    a.escolher(&chave(&r, "Um nome comprido demais para caber em duas linhas embaixo do ícone.txt"), false, false);
    a.focar(a.escolhidos.iter().next().cloned(), true);
    a.laco = Some(Laco { tela: 0, de: (900, 300), ate: (1300, 700), antes: HashSet::new(), caixa: None });
    let f = foto(&a, 0);
    let mexidos = |q: RECT| (q.top..q.bottom).flat_map(|y| (q.left..q.right).map(move |x| ((y * 1920 + x) * 4) as usize)).filter(|i| f.2[*i..i + 3] != lisa.2[*i..i + 3]).count();
    for c in &a.coisas {
        assert!(mexidos(a.quadro_de(c).unwrap().1) > 400, "{} não apareceu", c.nome);
    }
    assert_eq!(mexidos(RECT { left: 1400, top: 100, right: 1900, bottom: 1000 }), 0, "longe dos ícones, só o papel");
    // Um pedaço pintado sozinho é igual ao mesmo pedaço da tela inteira.
    let q = RECT { left: 37, top: 101, right: 337, bottom: 501 };
    a.pintar(0, q, |p, x, y, alto| {
        let w = p.w;
        for (i, v) in p.px()[..(w * alto) as usize].iter().enumerate() {
            let j = (((y + i as i32 / w) * 1920 + x + i as i32 % w) * 4) as usize;
            assert_eq!([(v >> 16) as u8, (v >> 8) as u8, *v as u8], f.2[j..j + 3]);
        }
    });
    if let Some(d) = std::env::var_os("MATRIX_FOTO") {
        std::fs::write(Path::new(&d).join("area.png"), crate::cartuchos_arte::png(f.0, f.1, &f.2)).unwrap();
    }
}

/// Leva de um ponto a outro, como o mouse, na mesma tela.
fn arrastar(a: &mut Area, de: (i32, i32), para: (i32, i32)) -> Option<acoes::Pedido> {
    a.desceu(0, de, false, false);
    if let Some(x) = &mut a.arrasto {
        x.andou = true;
    }
    a.moveu(0, para);
    a.subiu(0, para)
}

fn ler_a_pasta(a: &mut Area, p: &Path) {
    let v = motor::ler_em(&Escolhas { especiais: [false; 5], ..escolhas() }, vec![p.into()]);
    a.chegou_caixa(motor::chave_de(p), v);
    a.cx = {
        let mut cx = std::mem::take(&mut a.cx);
        cx.largar_vigias();
        cx
    };
}

fn caixa_no_meio(a: &Area, id: u32) -> (RECT, (i32, i32)) {
    let (_, r) = a.lugar_do_titulo(id).unwrap();
    (r, ((r.left + r.right) / 2, (r.top + r.bottom) / 2))
}

#[test]
fn a_caixa_junta_e_devolve() {
    use super::caixas::Dentro;
    let r = com_arquivos("caixa", &["a.txt", "b.txt", "c.txt", "d.txt"]);
    let mut a = sem_janela(&r, &[(TV, 1.5)]);
    let k = |n: &str| chave(&r, n);
    let antes = a.onde.clone();
    let id = a.nova_caixa(Casa { tela: 0, c: 0, l: 0 }, "Minha".into(), Dentro::Soltos(vec![k("a.txt"), k("b.txt")])).unwrap();
    // Os dois saem da grade e aparecem nela; ninguém fica embaixo.
    assert!(!a.onde.contains_key(&k("a.txt")) && a.caixa_de(&k("a.txt")) == Some(id) && a.quadro(&k("b.txt")).is_some());
    assert!(a.onde.iter().all(|(_, c)| !a.grades[0].tapadas.contains(&(c.c, c.l))));
    let (t, p) = meio(&a, &k("a.txt"));
    assert_eq!(a.em(t, p), Some(k("a.txt")));
    // Um solto entra arrastado, e nenhum arquivo muda de pasta.
    let (_, de) = meio(&a, &k("c.txt"));
    assert!(arrastar(&mut a, de, p).is_none());
    assert_eq!(a.caixa_de(&k("c.txt")), Some(id));
    assert_eq!(a.cx.nas[&k("c.txt")].1, 0, "entra no lugar em que se soltou");
    // O retângulo começado fora não pega os da caixa.
    a.desceu(0, (3000, 1500), false, false);
    a.moveu(0, (0, 0));
    assert!(a.escolhidos.contains(&k("d.txt")) && !a.escolhidos.contains(&k("a.txt")));
    a.subiu(0, (0, 0));
    // As setas andam dentro dela.
    a.escolher(&k("c.txt"), false, false);
    a.focar(Some(k("c.txt")), true);
    a.andar(1, 0, false, false);
    assert_eq!(a.foco, Some(k("a.txt")));
    // Arrastada pelo título, os de dentro vão junto, e os da grade voltam ao que era deles.
    let (_, titulo) = caixa_no_meio(&a, id);
    arrastar(&mut a, titulo, (titulo.0 + 1500, titulo.1 + 600));
    assert!(caixa_no_meio(&a, id).0.left > 1200 && meio(&a, &k("a.txt")).1 .0 > 1200);
    assert_eq!(a.onde[&k("d.txt")], antes[&k("d.txt")]);
    // Para fora, volta para a grade onde se soltou.
    let (_, de) = meio(&a, &k("b.txt"));
    assert!(arrastar(&mut a, de, (1000, 1700)).is_none());
    let q = a.quadro(&k("b.txt")).unwrap().1;
    assert!(a.caixa_de(&k("b.txt")).is_none() && q.left <= 1000 && q.right >= 1000, "{q:?}");
    // Enrolada, ninguém dela é clicável; o foco pela busca a abre.
    a.abrir_ou_fechar(id);
    assert!(a.quadro(&k("a.txt")).is_none() && a.alcanca(&k("a.txt")));
    a.ir_a(k("a.txt"), false, false);
    assert!(a.quadro(&k("a.txt")).is_some());
    // Escondidas, somem com o que têm, e voltam iguais.
    assert!(a.ver_ou_esconder() && !a.alcanca(&k("a.txt")) && a.cx.lugares.is_empty() && a.escolhidos.is_empty());
    assert!(a.ver_ou_esconder() && a.quadro(&k("a.txt")).is_some());
    // O que foi guardado vale na próxima vez.
    let arq = caixas::Caixas::arquivo(&r.0.join("area.json"));
    let ate = Instant::now() + Duration::from_secs(5);
    while (caixas::Caixas::ler(&arq) != a.cx.guardadas || Guardado::ler(&r.0.join("area.json")) != a.guardado) && Instant::now() < ate {
        std::thread::sleep(Duration::from_millis(5));
    }
    let b = sem_janela(&r, &[(TV, 1.5)]);
    assert!(b.onde == a.onde && b.cx.nas == a.cx.nas && b.cx.lugares == a.cx.lugares);
    // Desfeita, eles voltam para a casa que tinham.
    a.desfazer_caixa(id);
    assert!(a.cx.guardadas.v.is_empty() && a.onde[&k("a.txt")] == antes[&k("a.txt")] && r.0.join("pessoa").join("a.txt").exists());
}

#[test]
fn a_caixa_de_uma_pasta_mostra_o_que_ha_nela() {
    use super::caixas::Dentro;
    let r = com_arquivos("caixapasta", &["a.txt", "b.txt"]);
    let fora = r.0.join("Fotos");
    std::fs::create_dir_all(&fora).unwrap();
    for i in 0..40 {
        std::fs::write(fora.join(format!("f{i:02}.txt")), b"x").unwrap();
    }
    let mut a = sem_janela(&r, &[(TV, 1.5)]);
    let (soltos, f) = (a.onde.len(), |i: usize| motor::chave_de(&fora.join(format!("f{i:02}.txt"))));
    let id = a.nova_caixa(Casa { tela: 0, c: 8, l: 1 }, "Fotos".into(), Dentro::Pasta(fora.clone())).unwrap();
    assert_eq!(a.nova_caixa(Casa { tela: 0, c: 0, l: 1 }, "De novo".into(), Dentro::Pasta(fora.clone())), Some(id), "uma por pasta");
    ler_a_pasta(&mut a, &fora);
    assert!(a.onde.len() == soltos && a.caixa_de(&f(0)) == Some(id));
    // Só os que cabem aparecem; a roda e as setas mostram os outros, e ela nunca rola além do fim.
    assert!(a.quadro(&f(0)).is_some() && a.quadro(&f(39)).is_none());
    let (_, p) = meio(&a, &f(0));
    assert!(a.rodar(0, p, -120 * 100) && a.quadro(&f(39)).is_some() && a.quadro(&f(0)).is_none());
    assert_eq!(a.em(0, caixa_no_meio(&a, id).1), None, "o que rolou para baixo do título não é clicado");
    a.focar(Some(f(39)), true);
    for _ in 0..13 {
        a.andar(0, -1, false, false);
    }
    assert_eq!(a.foco, Some(f(0)));
    assert!(a.quadro(&f(0)).is_some());
    // Tudo, dentro dela, é só dela.
    let alvo = meio(&a, &f(0)).1;
    // Um da área solto nela vai para a pasta; um dela solto na área vem para a área.
    let (_, de) = meio(&a, &chave(&r, "a.txt"));
    let q = arrastar(&mut a, de, alvo).unwrap();
    assert!(q.fazer == Fazer::Mover && q.para == fora && q.itens == [r.0.join("pessoa").join("a.txt")]);
    let q = arrastar(&mut a, alvo, (900, 1500)).unwrap();
    assert!(q.fazer == Fazer::Mover && q.para == r.0.join("pessoa") && q.itens == [fora.join("f00.txt")]);
    assert!(arrastar(&mut a, alvo, (alvo.0 + 20, alvo.1 + 10)).is_none(), "dentro da própria pasta não é nada");
    // Um arquivo que sai da pasta sai da caixa, e a que não abre diz isso sem perder a caixa.
    std::fs::remove_file(fora.join("f00.txt")).unwrap();
    ler_a_pasta(&mut a, &fora);
    assert!(a.caixa_de(&f(0)).is_none() && a.caixa_de(&f(1)) == Some(id));
    a.chegou_caixa(motor::chave_de(&fora), None);
    assert!(a.caixa_de(&f(1)).is_none() && a.cx.lugares.len() == 1 && a.onde.len() == soltos);
    a.desfazer_caixa(id);
    assert!(a.coisas.len() == soltos && fora.join("f01.txt").exists());
}

/// MATRIX_FOTO=pasta: grava as caixas pintadas, para olhar.
#[test]
fn a_pintura_das_caixas() {
    use super::caixas::Dentro;
    let r = com_arquivos("pinturacaixa", &["Relatório.pdf", "a.txt", "b.txt", "c.zip", "Um nome comprido demais.docx"]);
    let fora = r.0.join("Projetos");
    std::fs::create_dir_all(&fora).unwrap();
    for i in 0..20 {
        std::fs::write(fora.join(format!("Arquivo {i:02}.{}", ["txt", "pdf", "json"][i % 3])), b"x").unwrap();
    }
    let mut a = sem_janela(&r, &[(RECT { right: 1920, bottom: 1080, ..Default::default() }, 1.5)]);
    let p = papel_de_teste(&r, a.telas[0].r);
    a.telas[0].pintura = papel::ler(&p);
    a.telas[0].papel = Some(p);
    a.acertar_seta();
    let da = |c, l| Casa { tela: 0, c, l };
    let uma = a.nova_caixa(da(2, 0), "Trabalho".into(), Dentro::Soltos(vec![chave(&r, "a.txt"), chave(&r, "Relatório.pdf"), chave(&r, "Um nome comprido demais.docx")])).unwrap();
    let outra = a.nova_caixa(da(6, 0), "Projetos".into(), Dentro::Pasta(fora.clone())).unwrap();
    let vazia = a.nova_caixa(da(2, 4), "Vazia".into(), Dentro::Soltos(Vec::new())).unwrap();
    ler_a_pasta(&mut a, &fora);
    a.rodar(0, caixa_no_meio(&a, outra).1, -60);
    esperar_icones(&a);
    let f = foto(&a, 0);
    // O que rolou não pinta por cima do título nem para fora dela.
    let sem = {
        let v = std::mem::take(&mut a.coisas);
        let f = foto(&a, 0);
        a.coisas = v;
        f
    };
    let (t, _) = caixa_no_meio(&a, outra);
    let muda = |x: i32, y: i32| f.2[((y * 1920 + x) * 4) as usize..][..3] != sem.2[((y * 1920 + x) * 4) as usize..][..3];
    assert!((t.top..t.bottom).all(|y| (t.left..t.right).all(|x| !muda(x, y))), "o título ficou limpo");
    assert!((t.bottom + 10..t.bottom + 200).any(|y| (t.left..t.right).any(|x| muda(x, y))), "e os ícones aparecem");
    for id in [uma, outra, vazia] {
        assert!(a.nome_da_caixa(id).is_some());
    }
    // Um pedaço sozinho é igual ao mesmo pedaço da tela inteira.
    let q = RECT { left: t.left - 31, top: t.top - 9, right: t.left + 200, bottom: t.top + 300 };
    a.pintar(0, q, |p, x, y, alto| {
        let w = p.w;
        for (i, v) in p.px()[..(w * alto) as usize].iter().enumerate() {
            let j = (((y + i as i32 / w) * 1920 + x + i as i32 % w) * 4) as usize;
            assert_eq!([(v >> 16) as u8, (v >> 8) as u8, *v as u8], f.2[j..j + 3]);
        }
    });
    if let Some(d) = std::env::var_os("MATRIX_FOTO") {
        std::fs::write(Path::new(&d).join("caixas.png"), crate::cartuchos_arte::png(f.0, f.1, &f.2)).unwrap();
        a.abrir_ou_fechar(uma);
        esperar_icones(&a);
        let f = foto(&a, 0);
        std::fs::write(Path::new(&d).join("caixas-enrolada.png"), crate::cartuchos_arte::png(f.0, f.1, &f.2)).unwrap();
    }
}

/// `-- --ignored medir_a_area --nocapture`: 200 ícones numa tela 4K. Sem janela: serve em qualquer sessão.
#[test]
#[ignore = "mede"]
fn medir_a_area() {
    let r = duzentos("medir");
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.;
    let dizer = |nome: &str, mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        eprintln!("  {nome:<46} mediana {:>7.2}  pior {:>7.2} ms ({})", v[v.len() / 2], v[v.len() - 1], v.len());
    };
    let p = papel_de_teste(&r, TV);
    let (mut lista, mut assenta, mut ico, mut pap, mut tela, mut um, mut dez) = Default::default();
    let _: &mut [&mut Vec<f64>; 7] = &mut [&mut lista, &mut assenta, &mut ico, &mut pap, &mut tela, &mut um, &mut dez];
    for volta in 0..9 {
        let _ = std::fs::remove_file(r.0.join("area.json"));
        let mut a = sem_janela(&r, &[(TV, 1.5)]);
        assert_eq!(a.coisas.len(), 200);
        for _ in 0..5 {
            let t = Instant::now();
            let v = motor::ler_em(&escolhas(), r.pastas()).unwrap();
            lista.push(ms(t));
            a.coisas = v;
            let t = Instant::now();
            a.assentar();
            assenta.push(ms(t));
        }
        a.icones = novos_icones();
        let t = Instant::now();
        a.pedir_icones();
        esperar_icones(&a);
        ico.push(ms(t));
        let t = Instant::now();
        a.telas[0].pintura = papel::ler(&p);
        pap.push(ms(t));
        a.telas[0].papel = Some(p.clone());
        a.acertar_seta();
        for i in 0..5 {
            let t = Instant::now();
            a.pintar(0, TV, |_, _, _, _| {});
            tela.push(ms(t));
            let k = a.coisas[(volta * 20 + i * 7) % 200].chave.clone();
            let q = a.quadro(&k).unwrap().1;
            let t = Instant::now();
            a.pintar(0, q, |_, _, _, _| {});
            um.push(ms(t));
        }
        // Um passo do retângulo de seleção por cima de dezenas deles.
        a.desceu(0, (3000, 1900), false, false);
        for i in 0..10 {
            let t = Instant::now();
            a.moveu(0, (1500 - i * 100, 900 - i * 60));
            dez.push(ms(t));
        }
    }
    dizer("ler as duas pastas", lista);
    dizer("dar a casa de cada um", assenta);
    dizer("os 200 ícones (com o Windows já quente)", ico);
    dizer("ler o papel de parede (PNG 1920x1080 para 4K)", pap);
    dizer("pintar a tela 4K inteira", tela);
    dizer("pintar um ícone de novo", um);
    dizer("um passo do retângulo de seleção", dez);
}

/// Milissegundos de processador deste processo, contados em ciclos.
fn gasto() -> f64 {
    static POR_MS: std::sync::LazyLock<f64> = std::sync::LazyLock::new(|| unsafe {
        let (c, t) = (std::arch::x86_64::_rdtsc(), Instant::now());
        std::thread::sleep(Duration::from_millis(200));
        (std::arch::x86_64::_rdtsc() - c) as f64 / (t.elapsed().as_secs_f64() * 1e3)
    });
    let por_ms = *POR_MS;
    let mut c = 0;
    unsafe { windows::Win32::System::WindowsProgramming::QueryProcessCycleTime(GetCurrentProcess(), &mut c).unwrap() };
    c as f64 / por_ms
}


unsafe extern "system" fn lisa(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, wp, lp)
}

/// As janelas de verdade, por `scripts/area-separada.py`. Nada é aberto nem mandado para a Lixeira.
#[test]
#[ignore = "só na área de trabalho separada"]
fn a_area_de_verdade() {
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    let r = duzentos("janela");
    let ate = |o_que: &str, f: &dyn Fn(&Area) -> bool| {
        let t = Instant::now();
        while com(|a| f(a)) != Some(true) {
            assert!(t.elapsed() < Duration::from_secs(20), "não aconteceu: {o_que}");
            unsafe { bombear(2) };
        }
        t.elapsed().as_secs_f64() * 1e3
    };
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let t = Instant::now();
        montar(Area::nova(Some(r.pastas()), r.0.join("area.json"))).unwrap();
        ate("aparecer", &|a| a.a_vista);
        eprintln!("aparecer com o papel e os nomes: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        ate("os ícones", &|a| a.esperando.is_empty());
        eprintln!("com todos os ícones: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        let telas = com(|a| a.telas.iter().map(|t| (t.hwnd, t.r)).collect::<Vec<_>>()).unwrap();
        let h = telas[0].0;
        for (h, r) in &telas {
            let mut q = RECT::default();
            GetWindowRect(*h, &mut q).unwrap();
            assert!(q == *r && IsWindowVisible(*h).as_bool() && crate::monitors::is_shell(*h));
            assert_ne!(GetWindowLongW(*h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0, 0, "fora do Alt+Tab e da barra");
        }
        // Atrás de todas, por mais que alguém a puxe.
        let outra = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("outra"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 50, 50, 300, 200, None, None, None, None).unwrap();
        let acima = |a: HWND, b: HWND| {
            let mut x = GetWindow(b, GW_HWNDPREV).unwrap_or_default();
            while !x.0.is_null() && x != a {
                x = GetWindow(x, GW_HWNDPREV).unwrap_or_default();
            }
            x == a
        };
        for _ in 0..3 {
            let _ = SetWindowPos(h, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = BringWindowToTop(h);
            bombear(30);
            assert!(acima(outra, h), "a outra janela continua por cima");
        }
        // Uma `WorkerW` como a do Explorer, de mentira: a nossa fica acima dela e abaixo da outra.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(lisa), lpszClassName: w!("WorkerW"), ..Default::default() });
        let dele = CreateWindowExW(WS_EX_TOOLWINDOW, w!("WorkerW"), w!(""), WS_POPUP | WS_VISIBLE, 0, 0, 800, 600, None, None, None, None).unwrap();
        let _ = SetWindowPos(dele, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let _ = SetWindowPos(outra, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        telas.iter().for_each(|t| ao_fundo(t.0));
        assert!(telas.iter().all(|t| acima(outra, t.0) && acima(t.0, dele)), "entre a do Explorer e as dos programas");
        // Uma de programa embaixo da dele (o meio de um Win+D) não é coberta.
        let _ = SetWindowPos(dele, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        ao_fundo(h);
        assert!(acima(outra, h));
        let _ = DestroyWindow(dele);
        SendMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
        assert!(IsWindow(h).as_bool(), "o Alt+F4 não a fecha");
        let _ = DestroyWindow(outra);

        // Um arquivo que chega, e um que sai.
        let novo = r.0.join("pessoa").join("chegou.txt");
        std::fs::write(&novo, b"x").unwrap();
        let k = motor::chave_de(&novo);
        let ms = ate("o arquivo novo", &|a| a.onde.contains_key(&k));
        std::fs::remove_file(&novo).unwrap();
        let ms2 = ate("o arquivo que saiu", &|a| !a.onde.contains_key(&k));
        eprintln!("arquivo novo na tela em {ms:.0} ms; o que saiu, em {ms2:.0} ms");

        // A vigia que cai volta sozinha, mesmo sem nada ter mudado.
        avisar(PASTA, 1);
        ate("largar a vigia", &|a| a.vigias.is_empty());
        ate("vigiar de novo", &|a| a.vigias.len() == 2);

        // Uma pasta nova já pede o nome, e fica onde se pediu.
        let casa = com(|a| motor::mais_perto(&a.grades, &a.onde.values().copied().collect(), Casa { tela: 0, c: a.grades[0].colunas - 1, l: 1 })).unwrap().unwrap();
        nova_pasta(Some(casa));
        ate("a caixa do nome", &|a| a.edicao.is_some());
        let k = motor::chave_de(&r.0.join("pessoa").join("Nova pasta"));
        assert_eq!(com(|a| a.onde[&k]).unwrap(), casa);
        let caixa = com(|a| a.edicao.as_ref().unwrap().h).unwrap();
        SetWindowTextW(caixa, w!("Minha pasta")).unwrap();
        acabar_edicao(true);
        let k = motor::chave_de(&r.0.join("pessoa").join("Minha pasta"));
        ate("o nome novo", &|a| a.onde.contains_key(&k));
        assert!(com(|a| a.onde[&k] == casa && a.escolhidos.contains(&k)).unwrap(), "a casa e a escolha vão com o nome");
        assert!(r.0.join("pessoa").join("Minha pasta").is_dir());
        // A extensão que não se vê volta sozinha, e o Esc não muda nada.
        let arq = com(|a| a.coisas.iter().find(|c| c.ext == "url").unwrap().clone()).unwrap();
        com(|a| a.escolher(&arq.chave, false, false));
        editar();
        let caixa = com(|a| a.edicao.as_ref().unwrap().h).unwrap();
        SetWindowTextW(caixa, w!("Outro")).unwrap();
        acabar_edicao(false);
        bombear(200);
        assert!(arq.caminho.exists());
        editar();
        let caixa = com(|a| a.edicao.as_ref().unwrap().h).unwrap();
        SetWindowTextW(caixa, w!("Outro")).unwrap();
        acabar_edicao(true);
        let k = motor::chave_de(&arq.caminho.with_file_name("Outro.url"));
        ate("o nome com a extensão", &|a| a.onde.contains_key(&k));

        // O mouse pelas mensagens: um clique num ícone, e o retângulo.
        let (_, p) = com(|a| meio(a, &k)).unwrap();
        let em = |p: (i32, i32)| LPARAM((p.0 & 0xffff) as isize | (p.1 as isize) << 16);
        SendMessageW(h, WM_LBUTTONDOWN, WPARAM(1), em(p));
        SendMessageW(h, WM_LBUTTONUP, WPARAM(0), em(p));
        assert_eq!(com(|a| a.escolhidos.clone()).unwrap(), HashSet::from([k.clone()]));
        for (tecla, quantos) in [(VK_ESCAPE, 0), (VK_HOME, 1)] {
            SendMessageW(h, WM_KEYDOWN, WPARAM(tecla.0 as usize), LPARAM(0));
            assert_eq!(com(|a| a.escolhidos.len()).unwrap(), quantos);
        }
        acertar_altura(true);

        // Parada, não faz nada.
        bombear(1500);
        let regua = |ms: u64| {
            let (g, t) = (gasto(), Instant::now());
            let mut m = MSG::default();
            SetTimer(None, 0, ms as u32, None);
            while GetMessageW(&mut m, None, 0, 0).as_bool() && !(m.message == WM_TIMER && m.hwnd.0.is_null()) {
                DispatchMessageW(&m);
            }
            (gasto() - g) / t.elapsed().as_secs_f64()
        };
        eprintln!("parada por 15 s: {:.3} ms de processador por segundo", regua(15_000));
        desmontar();
        assert!(!IsWindow(h).as_bool());
    }
}

/// Espiar com janelas de verdade: a foto, o texto e um arquivo qualquer, pelas teclas. MATRIX_FOTO=pasta grava.
#[test]
#[ignore = "só na área de trabalho separada"]
fn espiar_de_verdade() {
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    let r = com_arquivos("espiar", &["c.zip"]);
    let pessoa = r.0.join("pessoa");
    papel_de_teste(&r, TV);
    std::fs::copy(r.0.join("papel.png"), pessoa.join("a.png")).unwrap();
    std::fs::write(pessoa.join("b.txt"), "Primeira linha: ação\r\nSegunda linha\r\n".repeat(40)).unwrap();
    std::fs::write(pessoa.join("quebrada.png"), b"isto nao e uma imagem").unwrap();
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        montar(Area::nova(Some(r.pastas()), r.0.join("area.json"))).unwrap();
        let k = |n: &str| motor::chave_de(&pessoa.join(n));
        let t = Instant::now();
        while com(|a| a.a_vista && a.alcanca(&k("a.png"))) != Some(true) {
            assert!(t.elapsed() < Duration::from_secs(20));
            bombear(5);
        }
        let h = com(|a| a.telas[0].hwnd).unwrap();
        let espaco = || SendMessageW(h, WM_KEYDOWN, WPARAM(VK_SPACE.0 as usize), LPARAM(0));
        let mut tamanhos = Vec::new();
        for n in ["a.png", "b.txt", "quebrada.png", "c.zip"] {
            com(|a| a.ir_a(k(n), false, false));
            let t = Instant::now();
            espaco();
            assert!(espiar::aberta(), "{n}");
            let mut foto = None;
            while t.elapsed() < Duration::from_secs(5) {
                foto = espiar::retrato().filter(|f| f.0 > 50);
                if foto.is_some() {
                    break;
                }
                bombear(2);
            }
            let ms = t.elapsed().as_secs_f64() * 1e3;
            bombear(600);
            let foto = foto.and_then(|_| espiar::retrato()).expect(n);
            eprintln!("espiar {n}: {ms:.0} ms, {}x{}", foto.0, foto.1);
            tamanhos.push((foto.0, foto.1));
            if let Some(d) = std::env::var_os("MATRIX_FOTO") {
                std::fs::write(Path::new(&d).join(format!("espiar-{n}.png")), crate::cartuchos_arte::png(foto.0, foto.1, &foto.2)).unwrap();
            }
            espaco();
            assert!(!espiar::aberta(), "o espaço de novo fecha");
        }
        assert_ne!(tamanhos[0], tamanhos[1]);
        // Um som (mudo, de dois segundos) e, com MATRIX_VIDEO=arquivo sem som, um vídeo: quem toca é o Windows.
        let mut onda = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\0\x7d\0\0".to_vec();
        onda.resize(44 + 32_000, 0);
        let n = (onda.len() as u32 - 8).to_le_bytes();
        onda[4..8].copy_from_slice(&n);
        std::fs::write(pessoa.join("som.wav"), onda).unwrap();
        let video = std::env::var_os("MATRIX_VIDEO");
        if let Some(v) = &video {
            std::fs::copy(v, pessoa.join("video.mp4")).unwrap();
        }
        for n in ["som.wav", "video.mp4"].into_iter().take(1 + usize::from(video.is_some())) {
            let t = Instant::now();
            while com(|a| a.alcanca(&k(n))) != Some(true) {
                assert!(t.elapsed() < Duration::from_secs(10), "{n} não chegou");
                bombear(5);
            }
            com(|a| a.ir_a(k(n), false, false));
            espaco();
            bombear(1500);
            let f = espiar::retrato().expect(n);
            eprintln!("espiar {n}: {}x{}, tocando: {}", f.0, f.1, f.3);
            assert!(f.3, "{n} não tocou");
            espaco();
            assert!(!espiar::aberta());
        }
        // As setas trocam de arquivo com ela aberta, e o Esc só fecha ela.
        com(|a| a.ir_a(k("a.png"), false, false));
        espaco();
        for t in [VK_DOWN, VK_UP, VK_RIGHT, VK_LEFT] {
            SendMessageW(h, WM_KEYDOWN, WPARAM(t.0 as usize), LPARAM(0));
        }
        bombear(300);
        assert!(espiar::aberta());
        SendMessageW(h, WM_KEYDOWN, WPARAM(VK_ESCAPE.0 as usize), LPARAM(0));
        assert!(!espiar::aberta() && com(|a| a.escolhidos.len()) == Some(1));
        desmontar();
    }
}

/// O que o Windows faz com um destino, com arquivos de verdade e sem mouse. Nada vai para a Lixeira.
#[test]
#[ignore = "só na área de trabalho separada"]
fn soltar_na_area() {
    use windows::Win32::System::Ole::*;
    use windows::Win32::System::SystemServices::*;
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "rode por scripts/area-separada.py");
    let r = com_arquivos("soltar", &["a.txt", "b.txt"]);
    let pessoa = r.0.join("pessoa");
    let fora = r.0.join("fora");
    std::fs::create_dir_all(pessoa.join("Pasta")).unwrap();
    std::fs::create_dir_all(&fora).unwrap();
    for n in ["um.txt", "dois.txt", "tres.txt"] {
        std::fs::write(fora.join(n), n).unwrap();
    }
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None).unwrap();
        montar(Area::nova(Some(r.pastas()), r.0.join("area.json"))).unwrap();
        let ate = |o_que: &str, f: &dyn Fn(&Area) -> bool| {
            let t = Instant::now();
            while com(|a| f(a)) != Some(true) {
                assert!(t.elapsed() < Duration::from_secs(20), "não aconteceu: {o_que}");
                bombear(2);
            }
        };
        let k = |n: &str| motor::chave_de(&pessoa.join(n));
        ate("os ícones", &|a| a.a_vista && a.onde.contains_key(&k("Pasta")));
        let (h, canto) = com(|a| (a.telas[0].hwnd, a.telas[0].r)).unwrap();
        assert!(RegisterDragDrop(h, &janela::soltar::alvo(h)).is_err(), "a tela já recebe");
        let alvo = janela::soltar::alvo(h);
        let dados = |v: &[PathBuf]| -> IDataObject { crate::arquivos_menu::da_casca(v).unwrap().BindToHandler(None, &BHID_DataObject).unwrap() };
        let ponto = |(x, y): (i32, i32)| POINTL { x: x + canto.left, y: y + canto.top };
        let meio_de = |n: &str| com(|a| meio(a, &k(n)).1).unwrap();
        let botao = MODIFIERKEYS_FLAGS(MK_LBUTTON.0);
        let tudo = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        // Entra, anda e solta; devolve o que se ofereceu em cima e o que se respondeu no fim.
        let soltar = |v: &[PathBuf], p: POINTL, ctrl: bool| {
            let (d, t) = (dados(v), MODIFIERKEYS_FLAGS(botao.0 | if ctrl { MK_CONTROL.0 } else { 0 }));
            let (mut e, mut f) = (tudo, tudo);
            alvo.DragEnter(&d, t, ponto((1, 1)), &mut e).unwrap();
            e = tudo;
            alvo.DragOver(t, p, &mut e).unwrap();
            alvo.Drop(&d, MODIFIERKEYS_FLAGS(t.0 & !MK_LBUTTON.0), p, &mut f).unwrap();
            (e, f)
        };

        // Numa casa livre: move, no mesmo disco, e nasce onde se soltou.
        let casa = com(|a| motor::mais_perto(&a.grades, &a.onde.values().copied().collect(), Casa { tela: 0, c: a.grades[0].colunas - 2, l: 2 })).unwrap().unwrap();
        let livre = com(|a| {
            let g = &a.grades[0];
            (0..canto.right - canto.left).step_by(9).flat_map(|x| (0..canto.bottom - canto.top).step_by(9).map(move |y| (x, y))).find(|(x, y)| g.casa_em(*x as f32, *y as f32) == (casa.c, casa.l) && a.em(0, (*x, *y)).is_none()).unwrap()
        }).unwrap();
        assert_eq!(soltar(&[fora.join("um.txt")], ponto(livre), false), (DROPEFFECT_MOVE, DROPEFFECT_NONE), "movido por nós: quem deu não apaga");
        ate("o que se soltou", &|a| a.onde.contains_key(&k("um.txt")));
        assert_eq!(com(|a| a.onde[&k("um.txt")]).unwrap(), casa);
        assert!(!fora.join("um.txt").exists() && pessoa.join("um.txt").exists());

        // Com o Ctrl copia; em cima de uma pasta, vai para dentro dela.
        assert_eq!(soltar(&[fora.join("dois.txt")], ponto(meio_de("Pasta")), true), (DROPEFFECT_COPY, DROPEFFECT_COPY));
        ate("a cópia", &|_| pessoa.join("Pasta").join("dois.txt").exists());
        assert!(fora.join("dois.txt").exists());

        // Só passar por cima acende a pasta, e sair a apaga. O que já está na área não se move para ela.
        let d = dados(&[fora.join("tres.txt")]);
        let mut e = tudo;
        alvo.DragEnter(&d, botao, ponto(meio_de("Pasta")), &mut e).unwrap();
        assert_eq!((e, com(|a| a.sobre.clone()).unwrap()), (DROPEFFECT_MOVE, Some(k("Pasta"))));
        alvo.DragLeave().unwrap();
        assert_eq!(com(|a| a.sobre.clone()).unwrap(), None);
        assert_eq!(soltar(&[pessoa.join("a.txt")], ponto(livre), false).0, DROPEFFECT_NONE);
        // Uma pasta não entra nela mesma.
        assert_eq!(soltar(&[pessoa.join("Pasta")], ponto(meio_de("Pasta")), false).0, DROPEFFECT_NONE);

        // O que sai daqui: solto numa casa só muda de lugar, e fora das telas os fantasmas somem.
        let (de, era) = (meio_de("b.txt"), com(|a| a.onde[&k("b.txt")]).unwrap());
        com(|a| {
            a.desceu(0, de, false, false);
            a.arrasto.as_mut().unwrap().andou = true;
        });
        janela::soltar::fingir_que_leva(true);
        let d = dados(&[pessoa.join("b.txt")]);
        let mut e = tudo;
        alvo.DragEnter(&d, botao, ponto(de), &mut e).unwrap();
        alvo.DragLeave().unwrap();
        assert_eq!(com(|a| a.arrasto.as_ref().map(|x| x.ate.x)).unwrap(), Some(-32000));
        let baixo = (livre.0, livre.1 + com(|a| a.grades[0].celula.1 as i32).unwrap());
        alvo.DragEnter(&d, botao, ponto(baixo), &mut e).unwrap();
        e = tudo;
        alvo.Drop(&d, MODIFIERKEYS_FLAGS(0), ponto(baixo), &mut e).unwrap();
        assert!(com(|a| a.onde[&k("b.txt")] != era && a.arrasto.is_none()).unwrap() && pessoa.join("b.txt").exists());
        // E numa pasta, entra nela.
        let de = meio_de("b.txt");
        com(|a| {
            a.desceu(0, de, false, false);
            a.arrasto.as_mut().unwrap().andou = true;
        });
        e = tudo;
        alvo.DragEnter(&d, botao, ponto(meio_de("Pasta")), &mut e).unwrap();
        e = tudo;
        alvo.Drop(&d, MODIFIERKEYS_FLAGS(0), ponto(meio_de("Pasta")), &mut e).unwrap();
        janela::soltar::fingir_que_leva(false);
        ate("entrar na pasta", &|a| !a.onde.contains_key(&k("b.txt")));
        assert!(pessoa.join("Pasta").join("b.txt").exists());
        bombear(100);
        desmontar();
    }
}

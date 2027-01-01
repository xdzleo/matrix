//! Nada aqui toca a área de transferência da pessoa: a prova de verdade só roda pelo ssh, na sessão 0, que tem
//! outra.
use super::*;

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}
fn texto(s: &str) -> Copiado {
    unsafe { montar(vec![(TEXTO, utf16(s))]) }.unwrap()
}
/// Um DIB de 32 bits com um degradê e um pouco de ruído, como uma foto da tela.
fn dib(w: i32, h: i32) -> Vec<u8> {
    let cab = BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: h, biPlanes: 1, biBitCount: 32, ..Default::default() };
    let mut v = unsafe { std::slice::from_raw_parts(&cab as *const _ as *const u8, 40) }.to_vec();
    v.reserve((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let janela = (x / 300 + y / 200) % 3 == 0;
            v.extend(if janela { [240, 240, 240, 255] } else { [(x * 255 / w) as u8, (y * 255 / h) as u8, ((x * 7 + y * 13) % 11) as u8, 255] });
        }
    }
    v
}

/// Para as fotos da lista (ver `copiados_vidro`).
pub fn encher() {
    com(|v| {
        for n in 0..9 {
            entrar(v, texto(&format!("Texto copiado número {n}: um parágrafo comprido o bastante para ocupar as duas linhas da lista e ainda sobrar para as reticências & companhia.")));
        }
        entrar(v, unsafe { montar(vec![(DIB, dib(1920, 1080))]) }.unwrap());
        entrar(v, texto("https://exemplo.com.br/uma/pagina"));
    });
}

#[test]
fn a_repetida_sobe_e_a_fixada_nao_sai() {
    let mut v = Vec::new();
    for n in 0..QUANTAS + 5 {
        entrar(&mut v, texto(&format!("cópia {n}")));
        if n == 0 {
            v[0].fixo = true;
        }
    }
    assert_eq!(v.len(), QUANTAS);
    assert!(v[QUANTAS - 1].fixo && v[QUANTAS - 1].mostra.texto == "cópia 0", "a mais velha é a fixada");
    let (id, segunda) = (v[QUANTAS - 1].id, texto("cópia 0"));
    assert_eq!(entrar(&mut v, segunda), id);
    assert!(v.len() == QUANTAS && v[0].fixo && v[0].id == id, "igual a uma guardada: sobe, fixada como estava");
    // Pelo peso também.
    v.iter_mut().for_each(|c| c.peso = PESO / 10);
    podar(&mut v);
    assert!(v.len() == 10 && v[0].id == id);
    v.iter_mut().for_each(|c| c.fixo = true);
    v.iter_mut().for_each(|c| c.peso = PESO);
    podar(&mut v);
    assert_eq!(v.len(), 10, "só fixadas: nenhuma sai");
}

#[test]
fn a_busca_nao_liga_para_acento_nem_ordem() {
    let c = texto("A Ação do Relatório\r\nde VENDAS");
    assert!(c.tem("acao") && c.tem(&simples("VENDAS relatório")) && c.tem("") && !c.tem("compras"));
    let i = unsafe { montar(vec![(DIB, dib(64, 64))]) }.unwrap();
    assert!(i.texto_da_imagem().is_none() && !i.tem("nota"));
    i.lido.set("Nota Fiscal".into()).unwrap();
    assert!(i.tem("nota fiscal") && i.texto_da_imagem() == Some("Nota Fiscal"));
    // Copiada de novo, não é lida de novo.
    let mut v = vec![i];
    entrar(&mut v, unsafe { montar(vec![(DIB, dib(64, 64))]) }.unwrap());
    assert!(v.len() == 1 && v[0].texto_da_imagem() == Some("Nota Fiscal"));
}

/// Desenha um texto e pede ao Windows que o leia. Sem idioma instalado para isso, não há o que provar.
#[test]
fn o_windows_le_o_texto_de_uma_imagem() {
    let (w, h) = (900, 160);
    let b = unsafe {
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut p = std::ptr::null_mut();
        let folha = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut p, None, 0).unwrap();
        let dc = CreateCompatibleDC(None);
        let antes = SelectObject(dc, folha);
        let _ = PatBlt(dc, 0, 0, w, h, WHITENESS);
        let fonte = CreateFontW(-64, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0, w!("Segoe UI"));
        let era = SelectObject(dc, fonte);
        let _ = TextOutW(dc, 20, 30, &"MATRIX 2027 TESTE".encode_utf16().collect::<Vec<_>>());
        let _ = GdiFlush();
        let mut v = std::slice::from_raw_parts(&info.bmiHeader as *const _ as *const u8, 40).to_vec();
        v.extend_from_slice(std::slice::from_raw_parts(p as *const u8, (w * h * 4) as usize));
        SelectObject(dc, era);
        SelectObject(dc, antes);
        let _ = (DeleteObject(fonte), DeleteObject(folha), DeleteDC(dc));
        v
    };
    // Numa thread sem janela, como de verdade.
    let r = std::thread::spawn(move || {
        let t = Instant::now();
        let r = super::texto::leitor().map(|l| super::texto::ler(&l, &b));
        eprintln!("ler uma imagem de {w}x{h}: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
        r
    }).join().unwrap();
    match r {
        None => eprintln!("este Windows não tem leitor de texto"),
        Some(s) => assert!(s.as_deref().is_some_and(|s| s.contains("2027")), "{s:?}"),
    }
}

#[test]
fn o_resumo_de_um_texto() {
    assert_eq!(resumo(&utf16("  um\r\n\r\n\tdois   três ")), ("um dois três".into(), "21 letras".into()));
    assert_eq!(resumo(&utf16(" \n ")).0, "(só espaços)");
    assert_eq!(resumo(&utf16("a")).1, "1 letra");
    let (s, d) = resumo(&utf16(&"palavra ".repeat(20_000)));
    assert!(s.len() < 700 && d == "160.000 letras", "{} {d}", s.len());
    assert_eq!((milhares(999), milhares(1000), milhares(1234567)), ("999".into(), "1.000".into(), "1.234.567".into()));
}

#[test]
fn a_imagem_volta_igual_e_a_estragada_nao_entra() {
    for (w, h) in [(1, 1i32), (640, 360), (301, -77)] {
        let mut b = dib(w, h.abs());
        b[8..12].copy_from_slice(&h.to_le_bytes());
        let c = unsafe { montar(vec![(DIB, b.clone())]) }.unwrap();
        assert!(unsafe { descomprimir(&c.partes[0]) }.unwrap() == b);
        let (mw, mh, p) = c.mostra.mini.as_ref().unwrap();
        assert!(*mw <= MINI.0 as u32 && *mh <= MINI.1 as u32 && p.len() == (mw * mh * 4) as usize);
        assert!(p.chunks_exact(4).all(|p| p[3] == 255));
    }
    let bom = dib(64, 64);
    assert!(medidas(&bom).is_some());
    assert!(medidas(&bom[..bom.len() - 1]).is_none() && medidas(&bom[..20]).is_none() && medidas(&[]).is_none());
    // Medidas mentirosas, de um programa com defeito ou mal-intencionado.
    for (onde, valor) in [(0, 3u32), (0, u32::MAX), (4, 0), (4, u32::MAX), (4, 70_000), (8, i32::MIN as u32), (16, 4), (32, u32::MAX), (14, 7)] {
        let mut b = bom.clone();
        b[onde..onde + 4].copy_from_slice(&valor.to_le_bytes());
        assert!(medidas(&b).is_none(), "{onde} {valor}");
    }
}

/// `ssh ... "<teste>.exe --ignored --exact copiados::testes::a_area_de_verdade --nocapture"`, na sessão 0.
#[test]
#[ignore = "só na sessão 0: usa a área de transferência"]
fn a_area_de_verdade() {
    use crate::vidro_solto::prova::*;
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    unsafe {
        let mut sessao = 9;
        ProcessIdToSessionId(std::process::id(), &mut sessao).unwrap();
        assert_eq!(sessao, 0, "esta área de transferência é da pessoa");
        let i = GetModuleHandleW(None).unwrap();
        let eu = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, HWND_MESSAGE, None, i, None).unwrap();
        let copiar = |v: &[(u32, Vec<u8>)]| {
            let _a = Aberta::nova(eu).expect("a área abre");
            EmptyClipboard().unwrap();
            v.iter().for_each(|(f, b)| por(*f, b).unwrap());
        };
        copiar(&[(TEXTO, utf16("de antes de ligar"))]);
        let antes = memoria();
        assert!(acertar(true) && acertar(true));
        bombear(200);
        assert!(lista().is_empty(), "o que já estava lá não é lido");
        eprintln!("ligado e parado: {:.3} ms de processador por segundo; memória +{:.2} MB", parado(4000), memoria() - antes);
        let topo = |s: &str| lista().first().is_some_and(|c| c.mostra.texto == s);

        let mut v = Vec::new();
        for n in 0..30 {
            let t = Instant::now();
            copiar(&[(TEXTO, utf16(&format!("texto {n}")))]);
            bombear_ate("guardar o texto", || topo(&format!("texto {n}")));
            v.push(t.elapsed().as_secs_f64() * 1e3);
        }
        medida("texto, da cópia até estar guardado (com 40 ms de espera)", v);
        assert_eq!(lista().len(), 30);

        // Os três avisos dos gerenciadores de senha.
        for aviso in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("Clipboard Viewer Ignore"), w!("CanIncludeInClipboardHistory")] {
            copiar(&[(TEXTO, utf16("senha")), (formato(aviso), vec![0; 4])]);
            bombear(250);
            assert!(topo("texto 29") && lista().len() == 30, "a senha entrou");
        }
        copiar(&[(TEXTO, utf16("esta pode")), (formato(w!("CanIncludeInClipboardHistory")), 1u32.to_le_bytes().to_vec())]);
        bombear_ate("a permitida", || topo("esta pode"));

        // Colar uma antiga: ela volta para a área, com os formatos dela, e vai para o alto.
        let html = formato(w!("HTML Format"));
        copiar(&[(TEXTO, utf16("com cores")), (html, b"<b>com cores</b>".to_vec())]);
        bombear_ate("a com cores", || topo("com cores"));
        let id = lista()[0].id;
        copiar(&[(TEXTO, utf16("outra"))]);
        bombear_ate("a outra", || topo("outra"));
        let quantas = lista().len();
        colar(id, 0);
        bombear_ate("subir", || topo("com cores"));
        bombear(200);
        {
            let _a = Aberta::nova(eu).unwrap();
            assert_eq!(bytes(TEXTO, 1 << 20).unwrap()[..20], utf16("com cores")[..20]);
            assert_eq!(bytes(html, 1 << 20).unwrap()[..16], b"<b>com cores</b>"[..]);
        }
        assert_eq!(lista().len(), quantas, "a que se colou não entra de novo");
        // Apagada, sai também da área de transferência.
        apagar(id);
        bombear_ate("esvaziar", || !ha(TEXTO));
        // Fixada, fica quando se apaga tudo; na segunda vez, vai também.
        let fixa = lista()[3].id;
        assert!(fixar(fixa));
        apagar_tudo();
        assert_eq!(lista().iter().map(|c| c.id).collect::<Vec<_>>(), [fixa]);
        apagar_tudo();
        assert!(lista().is_empty());

        // Uma foto da tela em 4K.
        let foto = dib(3840, 2160);
        let vazio = memoria();
        let mut v = Vec::new();
        let mut v_id = 0;
        for n in 0..8u8 {
            let mut f = foto.clone();
            f[60] = n;
            copiar(&[(DIB, f)]);
            let t = Instant::now();
            let de = v_id;
            bombear_ate("guardar a imagem", || lista().first().is_some_and(|c| c.id != de));
            v_id = lista()[0].id;
            v.push(t.elapsed().as_secs_f64() * 1e3);
        }
        medida("imagem 4K, até estar guardada (com 40 ms de espera)", v);
        drop(foto);
        let pesos: Vec<usize> = lista().iter().map(|c| c.peso).collect();
        copiar(&[(TEXTO, utf16("fim"))]);
        bombear_ate("o fim", || topo("fim"));
        eprintln!("{} imagens 4K guardadas, de 8 ({} MB cruas): {:.1} MB; memória {:+.1} MB", pesos.len(), pesos.len() * 3840 * 2160 * 4 >> 20, pesos.iter().sum::<usize>() as f64 / 1048576., memoria() - vazio);
        assert!(pesos.iter().sum::<usize>() <= PESO);

        // Desligado, não ouve e não guarda nada.
        acertar(false);
        assert!(lista().is_empty());
        copiar(&[(TEXTO, utf16("depois"))]);
        bombear(300);
        assert!(lista().is_empty());
        eprintln!("desligado: memória {:+.1} MB", memoria() - antes);
        let _ = DestroyWindow(eu);
    }
}

/// Outro programa copiando: o filho da prova de baixo.
#[test]
#[ignore = "é o filho de a_memoria_de_uma_imagem"]
fn copia_de_fora() {
    let Ok(n) = std::env::var("MATRIX_COPIA") else { return };
    unsafe {
        let i = GetModuleHandleW(None).unwrap();
        let eu = CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, HWND_MESSAGE, None, i, None).unwrap();
        let _a = Aberta::nova(eu).unwrap();
        EmptyClipboard().unwrap();
        if n == "texto" { por(TEXTO, &utf16("de fora")) } else { por(DIB, &dib(3840, 2160)) }.unwrap();
    }
}

/// Uma imagem 4K copiada por outro programa: aqui só pode ficar o que foi guardado, comprimido.
#[test]
#[ignore = "só na sessão 0: usa a área de transferência"]
fn a_memoria_de_uma_imagem() {
    use crate::vidro_solto::prova::*;
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let de_fora = |o_que: &str| {
        let f = std::process::Command::new(std::env::current_exe().unwrap()).args(["--ignored", "--exact", "copiados::testes::copia_de_fora"]).env("MATRIX_COPIA", o_que).output().unwrap();
        assert!(f.status.success());
    };
    unsafe {
        let mut sessao = 9;
        ProcessIdToSessionId(std::process::id(), &mut sessao).unwrap();
        assert_eq!(sessao, 0, "esta área de transferência é da pessoa");
        assert!(acertar(true));
        de_fora("texto");
        bombear_ate("o texto", || lista().len() == 1);
        bombear(500);
        let antes = memoria();
        de_fora("imagem");
        bombear_ate("a imagem", || lista().len() == 2);
        bombear(1000);
        let peso = lista()[0].peso as f64 / 1048576.;
        let sobra = memoria() - antes - peso;
        eprintln!("imagem 4K de outro programa: guardada {peso:.1} MB; além dela {sobra:+.1} MB");
        let id = lista()[0].id;
        de_fora("texto");
        bombear_ate("o texto de novo", || lista()[0].mostra.mini.is_none());
        bombear(500);
        eprintln!("depois de um texto: {:+.1} MB", memoria() - antes - peso);
        colar(id, 0);
        bombear_ate("a imagem de volta", || lista()[0].id == id && ha(DIB));
        bombear(1000);
        eprintln!("colada de novo: {:+.1} MB", memoria() - antes - peso);
        acertar(false);
        bombear(500);
        eprintln!("desligado: {:+.1} MB", memoria() - antes);
        assert!(sobra < 4., "ficou a imagem crua");
    }
}

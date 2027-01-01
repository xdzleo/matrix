//! O catálogo guardado é o montado, ou não é usado. Ver `catalogo_guardado.rs`.
use super::*;
use crate::catalogo_guardado::{self as guardado, Fonte};
use std::io::Write;
use std::sync::Arc;

struct Pasta(PathBuf);
impl Drop for Pasta { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

/// Uma pasta da Vitrine com tudo de que o catálogo depende.
fn pasta(nome: &str) -> (Pasta, Catalogue) {
    let raiz = std::env::temp_dir().join(format!("vitrine-guardado-{nome}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&raiz);
    let c = Catalogue::at(raiz.clone());
    let um = |titulo: &str, uri: String, plataforma: &str, data: &str| serde_json::json!({"title": titulo, "uris": [uri], "platform": plataforma, "uploadDate": data, "fileSize": "1,5 GB"});
    let magnetico = |n: usize| format!("magnet:?xt=urn:btih:{n:040x}&dn=x&tr=udp://a.exemplo:80");
    let a: Vec<_> = (0..9000).map(|i| um(&format!("Jogo Número {} v1.{i} [Repack]", i / 2), magnetico(i), "", "2024-01-02T03:04:05.678Z")).collect();
    let b = [um("Corrida Azul", "https://gofile.io/d/abc".into(), "ps2", "ontem"), um("Blue Race (Japan)", magnetico(7), "ps2", ""), um("Torre Ação [NUP]", magnetico(8), "ns2", ""),
        um("Achado na Loja", magnetico(9), "", ""), um("Só na Caixa", magnetico(10), "", ""), serde_json::json!({"title": "Sem endereço", "uris": []})];
    std::fs::write(c.list_path(), "https://um.exemplo/a.json\n# desligada\nhttps://dois.exemplo/b.json\nhttps://nunca.exemplo/veio.json\n").unwrap();
    c.store("https://um.exemplo/a.json", &serde_json::to_vec(&serde_json::json!({"name": "Fonte Um", "downloads": a})).unwrap()).unwrap();
    c.store("https://dois.exemplo/b.json", &serde_json::to_vec(&serde_json::json!({"name": "Fonte Dois", "downloads": b})).unwrap()).unwrap();
    c.record("https://nunca.exemplo/veio.json", Some(CHALLENGE));
    std::fs::write(crate::steam::Index::cache_path(&raiz), r#"{"applist":{"apps":[{"appid":10,"name":"Jogo Número 3"},{"appid":20,"name":"Corrida Azul"}]}}"#).unwrap();
    std::fs::write(caminho_das_buscas(&raiz), r#"{"Achado na Loja":[30,"Achado na Loja"],"Nada":[0,"",2]}"#).unwrap();
    std::fs::write(crate::launchbox::index_path(&raiz), "sonacaixa\tcaixa.jpg\n").unwrap();
    std::fs::write(crate::launchbox::consoles_path(&raiz), "Sony Playstation 2\tcorridaazul\tazul.jpg\nSony Playstation 2\tbluerace\tazul.jpg\n").unwrap();
    std::fs::write(crate::launchbox::switch2_path(&raiz), "outro\toutro.jpg\n").unwrap();
    std::fs::write(raiz.join("capas-switch2.json"), r#"{"Torre Ação":"https://x/torre.jpg"}"#).unwrap();
    (Pasta(raiz), c)
}

fn indice(c: &Catalogue) -> crate::steam::Index {
    let mut i = crate::steam::Index::parse(&std::fs::read(crate::steam::Index::cache_path(c.root())).unwrap()).unwrap();
    aprender_buscas(&mut i, c.root());
    i.origem = guardado::da_steam(c.root());
    i
}

/// Campo a campo, opção por opção.
fn iguais(a: &[Entry], b: &[Entry]) {
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(b) {
        let Entry { title, cover_url, options, appid, platform, juntado } = x;
        assert_eq!((title, cover_url, appid, platform, juntado, options.len()), (&y.title, &y.cover_url, &y.appid, &y.platform, &y.juntado, y.options.len()));
        for (o, p) in options.iter().zip(y.options.iter()) {
            assert_eq!((o.source_name, o.title, o.file_size, o.platform, o.uri(), o.upload_date()), (p.source_name, p.title, p.file_size, p.platform, p.uri(), p.upload_date()));
        }
    }
}

fn tela() -> Arc<Shared> {
    Arc::new(Shared { mudou: Default::default(), version: Default::default(), snapshot: Default::default() })
}

fn esperar(quer: impl Fn() -> bool) { for _ in 0..200 { if quer() { return; } std::thread::sleep(std::time::Duration::from_millis(50)); } panic!("não veio"); }

/// O que a tela recebe é o mesmo pelos dois caminhos: cartões, linhas das fontes, avisos e o preparo.
#[test]
fn a_tela_recebe_o_mesmo_pelos_dois_caminhos() {
    let (_p, c) = pasta("tela");
    let (montada, guardada) = (tela(), tela());
    assert!(publicar_guardado(&guardada, &c).is_none(), "sem arquivo, nada");
    publish_cached(&montada, &c, Some(&indice(&c)));
    esperar(|| guardado::caminho(c.root()).is_file());
    assert!(publicar_guardado(&guardada, &c).is_some());
    let (a, b) = (montada.snapshot.lock().unwrap().clone(), guardada.snapshot.lock().unwrap().clone());
    iguais(&a.titles, &b.titles);
    assert_eq!(a.titles.iter().filter(|e| e.juntado).count(), 1, "os dois nomes do mesmo jogo de PS2");
    assert!(a.titles.iter().any(|e| e.appid == 30) && a.titles.iter().any(|e| e.cover_url == "https://x/torre.jpg"));
    assert_eq!((a.status, a.protected.clone(), format!("{:?}", a.rows)), (b.status, b.protected, format!("{:?}", b.rows)));
    assert_eq!((a.rows.len(), a.rows[2].cached, a.protected.len()), (3, false, 1));
    let (x, y) = (a.pronto.tirar().unwrap(), b.pronto.tirar().unwrap());
    for e in a.titles.iter() { assert_eq!(x.posicao(&e.uri()), y.posicao(&e.uri())); }
    let (x, y) = (x.peca.unwrap(), y.peca.unwrap());
    assert_eq!((x.ordem, x.capas, x.lib.len()), (y.ordem, y.capas, y.lib.len()));
    // Sem nenhum jogo, o arquivo velho não fica ocupando o disco.
    std::fs::write(c.list_path(), "").unwrap();
    publish_cached(&montada, &c, None);
    assert!(!guardado::caminho(c.root()).exists());
}

/// Cada coisa de que o catálogo depende, mudada sozinha: o arquivo velho não é aceito.
#[test]
fn qualquer_mudanca_recusa_o_guardado() {
    let (_p, c) = pasta("marca");
    let raiz = c.root().to_path_buf();
    let (fontes, titulos, inteiro) = montar(&c, Some(&indice(&c)));
    assert!(inteiro);
    let marca = guardado::de_agora(&c).unwrap();
    guardado::gravar(&raiz, &marca, &fontes, &titulos).unwrap();
    let serve = || guardado::ler(&raiz, &guardado::de_agora(&c).unwrap_or_default()).is_some();
    assert!(serve());
    let arquivos = [c.cache_path("https://um.exemplo/a.json"), c.cache_path("https://dois.exemplo/b.json"), crate::steam::Index::cache_path(&raiz), crate::launchbox::index_path(&raiz),
        crate::launchbox::consoles_path(&raiz), crate::launchbox::switch2_path(&raiz), raiz.join("capas-switch2.json")];
    for a in &arquivos {
        let (antes, data) = (std::fs::read(a).unwrap(), a.metadata().unwrap().modified().unwrap());
        let datar = |quando| std::fs::File::options().write(true).open(a).unwrap().set_modified(quando).unwrap();
        // Só a data, com o mesmo tamanho.
        datar(data + std::time::Duration::from_micros(1));
        assert!(!serve(), "data de {a:?}");
        // Só o tamanho, com a mesma data.
        std::fs::write(a, [&antes[..], b" "].concat()).unwrap();
        datar(data);
        assert!(!serve(), "tamanho de {a:?}");
        std::fs::remove_file(a).unwrap();
        assert!(!serve(), "falta de {a:?}");
        std::fs::write(a, &antes).unwrap();
        datar(data);
        assert!(serve(), "{a:?} de volta");
    }
    // Existe e ninguém consegue ler: não é "não existe".
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _preso = std::fs::File::options().read(true).share_mode(0).open(&arquivos[0]).unwrap();
        assert!(guardado::de_agora(&c).is_none());
    }
    // As buscas valem pelo que acharam: um "não achei" a mais não muda jogo nenhum.
    let buscas = std::fs::read(caminho_das_buscas(&raiz)).unwrap();
    std::fs::write(caminho_das_buscas(&raiz), r#"{"Achado na Loja":[30,"Achado na Loja"],"Nada":[0,"",2],"Mais um":[0,"",2]}"#).unwrap();
    assert!(serve());
    for outra in [r#"{"Achado na Loja":[31,"Achado na Loja"]}"#, r#"{"Achado na Loja":[30,"Outro"]}"#, r#"{"Achado":[30,"Achado na Loja"]}"#, "{}", "cortado"] {
        std::fs::write(caminho_das_buscas(&raiz), outra).unwrap();
        assert!(!serve(), "{outra}");
    }
    std::fs::write(caminho_das_buscas(&raiz), buscas).unwrap();
    // A lista das fontes: uma a menos, e a ordem, que decide a primeira opção do cartão.
    let lista = std::fs::read(c.list_path()).unwrap();
    for outra in ["https://um.exemplo/a.json\n", "https://dois.exemplo/b.json\nhttps://um.exemplo/a.json\nhttps://nunca.exemplo/veio.json\n"] {
        std::fs::write(c.list_path(), outra).unwrap();
        assert!(!serve(), "{outra}");
    }
    std::fs::write(c.list_path(), lista).unwrap();
    assert!(serve());
    // Outro formato, outras regras de nome, outra versão, outro executável.
    let (programa, steam) = (guardado::programa().unwrap(), guardado::da_steam(&raiz).unwrap());
    let partes: Vec<&str> = programa.split(' ').collect();
    assert_eq!(partes.len(), 6);
    for n in 0..partes.len() {
        let mut outro: Vec<String> = partes.iter().map(|p| p.to_string()).collect();
        outro[n].push('1');
        assert!(guardado::ler(&raiz, &guardado::marca(&c, &outro.join(" "), &steam).unwrap().texto).is_none(), "parte {n} do programa");
    }
    assert!(serve(), "recusar pela marca não apaga nem estraga");
}

/// Aprendeu um jogo com o programa aberto: a montagem de agora pode não ser a de uma abertura nova.
#[test]
fn o_indice_mexido_nao_e_guardado() {
    let (_p, c) = pasta("mexido");
    let mut i = indice(&c);
    assert!(i.origem.is_some());
    i.aprender("Corrida Azul", 99, "Corrida Azul");
    assert!(i.origem.is_none());
    publish_cached(&tela(), &c, Some(&i));
    std::thread::sleep(std::time::Duration::from_millis(3000));
    assert!(!guardado::caminho(c.root()).exists());
}

/// Cortado em qualquer lugar, com um byte trocado em qualquer lugar, ou com sobra: nada, e sai do caminho.
#[test]
fn estragado_volta_ao_caminho_de_sempre() {
    let (_p, c) = pasta("estragado");
    let (fontes, titulos, _) = montar(&c, Some(&indice(&c)));
    let marca = guardado::de_agora(&c).unwrap();
    let arq = guardado::caminho(c.root());
    guardado::gravar(c.root(), &marca, &fontes, &titulos).unwrap();
    let bom = std::fs::read(&arq).unwrap();
    let recusa = |b: &[u8], o_que: String| { std::fs::write(&arq, b).unwrap(); assert!(guardado::ler(c.root(), &marca).is_none(), "{o_que}"); };
    let n = bom.len();
    let lugares: Vec<usize> = (0..60).chain((0..200).map(|i| i * (n - 1) / 199)).chain(n - 40..n).collect();
    for &em in &lugares {
        recusa(&bom[..em], format!("cortado em {em}"));
        let mut b = bom.clone();
        b[em] ^= 1 << (em % 8);
        recusa(&b, format!("byte {em} trocado"));
        // O que a falta de luz costuma deixar: o tamanho certo e zeros do meio em diante.
        b.copy_from_slice(&bom);
        if b[em..].iter().any(|x| *x != 0) { b[em..].fill(0); recusa(&b, format!("zeros de {em}")); }
    }
    recusa(&[&bom[..], b"x"].concat(), "sobra".into());
    assert!(!arq.exists(), "o estragado com a marca certa sai, para ser escrito de novo");
    std::fs::write(&arq, &bom).unwrap();
    let (f, t) = guardado::ler(c.root(), &marca).unwrap();
    assert_eq!(f, fontes);
    iguais(&t, &titulos);
}

/// Depois de o Matrix se atualizar, o de antes aparece na hora, e a marca manda montar o novo.
#[test]
fn o_de_antes_da_atualizacao_aparece_e_e_trocado() {
    let (_p, c) = pasta("atualizou");
    let (fontes, titulos, _) = montar(&c, Some(&indice(&c)));
    let agora = guardado::de_agora(&c).unwrap();
    // A mesma marca, feita por um executável de outra versão, tamanho e data.
    let (programa, resto) = agora.split_once('\n').unwrap();
    let p: Vec<&str> = programa.split(' ').collect();
    assert_eq!(p.len(), 7, "{programa}");
    let antes = format!("{} 0.0.1 123 456\n{resto}", p[..4].join(" "));
    guardado::gravar(c.root(), &antes, &fontes, &titulos).unwrap();
    assert!(guardado::ler(c.root(), &agora).is_none());
    let na_tela = tela();
    assert_eq!(publicar_guardado(&na_tela, &c).as_ref(), Some(&antes), "a marca devolvida não é a de agora: o novo é montado");
    iguais(&na_tela.snapshot.lock().unwrap().titles, &titulos);
    // O novo toma o lugar dele.
    guardado::gravar(c.root(), &agora, &fontes, &titulos).unwrap();
    assert_eq!(publicar_guardado(&tela(), &c).as_ref(), Some(&agora));
    // Outro formato, outras regras, outra escrita, ou outra coisa no disco: não aparece.
    let trocada = |i: usize| { let mut q = p.clone(); q[i] = "9999"; format!("{}\n{resto}", q.join(" ")) };
    for (marca, o_que) in [(trocada(1), "formato"), (trocada(2), "regras"), (trocada(3), "escrita"), (format!("{programa}\n{resto}x"), "fontes"), (String::new(), "vazia"), (format!("{} 1\n{resto}", p[..4].join(" ")), "torta")] {
        guardado::gravar(c.root(), &marca, &fontes, &titulos).unwrap();
        assert!(publicar_guardado(&tela(), &c).is_none(), "{o_que}");
    }
    // Estragado no meio, também não.
    guardado::gravar(c.root(), &antes, &fontes, &titulos).unwrap();
    let mut b = std::fs::read(guardado::caminho(c.root())).unwrap();
    let meio = b.len() * 2 / 3;
    b[meio] ^= 1;
    std::fs::write(guardado::caminho(c.root()), b).unwrap();
    assert!(publicar_guardado(&tela(), &c).is_none());
}

/// Disco cheio: a escrita para no meio, o de antes continua valendo e nada fica pelo caminho.
#[test]
fn disco_cheio_nao_estraga_o_de_antes() {
    struct Cheio(usize);
    impl Write for Cheio {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { if self.0 < b.len() { return Err(std::io::ErrorKind::StorageFull.into()); } self.0 -= b.len(); Ok(b.len()) }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }
    let (_p, c) = pasta("cheio");
    let (fontes, titulos, _) = montar(&c, Some(&indice(&c)));
    let marca = guardado::de_agora(&c).unwrap();
    guardado::gravar(c.root(), &marca, &fontes, &titulos).unwrap();
    let n = guardado::caminho(c.root()).metadata().unwrap().len() as usize;
    for cabe in [0, 7, 100, n / 2, n - 1] { assert_eq!(guardado::escrever(Cheio(cabe), &marca, &fontes, &titulos).unwrap_err().kind(), std::io::ErrorKind::StorageFull); }
    assert!(guardado::escrever(Cheio(n), &marca, &fontes, &titulos).is_ok());
    // Não deu para trocar: o rascunho sai.
    let _aberto = { use std::os::windows::fs::OpenOptionsExt; std::fs::File::options().read(true).share_mode(1).open(guardado::caminho(c.root())).unwrap() };
    assert!(guardado::gravar(c.root(), "outra", &fontes, &titulos).is_err());
    assert!(!guardado::caminho(c.root()).with_extension("parcial").exists());
    assert!(guardado::ler(c.root(), &marca).is_some());
}

/// O processo morto no meio da gravação, muitas vezes: o arquivo é um dos dois inteiros, ou nenhum.
#[test]
fn morto_no_meio_fica_um_inteiro() {
    let (_p, c) = pasta("morto");
    let (fontes, titulos, _) = montar(&c, Some(&indice(&c)));
    let (mut achou, mut no_meio) = (0, 0);
    for n in 0..24u64 {
        let mut f = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "sources::guardado_testes::gravar_sem_parar", "--ignored"]).env("MATRIX_GUARDADO", c.root())
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        esperar(|| c.root().join("comecou").exists());
        std::thread::sleep(std::time::Duration::from_millis(n * 7 % 90));
        f.kill().unwrap();
        f.wait().unwrap();
        let _ = std::fs::remove_file(c.root().join("comecou"));
        no_meio += guardado::caminho(c.root()).with_extension("parcial").exists() as u32;
        let marcas = ["par", "ímpar"].map(|m| guardado::ler(c.root(), m));
        if let Some((f, t)) = marcas.into_iter().flatten().next() { achou += 1; assert_eq!(f, fontes); iguais(&t, &titulos); }
        else { assert!(!guardado::caminho(c.root()).exists(), "ficou um arquivo que ninguém lê"); }
    }
    println!("morto 24 vezes: {no_meio} com a gravação pela metade, {achou} com um arquivo inteiro");
    assert!(no_meio > 0 && achou > 0);
    // O rascunho que sobrou não atrapalha a gravação seguinte.
    guardado::gravar(c.root(), "nova", &fontes, &titulos).unwrap();
    assert!(guardado::ler(c.root(), "nova").is_some());
}

#[test]
#[ignore = "é o filho de `morto_no_meio_fica_um_inteiro`"]
fn gravar_sem_parar() {
    let Some(raiz) = std::env::var_os("MATRIX_GUARDADO") else { return };
    let c = Catalogue::at(raiz.into());
    let (fontes, titulos, _) = montar(&c, Some(&indice(&c)));
    std::fs::write(c.root().join("comecou"), "").unwrap();
    // Com fim: se o pai cair antes de matar, o filho não fica para sempre.
    for n in 0..500 { let _ = guardado::gravar(c.root(), ["par", "ímpar"][n % 2], &fontes, &titulos); }
}

/// Com os dados de verdade: `VITRINE_PERFIL` é uma CÓPIA da pasta da Vitrine (o arquivo é escrito nela).
#[test]
#[ignore = "VITRINE_PERFIL"]
fn com_os_dados_de_verdade_volta_igual() {
    let c = Catalogue::at(std::env::var_os("VITRINE_PERFIL").expect("VITRINE_PERFIL").into());
    let (fontes, titulos, inteiro) = montar(&c, Some(&indice(&c)));
    let marca = guardado::de_agora(&c).unwrap();
    assert!(inteiro);
    guardado::gravar(c.root(), &marca, &fontes, &titulos).unwrap();
    let (f, t) = guardado::ler(c.root(), &marca).unwrap();
    assert_eq!(f, fontes);
    iguais(&t, &titulos);
    iguais(&t, &do_disco(c.root()));
    // Os dois caminhos da abertura, um depois do outro, com o disco já lido nos dois.
    // Logo depois de uma atualização: até os jogos estarem na tela, sem e com o de antes.
    let (programa, resto) = marca.split_once('\n').unwrap();
    let antes = format!("{} 0.0.1 1 1\n{resto}", programa.split(' ').take(4).collect::<Vec<_>>().join(" "));
    for _ in 0..3 {
        guardado::gravar(c.root(), &antes, &fontes, &titulos).unwrap();
        let t = std::time::Instant::now();
        publicar_guardado(&tela(), &c).unwrap();
        let agora = t.elapsed().as_secs_f64() * 1e3;
        let (t, x) = (std::time::Instant::now(), tela());
        let (f, t2, _) = montar(&c, Some(&indice(&c)));
        entregar(&x, &c, f, std::sync::Arc::new(t2));
        let era = t.elapsed().as_secs_f64() * 1e3;
        println!("MEDIDA depois de atualizar, até os jogos na tela: antes {era:.0} ms, agora {agora:.0} ms, {:.0}x", era / agora);
    }
    guardado::gravar(c.root(), &marca, &fontes, &titulos).unwrap();
    let (mut montando, mut lendo, mut pronto) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..5 {
        let t = std::time::Instant::now();
        drop(montar(&c, Some(&indice(&c))));
        montando.push(t.elapsed().as_millis());
        let t = std::time::Instant::now();
        let (_, lidos) = guardado::ler(c.root(), &guardado::de_agora(&c).unwrap()).unwrap();
        lendo.push(t.elapsed().as_millis());
        let t = std::time::Instant::now();
        drop(crate::catalogo_pronto::Pronto::novo(std::sync::Arc::new(lidos)));
        pronto.push(t.elapsed().as_millis());
    }
    println!("montar das fontes {montando:?} ms; ler o guardado {lendo:?} ms; preparar para a tela {pronto:?} ms");
    println!("{} cartões e {} opções iguais; {} bytes em disco", t.len(), t.iter().map(|e| e.options.len()).sum::<usize>(), guardado::caminho(c.root()).metadata().unwrap().len());
}

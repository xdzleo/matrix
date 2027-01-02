use super::*;
use std::path::PathBuf;

fn raiz(nome: &str) -> PathBuf {
    let r = std::env::temp_dir().join(format!("vitrine-prontas-{nome}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&r);
    std::fs::create_dir_all(r.join("detalhes-v3")).unwrap();
    r
}
fn por(r: &Path, id: u32, nome: &str) {
    let f = GameInfo { appid: id, name: nome.into(), description: "texto ".repeat(id as usize % 40), screenshots: vec![format!("https://x/{id}.jpg")], ..Default::default() };
    std::fs::write(r.join("detalhes-v3").join(format!("{id}.json")), serde_json::to_vec(&f).unwrap()).unwrap();
}
/// Como era: cada arquivo aberto e interpretado.
fn do_jeito_antigo(r: &Path, tem_arte: impl Fn(u32) -> bool) -> HashMap<u32, GameInfo> {
    std::fs::read_dir(r.join("detalhes-v3")).unwrap().flatten().filter_map(|e| {
        let mut f: GameInfo = serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?;
        f.hero = tem_arte(f.appid);
        Some((f.appid, f))
    }).collect()
}
fn iguais(g: &Guardadas, certas: &HashMap<u32, GameInfo>) {
    assert_eq!(g.len(), certas.len());
    for (id, f) in certas { assert_eq!(g.abrir(*id).as_ref(), Some(f), "{id}"); }
}

#[test]
fn a_segunda_abertura_so_le_o_que_mudou() {
    let r = raiz("muda");
    for id in 1..=900 { por(&r, id, &format!("Jogo {id}")); }
    std::fs::write(r.join("detalhes-v3").join("5000.json"), "{cortado").unwrap();
    std::fs::write(r.join("detalhes-v3").join("sem-ficha.txt"), "9\n").unwrap();
    let arte = |id: u32| id % 3 == 0;
    let (g, n) = ler_com(&r, Some("m"), arte);
    assert_eq!(n, 901);
    iguais(&g, &do_jeito_antigo(&r, arte));
    let (g, n) = ler_com(&r, Some("m"), arte);
    assert_eq!(n, 0, "nem a cortada é tentada de novo");
    iguais(&g, &do_jeito_antigo(&r, arte));
    // Uma arte que chegou e outra que saiu, sem a ficha mudar.
    let outra = |id: u32| id % 2 == 0;
    iguais(&ler_com(&r, Some("m"), outra).0, &do_jeito_antigo(&r, outra));
    // Mudou, nasceu, sumiu, e a cortada ficou boa.
    por(&r, 7, "Outro nome, de outro tamanho");
    por(&r, 2000, "Nova");
    por(&r, 5000, "Agora inteira");
    std::fs::remove_file(r.join("detalhes-v3").join("8.json")).unwrap();
    let antes = std::fs::read(r.join("fichas-prontas.bin")).unwrap();
    let (g, n) = ler_com(&r, Some("m"), arte);
    assert_eq!(n, 3);
    iguais(&g, &do_jeito_antigo(&r, arte));
    assert!(std::fs::read(r.join("fichas-prontas.bin")).unwrap() == antes, "por três não se grava tudo de novo");
    for id in 3000..3500 { por(&r, id, "Muitas"); }
    assert_eq!((ler_com(&r, Some("m"), arte).1, ler_com(&r, Some("m"), arte).1), (503, 0));
    iguais(&ler_com(&r, Some("m"), arte).0, &do_jeito_antigo(&r, arte));
    let _ = std::fs::remove_dir_all(&r);
}

#[test]
fn estragado_ou_de_outro_programa_vale_como_nenhum() {
    let r = raiz("estragado");
    for id in 1..=50 { por(&r, id, &format!("Jogo {id}")); }
    let certas = do_jeito_antigo(&r, |_| false);
    ler_com(&r, Some("m"), |_| false);
    let a = r.join("fichas-prontas.bin");
    let bom = std::fs::read(&a).unwrap();
    assert!(abrir(&a, "m").is_some() && abrir(&a, "outro").is_none());
    for n in 0..bom.len() {
        std::fs::write(&a, &bom[..n]).unwrap();
        assert!(abrir(&a, "m").is_none(), "cortado em {n}");
        let mut b = bom.clone();
        b[n] ^= 0x40;
        std::fs::write(&a, &b).unwrap();
        assert!(abrir(&a, "m").is_none(), "byte {n} trocado");
        if n % 97 == 0 { iguais(&ler_com(&r, None, |_| false).0, &certas); }
    }
    std::fs::write(&a, [&bom[..], b"sobra"].concat()).unwrap();
    assert!(abrir(&a, "m").is_none());
    // Com o estragado no lugar, tudo é lido das fichas.
    let (g, n) = ler_com(&r, Some("m"), |_| false);
    assert_eq!(n, 50);
    iguais(&g, &certas);
    let _ = std::fs::remove_dir_all(&r);
}

/// Campo novo, ou com outro tipo, mora em `game_info.rs`, que entra na conta. Esta é a garantia de que a definição não
/// volta para um arquivo que ninguém confere, e de que a versão do programa ficou de fora.
#[test]
fn a_marca_e_do_jeito_de_guardar() {
    assert!(include_str!("game_info.rs").contains("pub struct GameInfo {"));
    assert!(!include_str!("sources.rs").contains("struct GameInfo"));
    assert_eq!(marca(), format!("fichas prontas {FORMATO} {JEITO:016x}"));
    let r = raiz("atualizou");
    for id in 1..=50 { por(&r, id, &format!("Jogo {id}")); }
    ler(&r, |_| false);
    let (g, n) = ler_com(&r, Some(&marca()), |_| false);
    assert_eq!(n, 0);
    iguais(&g, &do_jeito_antigo(&r, |_| false));
    let _ = std::fs::remove_dir_all(&r);
}

/// Só lê a pasta dada; o arquivo pronto vai para uma pasta temporária, com um atalho para ela.
#[test]
#[ignore = "medição: MATRIX_FICHAS com a pasta das fichas"]
fn medir_a_abertura() {
    let pasta = PathBuf::from(std::env::var_os("MATRIX_FICHAS").expect("a pasta das fichas"));
    let r = raiz("medida");
    std::fs::remove_dir(r.join("detalhes-v3")).unwrap();
    // Uma junção de pastas: nada é copiado, e apagá-la não toca no que há do outro lado.
    assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(r.join("detalhes-v3")).arg(&pasta).output().unwrap().status.success());
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1e3;
    let arte = |id: u32| id % 3 == 0;
    let t = std::time::Instant::now();
    let (_, n) = ler_com(&r, Some("m"), arte);
    println!("MEDIDA primeira vez, com a gravação: {:.0} ms, {n} abertas, arquivo de {:.1} MB", ms(t), std::fs::metadata(r.join("fichas-prontas.bin")).unwrap().len() as f64 / 1048576.);
    for _ in 0..5 {
        let t = std::time::Instant::now();
        let (velho, _) = ler_com(&r, None, arte);
        let antes = ms(t);
        let t = std::time::Instant::now();
        let (novo, n) = ler_com(&r, Some("m"), arte);
        let agora = ms(t);
        println!("MEDIDA {} fichas: antes {antes:.0} ms, agora {agora:.1} ms ({n} abertas), {:.0}x", novo.len(), antes / agora);
        assert_eq!(velho.len(), novo.len());
    }
    let (velho, novo) = (ler_com(&r, None, arte).0, ler_com(&r, Some("m"), arte).0);
    for id in velho.ids() { assert!(velho.abrir(id) == novo.abrir(id), "{id}"); }
    std::fs::remove_dir(r.join("detalhes-v3")).unwrap();
    let _ = std::fs::remove_dir_all(&r);
}

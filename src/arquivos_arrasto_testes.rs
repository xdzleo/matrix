use super::*;

#[test]
fn soltar_faz_como_o_explorer() {
    let v = |s: &[&str]| s.iter().map(PathBuf::from).collect::<Vec<_>>();
    let tudo = COPIAR | MOVER;
    let e = |itens: &[&str], para: &str, teclas, deixa| efeito(&v(itens), Path::new(para), teclas, deixa);
    assert_eq!(e(&[r"C:\a\x.txt"], r"C:\b", (false, false), tudo), MOVER, "no mesmo disco move");
    assert_eq!(e(&[r"C:\a\x.txt"], r"D:\b", (false, false), tudo), COPIAR, "entre discos copia");
    assert_eq!(e(&[r"c:\a\x.txt"], r"C:\b", (true, false), tudo), COPIAR, "Ctrl copia");
    assert_eq!(e(&[r"C:\a\x.txt"], r"D:\b", (false, true), tudo), MOVER, "Shift move");
    assert_eq!(e(&[r"C:\a\x.txt"], r"C:\b", (true, true), tudo), 0);
    // O que a origem não deixa não se faz.
    assert_eq!(e(&[r"C:\a\x.txt"], r"C:\b", (false, false), COPIAR), COPIAR);
    assert_eq!(e(&[r"C:\a\x.txt"], r"C:\b", (false, true), COPIAR), 0);
    // Uma pasta nela mesma, ou dentro dela.
    assert_eq!(e(&[r"C:\a"], r"C:\A", (false, false), tudo), 0);
    assert_eq!(e(&[r"C:\a"], r"C:\a\b\c", (true, false), tudo), 0);
    assert_eq!(e(&[r"C:\a"], r"C:\ab", (false, false), tudo), MOVER, "o começo do nome não é a pasta");
    // Onde já está: mover não é nada, e copiar faz outro.
    assert_eq!(e(&[r"C:\a\x.txt", r"C:\a\y.txt"], r"C:\A", (false, false), tudo), 0);
    assert_eq!(e(&[r"C:\a\x.txt"], r"C:\a", (true, false), tudo), COPIAR);
    // De uma página, sem arquivo ainda: só copiar.
    assert_eq!(e(&[], r"C:\b", (false, false), COPIAR), COPIAR);
    assert_eq!(e(&[r"\\pc\um\x"], r"\\pc\dois", (false, false), tudo), COPIAR);
}

use super::*;

/// Uma casa, duas pastas no PATH e um programa registrado, tudo de mentira.
struct Mentira(PathBuf);
impl Mentira {
    fn nova(nome: &str) -> Mentira {
        let r = std::env::temp_dir().join(format!("matrix-executar-{nome}-{}", std::process::id()));
        for d in ["casa\\Documentos", "casa\\notas", "um", "dois", "Com Espaço"] {
            std::fs::create_dir_all(r.join(d)).unwrap();
        }
        for f in ["um\\notas.exe", "um\\ferramenta.bat", "dois\\ferramenta.exe", "dois\\painel.msc", "um\\painel", "Com Espaço\\app.exe", "casa\\carta.txt", "Com.exe"] {
            std::fs::write(r.join(f), "").unwrap();
        }
        Mentira(r)
    }
    fn lugares(&self) -> Lugares {
        Lugares {
            casa: self.0.join("casa"),
            path: vec![self.0.join("um"), self.0.join("dois")],
            extensoes: [".com", ".exe", ".bat"].map(String::from).to_vec(),
            registrado: |n| (n == "registrado").then(|| r"C:\Programas\Registrado.exe".into()),
        }
    }
}
impl Drop for Mentira {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn entende_programas_pastas_e_enderecos() {
    let m = Mentira::nova("entende");
    let (l, r) = (m.lugares(), &m.0);
    let e = |s: &str| entender(s, &l);
    let programa = |c: &str, args: &str| Some(Alvo::Programa { caminho: r.join(c), args: args.into() });
    assert_eq!(e("ferramenta"), programa("um\\ferramenta.bat", ""), "a primeira pasta do PATH ganha");
    assert_eq!(e("ferramenta.exe /k dir c:\\"), programa("dois\\ferramenta.exe", "/k dir c:\\"));
    assert_eq!(e("painel"), None, "sem extensão não é programa");
    assert_eq!(e(" painel.msc "), programa("dois\\painel.msc", ""));
    assert_eq!(e("notas"), programa("um\\notas.exe", ""), "o programa ganha da pasta com o mesmo nome");
    assert_eq!(e("registrado -x"), Some(Alvo::Programa { caminho: r"C:\Programas\Registrado.exe".into(), args: "-x".into() }));
    assert_eq!(e("Documentos"), Some(Alvo::Pasta(r.join("casa\\Documentos"))));
    assert_eq!(e("carta.txt"), programa("casa\\carta.txt", ""), "um arquivo da pasta da pessoa");
    // Com espaços, com e sem aspas. Sem elas, `...\Com.exe` não toma o lugar de `...\Com Espaço\app.exe`.
    let app = r.join("Com Espaço\\app.exe").display().to_string();
    assert_eq!(e(&format!("\"{app}\" --um \"dois três\"")), programa("Com Espaço\\app.exe", "--um \"dois três\""));
    assert_eq!(e(&format!("{app} --um")), programa("Com Espaço\\app.exe", "--um"));
    assert_eq!(e(&format!("\"{}\"", r.join("Com Espaço").display())), Some(Alvo::Pasta(r.join("Com Espaço"))));
    assert_eq!(e(&r.join("um").display().to_string().replace('\\', "/")), Some(Alvo::Pasta(r.join("um"))));
    assert_eq!((e("."), e("..")), (Some(Alvo::Pasta(r.join("casa"))), Some(Alvo::Pasta(r.clone()))));
    assert_eq!(e("c:"), Some(Alvo::Pasta(r"c:\".into())));
    for s in ["https://exemplo.com/a b", "steam://run/1", "ms-settings:display", "shell:startup", "mailto:a@b.c"] {
        assert_eq!(e(s), Some(Alvo::Link(s.into())));
    }
    assert_eq!(e("www.exemplo.com"), Some(Alvo::Link("https://www.exemplo.com".into())));
    for s in ["", "  ", "não existe", "\"sem fim", "\"\"", "a|b", "c:\\não\\existe.exe"] {
        assert_eq!(e(s), None, "{s}");
    }
}

#[test]
fn o_windows_de_verdade_tem_o_bloco_de_notas() {
    let l = Lugares::do_windows();
    let Some(Alvo::Programa { caminho, args }) = entender("notepad um.txt", &l) else { panic!("sem o bloco de notas") };
    assert!(caminho.to_string_lossy().to_lowercase().ends_with("notepad.exe") && args == "um.txt");
    assert!(matches!(entender("%SystemRoot%", &l), Some(Alvo::Pasta(_))));
    let t = std::time::Instant::now();
    let p = programas(&l);
    eprintln!("{} programas em {:.1} ms", p.len(), t.elapsed().as_secs_f64() * 1e3);
    assert!(p.iter().any(|n| n.eq_ignore_ascii_case("cmd")) && p.iter().any(|n| n.eq_ignore_ascii_case("services.msc")));
}

#[test]
fn o_historico_nao_repete() {
    let v = lembrar(ler_historico("cmd\r\n\r\n regedit \n"), " CMD ");
    assert_eq!(v, ["CMD", "regedit"]);
    let cheio = (0..50).fold(Vec::new(), |v, n| lembrar(v, &n.to_string()));
    assert!(cheio.len() == LEMBRA && cheio[0] == "49");
}

#[test]
fn as_sugestoes() {
    let m = Mentira::nova("sugere");
    let h: Vec<String> = ["cmd /k dir", "regedit", "https://exemplo.com"].map(String::from).to_vec();
    let p: Vec<String> = ["cmd", "cmdkey", "control", "regedit"].map(String::from).to_vec();
    assert_eq!(sugerir("", &h, &p, 2), ["cmd /k dir", "regedit"]);
    assert_eq!(sugerir("CM", &h, &p, 6), ["cmd /k dir", "cmd", "cmdkey"]);
    assert_eq!(sugerir("cmd", &h, &p, 6), ["cmd /k dir", "cmdkey"], "o que já está escrito não se oferece");
    assert_eq!(sugerir("exemplo", &h, &p, 6), ["https://exemplo.com"]);
    let base = m.0.display().to_string();
    assert_eq!(sugerir(&format!("{base}\\co"), &h, &p, 6), [format!("{base}\\Com Espaço\\"), format!("{base}\\Com.exe")], "pastas antes");
    assert!(sugerir("..\\", &h, &p, 6).is_empty());
}

use super::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Pasta(PathBuf);
impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn pasta(n: &str) -> Pasta {
    let p = std::env::temp_dir().join(format!("matrix comum {n} {}", std::process::id()));
    std::fs::create_dir_all(&p).unwrap();
    Pasta(p)
}
fn esperar(p: &Path) -> String {
    let t = Instant::now();
    while !p.exists() {
        assert!(t.elapsed() < Duration::from_secs(15), "não abriu");
        std::thread::sleep(Duration::from_micros(300));
    }
    let b = std::fs::read(p).unwrap();
    std::fs::remove_file(p).unwrap();
    String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())
}

#[test]
fn o_pedido_vai_e_volta_pela_linha_de_comando() {
    use std::os::windows::ffi::OsStringExt;
    for o_que in [r"C:\a b\ç ü.pdf", "https://x.com/?a=1&b=%20\"c\"", "steam://rungameid/1", r"D:\"] {
        for parametros in ["", r#"-a "b c" \"#] {
            let p = Pedido { o_que: o_que.into(), parametros: parametros.into(), pasta: r"C:\a b\".into(), tela: -65537 };
            // Quem separa é o Windows, como fará com o processo de verdade.
            let linha = crate::elevacao::linha_de_comando(Path::new(r"C:\Program Files\x.exe"), &p.argumentos());
            let v = unsafe {
                let mut n = 0;
                let a = CommandLineToArgvW(PCWSTR(linha.as_ptr()), &mut n);
                (0..n as usize).map(|i| OsString::from_wide((*a.add(i)).as_wide())).collect::<Vec<_>>()
            };
            assert_eq!(v[1], ARG);
            assert_eq!(Pedido::ler(&v[2..]), Some(p));
        }
    }
    assert_eq!(Pedido::ler(&["0", "", "", ""].map(OsString::from)), None);
    assert_eq!(Pedido::ler(&[]), None);
}

#[test]
fn so_o_app_de_pacote_vai_pelo_ativador() {
    assert_eq!(da_loja(r"shell:AppsFolder\Pacote_abc!App"), Some("Pacote_abc!App"));
    assert_eq!(da_loja(r"shell:appsFolder\Pacote_abc!App"), Some("Pacote_abc!App"));
    for o in [r"shell:AppsFolder\Microsoft.Windows.Explorer", "shell:MyComputerFolder", r"C:\a!b.txt", "https://x/!y", "ç", ""] {
        assert_eq!(da_loja(o), None, "{o}");
    }
}

/// O documento e o endereço abertos pelo ajudante e pelo Explorer: chegam iguais, sem administrador, e quanto
/// demora cada um. Quem atende é o `wscript` com um roteiro que só anota: não tem janela.
#[test]
#[ignore = "MATRIX_EXE=<vitrine.exe>, como administrador, na sessão da pessoa; registra e apaga um protocolo de teste"]
fn abre_igual_ao_explorer() {
    use windows::Win32::System::Registry::*;
    let exe = PathBuf::from(std::env::var_os("MATRIX_EXE").unwrap());
    assert!(crate::elevacao::elevado());
    let d = pasta("igual");
    let nome = format!("matrix-teste-{}", std::process::id());
    let (vbs, saiu) = (d.0.join(format!("anota ç.{nome}")), d.0.join("saiu.txt"));
    std::fs::write(d.0.join("anota.vbs"), "Set f=CreateObject(\"Scripting.FileSystemObject\"): Set s=CreateObject(\"WScript.Shell\")\r\nd=f.GetParentFolderName(WScript.ScriptFullName)\r\nSet o=f.CreateTextFile(d & \"\\t.tmp\",True,True)\r\no.WriteLine \"nome \" & WScript.ScriptName\r\nFor Each a In WScript.Arguments: o.WriteLine \"arg \" & a: Next\r\no.WriteLine \"pasta \" & LCase(s.CurrentDirectory)\r\nOn Error Resume Next\r\ns.RegRead \"HKEY_USERS\\S-1-5-19\\Environment\\TEMP\"\r\no.WriteLine \"administrador \" & (Err.Number=0)\r\nFor Each e In s.Environment(\"PROCESS\"): o.WriteLine \"var \" & e : Next\r\no.Close: f.MoveFile d & \"\\t.tmp\", d & \"\\saiu.txt\"\r\n").unwrap();
    std::fs::write(&vbs, "x").unwrap();
    // O protocolo de mentira.
    struct Limpa(HSTRING);
    impl Drop for Limpa { fn drop(&mut self) { unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &self.0); } } }
    let chave = Limpa(HSTRING::from(format!("Software\\Classes\\{nome}")));
    let por = |sub: &str, valor: &str, texto: &str| unsafe {
        let t: Vec<u16> = texto.encode_utf16().chain([0]).collect();
        RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(format!("{}{sub}", chave.0)), &HSTRING::from(valor), REG_SZ.0, Some(t.as_ptr().cast()), (t.len() * 2) as u32).ok().unwrap();
    };
    por("", "", "Teste do Matrix");
    // E o tipo de arquivo de mentira, atendido pelo mesmo.
    let tipo = Limpa(HSTRING::from(format!("Software\\Classes\\.{nome}")));
    unsafe {
        let t: Vec<u16> = nome.encode_utf16().chain([0]).collect();
        RegSetKeyValueW(HKEY_CURRENT_USER, &tipo.0, None, REG_SZ.0, Some(t.as_ptr().cast()), (t.len() * 2) as u32).ok().unwrap();
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
    por("", "URL Protocol", "");
    por("\\shell\\open\\command", "", &format!("wscript.exe //B //Nologo \"{}\" \"%1\"", d.0.join("anota.vbs").display()));
    let trabalho = d.0.to_string_lossy().into_owned();
    for (qual, o_que, pasta) in [("documento", vbs.to_string_lossy().into_owned(), trabalho.as_str()), ("endereço", format!("{nome}://x/y?a=1&b=c%20d"), "")] {
        let (mut velho, mut novo, mut direto) = (Vec::new(), Vec::new(), Vec::new());
        for n in 0..21 {
            let t = Instant::now();
            assert!(crate::launch::pelo_explorer(&o_que, "", pasta));
            let a = esperar(&saiu);
            let ta = t.elapsed().as_secs_f64() * 1e3;
            std::thread::sleep(Duration::from_millis(60));
            let t = Instant::now();
            assert!(pedir_a(&exe, Pedido { o_que: o_que.clone(), pasta: pasta.into(), ..Default::default() }, |_| panic!("foi pelo Explorer")));
            let voltou = t.elapsed().as_secs_f64() * 1e3;
            let b = esperar(&saiu);
            let tb = t.elapsed().as_secs_f64() * 1e3;
            std::thread::sleep(Duration::from_millis(60));
            let t = Instant::now();
            assert!(crate::abrir_direto::pelo_registro(&o_que, pasta, 0), "{qual}: não foi pelo registro");
            let c = esperar(&saiu);
            let tc = t.elapsed().as_secs_f64() * 1e3;
            std::thread::sleep(Duration::from_millis(60));
            if n > 0 { velho.push(ta); novo.push((tb, voltou)); direto.push(tc); }
            assert!(c.contains("administrador Fals") || c.contains("administrador 0"), "nasceu administrador");
            assert!(b.contains("administrador Fals") || b.contains("administrador 0"), "nasceu administrador: {}", b.lines().take(4).collect::<Vec<_>>().join(" | "));
            if n == 20 {
                let fixas = |s: &str| s.lines().filter(|l| !l.starts_with("var ") && !(pasta.is_empty() && l.starts_with("pasta "))).map(str::to_string).collect::<Vec<_>>();
                assert_eq!(fixas(&a), fixas(&b), "{qual}");
                assert_eq!(fixas(&a), fixas(&c), "{qual} pelo registro");
                let vars = |s: &str| s.lines().filter_map(|l| l.strip_prefix("var ")?.split_once('=').map(|(a, b)| (a.to_lowercase(), b.trim_end_matches(';').to_string()))).collect::<std::collections::BTreeMap<_, _>>();
                let (a, b) = (vars(&a), vars(&b));
                // Só os nomes: os valores são da pessoa.
                println!("{qual}: variáveis só no Explorer {:?}; só aqui {:?}; diferentes {:?}", a.keys().filter(|k| !b.contains_key(*k)).collect::<Vec<_>>(), b.keys().filter(|k| !a.contains_key(*k)).collect::<Vec<_>>(),
                    a.iter().filter(|(k, v)| b.get(*k).is_some_and(|w| w != *v)).map(|(k, _)| k).collect::<Vec<_>>());
            }
        }
        velho.sort_by(f64::total_cmp);
        direto.sort_by(f64::total_cmp);
        println!("{qual}: pelo registro mediana {:.0} ms, pior {:.0}", direto[10], direto[19]);
        novo.sort_by(|a, b| a.0.total_cmp(&b.0));
        println!("{qual}: pelo Explorer mediana {:.0} ms, pior {:.0}; pelo ajudante mediana {:.0} ms, pior {:.0}", velho[10], velho[19], novo[10].0, novo[19].0);
        novo.sort_by(|a, b| a.1.total_cmp(&b.1));
        println!("{qual}: quem pediu fica livre em {:.1} ms, pior {:.1}", novo[10].1, novo[19].1);
    }
    // O que não existe volta para o Explorer, e avisa quem pediu.
    let (tx, rx) = std::sync::mpsc::channel();
    for o_que in [d.0.join("não há.pdf").to_string_lossy().into_owned(), r"shell:AppsFolder\Matrix.NaoExiste_0000000000000!App".into()] {
        let tx = tx.clone();
        assert!(pedir_a(&exe, Pedido { o_que: o_que.clone(), ..Default::default() }, move |p| tx.send(p.o_que.clone()).unwrap()));
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), o_que);
    }
    // Chamado como administrador, ele se recusa.
    let c = std::process::Command::new(&exe).args(Pedido { o_que: vbs.to_string_lossy().into(), ..Default::default() }.argumentos()).status().unwrap().code();
    assert_eq!(c, Some(COM_PODER));
    assert!(!saiu.exists());
}

/// O arquivo marcado como vindo da internet: o Windows pergunta antes, e nada abre sozinho. Pelo ssh, onde a
/// pergunta não aparece na tela de ninguém.
#[test]
#[ignore = "o Windows abre uma pergunta: só pelo ssh"]
fn o_aviso_da_internet_continua() {
    let mut sessao = 1;
    unsafe { windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(std::process::id(), &mut sessao).unwrap(); }
    assert_eq!(sessao, 0, "a pergunta apareceria na tela da pessoa");
    let d = pasta("aviso");
    let vbs = d.0.join("baixado.vbs");
    std::fs::write(&vbs, "Set f=CreateObject(\"Scripting.FileSystemObject\")\r\nf.CreateTextFile(f.GetParentFolderName(WScript.ScriptFullName) & \"\\rodou\").Close\r\n").unwrap();
    let abre = |espera: u64| {
        let o_que = vbs.to_string_lossy().into_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let _ = tx.send(executar(&Pedido { o_que, ..Default::default() }).map_err(|e| e.code()));
        });
        let voltou = rx.recv_timeout(Duration::from_millis(espera)).ok();
        std::thread::sleep(Duration::from_millis(800));
        (voltou, std::fs::remove_file(d.0.join("rodou")).is_ok())
    };
    assert_eq!(abre(8000), (Some(Ok(())), true), "sem a marca, abre direto");
    std::fs::write(format!("{}:Zone.Identifier", vbs.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    let (voltou, rodou) = abre(4000);
    println!("com a marca: voltou {voltou:?}, rodou {rodou}");
    assert!(!rodou, "abriu sem perguntar");
    assert_eq!(voltou, None, "ainda perguntando");
}

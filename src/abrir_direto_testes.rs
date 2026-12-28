use super::*;
use std::time::{Duration, Instant};

struct Pasta(PathBuf);
impl Pasta {
    fn nova(nome: &str) -> Self {
        let p = std::env::temp_dir().join(format!("matrix-abrir-{nome}-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

unsafe fn atalho(em: &Path, exe: &str, args: &str, pasta: &str, mostrar: SHOW_WINDOW_CMD, marcas: u32) {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
    l.SetPath(&HSTRING::from(exe)).unwrap();
    l.SetArguments(&HSTRING::from(args)).unwrap();
    l.SetWorkingDirectory(&HSTRING::from(pasta)).unwrap();
    l.SetShowCmd(mostrar).unwrap();
    let d: IShellLinkDataList = l.cast().unwrap();
    d.SetFlags(d.GetFlags().unwrap() | marcas).unwrap();
    l.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(em.as_os_str()), true).unwrap();
}

fn mediana(nome: &str, v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    println!("{nome}: mediana {:.1} ms, pior {:.1} ms ({} rodadas)", v[v.len() / 2], v[v.len() - 1], v.len());
    v[v.len() / 2]
}

const BLOCO: &str = r"C:\Windows\System32\wscript.exe";

#[test]
fn o_atalho_vira_a_receita_e_a_duvida_fica_com_o_explorer() {
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWMAXIMIZED;
    let d = Pasta::nova("receita");
    let sub = d.0.join("pasta de trabalho");
    std::fs::create_dir(&sub).unwrap();
    let l = d.0.join("João & Cia.lnk");
    unsafe {
        let ler = |p: &Path| receita(&p.to_string_lossy(), &mut None);
        atalho(&l, BLOCO, r#"/a "dois três"  %SystemRoot%"#, &sub.to_string_lossy(), SW_SHOWMAXIMIZED, 0);
        let raiz = std::env::var("SystemRoot").unwrap();
        let r = ler(&l).unwrap();
        assert!(r.exe.to_string_lossy().eq_ignore_ascii_case(BLOCO));
        assert_eq!((r.args.as_str(), &r.pasta, r.mostrar, r.atalho.as_deref()), (format!(r#"/a "dois três"  {raiz}"#).as_str(), &sub, SW_SHOWMAXIMIZED.0 as u16, Some(l.as_path())));
        // O que o Explorer precisa resolver.
        atalho(&l, BLOCO, "", "", SW_SHOWNORMAL, SLDF_RUNAS_USER.0 as u32);
        assert_eq!(ler(&l), None, "marcado como administrador");
        atalho(&l, r"C:\Windows\win.ini", "", "", SW_SHOWNORMAL, 0);
        assert_eq!(ler(&l), None, "documento");
        atalho(&l, r"C:\nao-existe\x.exe", "", "", SW_SHOWNORMAL, 0);
        assert_eq!(ler(&l), None, "sumiu");
        for s in ["https://exemplo.com", "shell:MyComputerFolder", r"shell:AppsFolder\Pacote_abc!App", "notepad.exe", r"\\servidor\x\y.exe", r"C:\Windows\win.ini", ""] {
            assert_eq!(receita(s, &mut None), None, "{s}");
        }
        let r = receita(BLOCO, &mut None).unwrap();
        assert_eq!((r.args.as_str(), r.pasta.as_path(), r.atalho), ("", Path::new(r"C:\Windows\System32"), None));
    }
}

#[test]
fn o_que_veio_da_internet_quem_abre_e_o_explorer() {
    let d = Pasta::nova("marca");
    let p = d.0.join("baixado.exe");
    std::fs::copy(BLOCO, &p).unwrap();
    let ler = || unsafe { receita(&p.to_string_lossy(), &mut None) };
    assert!(ler().is_some());
    let marca = format!("{}:Zone.Identifier", p.display());
    for (t, abre) in [("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl=https://x/\r\n", false), ("[ZoneTransfer]\r\nZoneId=4\r\n", false), ("lixo", false), ("[ZoneTransfer]\r\nZoneId=0\r\n", true)] {
        std::fs::write(&marca, t).unwrap();
        assert_eq!(ler().is_some(), abre, "{t:?}");
    }
    std::fs::write(&marca, "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    let l = d.0.join("x.lnk");
    unsafe {
        atalho(&l, &p.to_string_lossy(), "", "", SW_SHOWNORMAL, 0);
        assert_eq!(receita(&l.to_string_lossy(), &mut None), None, "o atalho não esconde a marca do programa");
    }
}

#[test]
fn o_lugar_cabe_na_tela_pedida() {
    for l in [RECT { left: 0, top: 0, right: 3840, bottom: 2088 }, RECT { left: -1920, top: 200, right: 0, bottom: 1240 }, RECT { left: 3840, top: -300, right: 5120, bottom: 420 }] {
        for vez in 0..20 {
            let r = lugar(l, vez);
            assert!(r.left >= l.left && r.top >= l.top && r.right <= l.right && r.bottom <= l.bottom && r.right - r.left > (l.right - l.left) / 2, "{l:?} {vez}: {r:?}");
        }
        assert_ne!(lugar(l, 0), lugar(l, 1));
    }
}

/// O programa aberto pela prova abaixo: deixa o Windows escolher onde nasce, e conta onde nasceu.
#[test]
#[ignore = "só chamado pela prova do lugar"]
fn nascido() {
    use windows::Win32::Security::*;
    use windows::Win32::UI::HiDpi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        if std::env::current_dir().unwrap().join("aqui").metadata().is_err() {
            return;
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let h = CreateWindowExW(Default::default(), windows::core::w!("Static"), windows::core::w!("nascido"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, CW_USEDEFAULT, None, None, None, None).unwrap();
        let mut r = RECT::default();
        GetWindowRect(h, &mut r).unwrap();
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).unwrap();
        let (mut e, mut n) = (TOKEN_ELEVATION::default(), 0);
        GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as *mut _), 4, &mut n).unwrap();
        std::fs::write("parcial", format!("{} {} {} {} {}", r.left, r.top, r.right, r.bottom, e.TokenIsElevated)).unwrap();
        std::fs::rename("parcial", "nasceu").unwrap();
    }
}

fn esperar(p: &Path) -> String {
    let t = Instant::now();
    loop {
        if let Ok(b) = std::fs::read(p) {
            let _ = std::fs::remove_file(p);
            return if b.starts_with(&[0xff, 0xfe]) { String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()) } else { String::from_utf8(b).unwrap() };
        }
        assert!(t.elapsed() < Duration::from_secs(10), "não abriu");
        std::thread::sleep(Duration::from_micros(300));
    }
}

#[test]
#[ignore = "abre janelas: só na área separada, como administrador"]
fn a_janela_nasce_no_lugar_e_sem_administrador() {
    assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some());
    let d = Pasta::nova("nasce");
    std::fs::write(d.0.join("aqui"), "").unwrap();
    unsafe {
        let token = crate::elevacao::token_comum().expect("a sessão da pessoa");
        let r = Receita { exe: std::env::current_exe().unwrap(), args: "--ignored --exact abrir_direto::testes::nascido".into(), pasta: d.0.clone(), mostrar: SW_SHOWNORMAL.0 as u16, atalho: None, gravado: None };
        for (l, t, w, h) in [(1920, 0, 1920, 1000), (700, 900, 800, 600), (0, 0, 1000, 700)] {
            let quero = RECT { left: l, top: t, right: l + w, bottom: t + h };
            let i = Instant::now();
            let p = criar(&r, &token, Some(quero)).unwrap();
            let criou = i.elapsed().as_secs_f64() * 1e3;
            let v = esperar(&d.0.join("nasceu"));
            println!("criado em {criou:.1} ms; pedido {l} {t} {} {}: {v}", l + w, t + h);
            assert_eq!(v, format!("{l} {t} {} {} 0", l + w, t + h), "no lugar, e sem administrador");
            WaitForSingleObject(p.hProcess, 5000);
            let _ = (CloseHandle(p.hThread), CloseHandle(p.hProcess));
        }
        // O que exige administrador não abre calado nem com menos: volta o erro, e o Explorer pergunta.
        let r = Receita { exe: PathBuf::from(r"C:\Windows\regedit.exe"), args: String::new(), pasta: d.0.clone(), mostrar: 1, atalho: None, gravado: None };
        let e = criar(&r, &token, None);
        println!("regedit: {:?}", e.as_ref().err());
        if let Ok(p) = &e {
            let _ = TerminateProcess(p.hProcess, 0);
        }
    }
}

/// O mesmo atalho pelos dois caminhos: argumentos, pasta e variáveis iguais, e quanto cada um demora até o
/// programa estar rodando. O programa é o `wscript` com um roteiro que só anota: não tem janela.
#[test]
#[ignore = "mede: abre o wscript 80 vezes, sem janela, como administrador"]
fn abre_igual_ao_explorer() {
    const ROTEIRO: &str = "Set f=CreateObject(\"Scripting.FileSystemObject\"): Set s=CreateObject(\"WScript.Shell\")\r\nd=f.GetParentFolderName(WScript.ScriptFullName)\r\nSet o=f.CreateTextFile(d & \"\\t.tmp\",True,True)\r\nFor Each a In WScript.Arguments: o.WriteLine \"arg \" & a: Next\r\no.WriteLine \"pasta \" & s.CurrentDirectory\r\nFor Each e In s.Environment(\"PROCESS\"): o.WriteLine \"var \" & e : Next\r\no.Close: f.MoveFile d & \"\\t.tmp\", d & \"\\saiu.txt\"\r\n";
    let d = Pasta::nova("igual");
    let (vbs, saiu) = (d.0.join("anota.vbs"), d.0.join("saiu.txt"));
    std::fs::write(&vbs, ROTEIRO).unwrap();
    let sub = d.0.join("trabalho");
    std::fs::create_dir(&sub).unwrap();
    let (mut velho, mut novo, mut iguais, mut traduzidas) = (Vec::new(), Vec::new(), true, true);
    for (nome, pasta) in [("com pasta", sub.to_string_lossy().into_owned()), ("sem pasta", String::new())] {
        let l = d.0.join(format!("{nome}.lnk"));
        unsafe { atalho(&l, BLOCO, &format!("//B //Nologo \"{}\" um \"dois três\" %SystemRoot%", vbs.display()), &pasta, SW_SHOWNORMAL, 0) };
        let l = l.to_string_lossy().into_owned();
        for n in 0..21 {
            let t = Instant::now();
            assert!(crate::launch::pelo_explorer(&l, "", ""));
            let a = esperar(&saiu);
            let ta = t.elapsed().as_secs_f64() * 1e3;
            std::thread::sleep(Duration::from_millis(40));
            let t = Instant::now();
            assert!(abrir(&l, 0));
            let b = esperar(&saiu);
            let tb = t.elapsed().as_secs_f64() * 1e3;
            std::thread::sleep(Duration::from_millis(40));
            // A primeira de cada um enche os caches.
            if n > 0 {
                velho.push(ta);
                novo.push(tb);
            }
            if n == 20 {
                // A pasta, sem olhar a caixa: `C:\WINDOWS\system32` e `C:\Windows\System32` são a mesma.
                let fixas = |s: &str| s.lines().filter(|l| !l.starts_with("var ")).map(|l| if l.starts_with("pasta ") { l.to_lowercase() } else { l.to_string() }).collect::<Vec<_>>();
                let vars = |s: &str| s.lines().filter_map(|l| l.strip_prefix("var ")?.split_once('=').map(|(a, b)| (a.to_lowercase(), b.to_string()))).collect::<std::collections::BTreeMap<_, _>>();
                println!("{nome}: argumentos e pasta iguais: {}", fixas(&a) == fixas(&b));
                if fixas(&a) != fixas(&b) {
                    iguais = false;
                    println!("  Explorer {:?}\n  direto {:?}", fixas(&a), fixas(&b));
                }
                // Só os nomes: os valores são da pessoa.
                let (a, b) = (vars(&a), vars(&b));
                for k in ["path", "psmodulepath"] {
                    let partes = |v: &std::collections::BTreeMap<String, String>| v.get(k).map_or(Vec::new(), |v| v.split(';').filter(|p| !p.is_empty()).map(|p| p.trim_end_matches('\\').to_lowercase()).collect::<Vec<_>>());
                    let (x, y) = (partes(&a), partes(&b));
                    traduzidas &= x == y;
                    println!("  {k}: mesma ordem {}; só no Explorer {:?}; só no direto {:?}", x == y, x.iter().filter(|p| !y.contains(p)).collect::<Vec<_>>(), y.iter().filter(|p| !x.contains(p)).collect::<Vec<_>>());
                }
                println!("  variáveis: {} e {}; só no Explorer {:?}; só no direto {:?}; diferentes {:?}", a.len(), b.len(),
                    a.keys().filter(|k| !b.contains_key(*k)).collect::<Vec<_>>(), b.keys().filter(|k| !a.contains_key(*k)).collect::<Vec<_>>(),
                    a.iter().filter(|(k, v)| b.get(*k).is_some_and(|w| w != *v)).map(|(k, _)| k).collect::<Vec<_>>());
            }
        }
    }
    let (v, n) = (mediana("pelo Explorer", &mut velho), mediana("direto", &mut novo));
    assert!(iguais);
    assert!(traduzidas, "sobrou %NOME% numa variável");
    assert!(n < v, "não ficou mais rápido");
}

/// O que está pronto acompanha o atalho e a marca, sem ninguém mandar reler.
#[test]
fn o_pronto_acompanha_o_atalho_que_muda() {
    let d = Pasta::nova("pronto");
    let (exe, l) = (d.0.join("a.exe"), d.0.join("x.lnk"));
    std::fs::copy(BLOCO, &exe).unwrap();
    let c = l.to_string_lossy().into_owned();
    unsafe {
        atalho(&l, &exe.to_string_lossy(), "um", "", SW_SHOWNORMAL, 0);
        preparar([c.clone()].into_iter());
        let a = guardada(&c).flatten().unwrap();
        assert!(Arc::ptr_eq(&a, &pronta(&c).unwrap()), "não leu de novo");
        std::thread::sleep(Duration::from_millis(20));
        atalho(&l, &exe.to_string_lossy(), "dois", "", SW_SHOWNORMAL, 0);
        assert_eq!(pronta(&c).unwrap().args, "dois");
        std::fs::write(format!("{}:Zone.Identifier", exe.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert!(pronta(&c).is_none(), "passou a ter a marca da internet");
        std::fs::remove_file(format!("{}:Zone.Identifier", exe.display())).unwrap();
        preparar([c.clone()].into_iter());
        assert!(pronta(&c).is_some());
        std::fs::remove_file(&l).unwrap();
        assert!(pronta(&c).is_none(), "o atalho sumiu");
    }
}

#[test]
fn a_variavel_que_cita_outra_chega_traduzida() {
    let l = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let v: Vec<Vec<u16>> = ["=C:=C:\\x", "A=%ProgramFiles%\\M;%ProgramFiles%", "B=100% de %NADA% e %a", "C=%%programfiles%", "ProgramFiles=C:\\P"].map(l).into();
    let r: Vec<&[u16]> = v.iter().map(Vec::as_slice).collect();
    let feito: Vec<String> = r.iter().map(|x| String::from_utf16_lossy(&traduzir(x, &r))).collect();
    assert_eq!(feito, ["=C:=C:\\x", "A=C:\\P\\M;C:\\P", "B=100% de %NADA% e %a", "C=%C:\\P", "ProgramFiles=C:\\P"]);
}

fn micros(nome: &str, v: &mut [f64]) {
    v.sort_by(f64::total_cmp);
    println!("{nome}: mediana {:.3} ms, 95% {:.3}, pior {:.3} ({} vezes)", v[v.len() / 2], v[v.len() * 95 / 100], v[v.len() - 1], v.len());
}

unsafe fn elevado(p: HANDLE) -> u32 {
    use windows::Win32::Security::*;
    let mut t = HANDLE::default();
    OpenProcessToken(p, TOKEN_QUERY, &mut t).unwrap();
    let t = crate::elevacao::Fecha(t);
    let (mut e, mut n) = (TOKEN_ELEVATION::default(), 0);
    GetTokenInformation(t.0, TokenElevation, Some(&mut e as *mut _ as *mut _), 4, &mut n).unwrap();
    e.TokenIsElevated
}

/// Quanto custa cada passo do clique. O programa é o `wscript` com um roteiro vazio, sem janela.
#[test]
#[ignore = "mede: abre o wscript 42 vezes, sem janela, como administrador"]
fn cada_passo_do_clique() {
    let d = Pasta::nova("passos");
    let (vbs, l) = (d.0.join("vazio.vbs"), d.0.join("x.lnk"));
    std::fs::write(&vbs, "").unwrap();
    let c = l.to_string_lossy().into_owned();
    unsafe {
        atalho(&l, BLOCO, &format!("//B //Nologo \"{}\"", vbs.display()), "", SW_SHOWNORMAL, 0);
        preparar([c.clone()].into_iter());
        let mut v: [Vec<f64>; 5] = Default::default();
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
        for _ in 0..2000 {
            let t = Instant::now();
            std::hint::black_box(pronta(&c).unwrap());
            v[0].push(ms(t));
        }
        let r = pronta(&c).unwrap();
        let fecha = |p: PROCESS_INFORMATION| {
            let e = elevado(p.hProcess);
            WaitForSingleObject(p.hProcess, 5000);
            let _ = (CloseHandle(p.hThread), CloseHandle(p.hProcess));
            assert_eq!(e, 0, "nasceu administrador");
        };
        for n in 0..42 {
            let t = Instant::now();
            let token = crate::elevacao::token_comum().unwrap();
            let a = ms(t);
            let t = Instant::now();
            let soma = soma_ao_path(&r.exe);
            let b = ms(t);
            let t = Instant::now();
            let amb = ambiente(token.0, soma).unwrap();
            let e = ms(t);
            let servico = || {
                let t = Instant::now();
                let p = criar(&r, &token, None).unwrap();
                let x = ms(t);
                fecha(p);
                x
            };
            let s = servico();
            if n > 1 {
                for (i, x) in [a, b, e, s].into_iter().enumerate() {
                    v[i + 1].push(x);
                }
            }
        }
        for (n, v) in ["saber o que abrir", "direitos da pessoa", "App Paths", "variáveis", "criar o processo (com App Paths e variáveis)"].iter().zip(v.iter_mut()) {
            micros(n, v);
        }
    }
}

/// Quantos dos apps deste PC este caminho sabe abrir. Só lê, e só conta: nenhum nome sai daqui.
#[test]
#[ignore = "lê os apps instalados deste PC"]
fn os_apps_deste_pc() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let pasta: IShellItem = SHCreateItemFromParsingName(windows::core::w!("shell:AppsFolder"), None).unwrap();
        let todos: IEnumShellItems = pasta.BindToHandler(None, &BHID_EnumItems).unwrap();
        let mut ids = Vec::new();
        loop {
            let mut v = [None];
            if todos.Next(&mut v, None).is_err() {
                break;
            }
            let Some(i) = v[0].take() else { break };
            ids.push(format!(r"shell:AppsFolder\{}", i.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).unwrap().to_string().unwrap()));
        }
        for vez in ["preparar todos, a primeira vez", "preparar de novo"] {
            let t = Instant::now();
            preparar(ids.iter().cloned());
            println!("{vez}: {:.0} ms, em segundo plano", t.elapsed().as_secs_f64() * 1e3);
        }
        let (mut loja, mut direto, mut explorer, mut tempos, mut bytes) = (0, 0, 0, Vec::new(), 0);
        for id in &ids {
            let t = Instant::now();
            let r = pronta(id);
            tempos.push(t.elapsed().as_secs_f64() * 1e3);
            bytes += id.len() + r.as_ref().map_or(0, |r| std::mem::size_of::<Receita>() + r.exe.as_os_str().len() + r.args.len() + r.pasta.as_os_str().len() + r.atalho.as_ref().map_or(0, |a| a.as_os_str().len()));
            if id.contains('!') { loja += 1 } else if r.is_some() { direto += 1 } else { explorer += 1 }
        }
        println!("direto {direto}, da Loja {loja}, outros pelo Explorer {explorer}; {} KB na memória", bytes / 1024);
        micros("saber o que abrir, no clique", &mut tempos);
    }
}

#[test]
fn a_linha_registrada_recebe_o_nome_no_lugar() {
    let exe = Path::new(r"C:\Program Files\P\p.exe");
    let a = |l: &str| argumentos(l, exe, r"C:\a b\%1 ç.pdf");
    let certo = Some(r#"-x "C:\a b\%1 ç.pdf""#.to_string());
    for l in [r#""C:\Program Files\P\p.exe" -x "%1""#, r#"c:\program files\p\P.EXE -x "%L" %*"#, r#"p.exe -x "%1""#, r#"p -x "%l""#] { assert_eq!(a(l), certo, "{l}"); }
    // Sem lugar para o nome, com outro programa, ou com o que só a casca troca.
    for l in [r#""C:\Program Files\P\p.exe""#, r#"outro.exe "%1""#, r#"p.exe /idlist,%I "%1""#, r#"p.exe "%V""#, "p.exe %", ""] { assert_eq!(a(l), None, "{l}"); }
}

#[test]
fn o_que_so_a_casca_sabe_nao_vai_pelo_registro() {
    let d = std::env::temp_dir().join(format!("matrix-registro-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    for n in ["a.bat", "a.vbs", "a.lnk", "a.url", "a.msi", "a.extensao-sem-dono", "sem"] {
        std::fs::write(d.join(n), "x").unwrap();
        assert_eq!(unsafe { do_registro(d.join(n).to_str().unwrap(), "") }, None, "{n}");
    }
    let t = d.join("da internet.txt");
    std::fs::write(&t, "x").unwrap();
    std::fs::write(format!("{}:Zone.Identifier", t.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    assert_eq!(unsafe { do_registro(t.to_str().unwrap(), "") }, None);
    for o in ["https://x.com/\" --outra \"", "shell:RecycleBinFolder", "ms-settings:display", "protocolo-que-nao-ha:x", r"C:\nao\existe.txt", ""] {
        assert_eq!(unsafe { do_registro(o, "") }, None, "{o}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

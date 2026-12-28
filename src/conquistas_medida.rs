//! Quanto passa entre a gravação da conquista e o aviso pronto, por formato, com escritores de
//! mentira. Só medição: nenhum destes testes roda sozinho, e todos pedem as pastas do Windows
//! trocadas por descartáveis (`scripts/medir-conquistas.sh`).
use crate::conquistas_extra::{RepackWatch, RetroWatch};
use crate::emulators::System;
use crate::trofeus_switch::Tempo;
use std::collections::HashMap;
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// (trocas de contexto, ciclos) deste processo até agora, fora a thread do teste. Cada volta de uma thread que dormia
/// conta como uma troca.
fn gasto() -> (u64, u64) {
    #[link(name = "ntdll")]
    extern "system" { fn NtQuerySystemInformation(classe: u32, em: *mut u8, tam: u32, usado: *mut u32) -> i32; }
    #[link(name = "kernel32")]
    extern "system" { fn QueryProcessCycleTime(processo: isize, ciclos: *mut u64) -> i32; fn QueryThreadCycleTime(thread: isize, ciclos: *mut u64) -> i32; fn GetCurrentThreadId() -> u32; }
    let mut b = vec![0u64; 1 << 19];
    let p = b.as_mut_ptr().cast::<u8>();
    let (mut trocas, mut ciclos, mut meus, mut usado) = (0, 0u64, 0u64, 0);
    unsafe {
        QueryThreadCycleTime(-2, &mut meus);
        QueryProcessCycleTime(-1, &mut ciclos);
        ciclos = ciclos.saturating_sub(meus);
        assert_eq!(NtQuerySystemInformation(5, p, (b.len() * 8) as u32, &mut usado), 0);
        let mut em = 0usize;
        loop {
            let q = p.add(em);
            if *q.add(0x50).cast::<usize>() == std::process::id() as usize {
                for t in 0..*q.add(4).cast::<u32>() as usize {
                    let th = q.add(0x100 + t * 0x50);
                    if *th.add(48).cast::<usize>() != GetCurrentThreadId() as usize { trocas += *th.add(64).cast::<u32>() as u64; }
                }
            }
            match *q.cast::<u32>() as usize { 0 => break, n => em += n }
        }
    }
    (trocas, ciclos)
}

/// Quanto o resto do processo gasta em 20 s.
pub(crate) fn parado(nome: &str) {
    let (t, a) = (Instant::now(), gasto());
    std::thread::sleep(Duration::from_secs(20));
    let (s, b) = (t.elapsed().as_secs_f64(), gasto());
    println!("PARADO {nome:18} {:6.2} acordadas/s {:7.3} Mciclos/s", (b.0 as i64 - a.0 as i64) as f64 / s, (b.1 - a.1) as f64 / 1e6 / s);
}

fn tropusr(ganhos: u32) -> Vec<u8> {
    let mut d = vec![0u8; 48 + 32];
    d[..4].copy_from_slice(&0x818F_54ADu32.to_be_bytes());
    d[8..12].copy_from_slice(&1u32.to_be_bytes());
    d[48..52].copy_from_slice(&6u32.to_be_bytes());
    d[60..64].copy_from_slice(&64u32.to_be_bytes());
    d[64..72].copy_from_slice(&80u64.to_be_bytes());
    for id in 0..64u32 {
        let mut l = vec![0u8; 0x70];
        l[16..20].copy_from_slice(&id.to_be_bytes());
        l[20..24].copy_from_slice(&u32::from(id < ganhos).to_be_bytes());
        d.extend(l);
    }
    d
}

fn gpd(ganhos: u32) -> Vec<u8> {
    let mut d = b"XDBF".to_vec();
    for v in [0x10000u32, 64, 64, 0, 0] { d.extend(v.to_be_bytes()); }
    let mut dados = Vec::<u8>::new();
    for id in 0..64u32 {
        let mut e = Vec::new();
        for v in [0x1Cu32, id, 7, 25, if id < ganhos { 0x20000 } else { 0 }, 0, 0] { e.extend(v.to_be_bytes()); }
        for t in [format!("Conquista {id}"), "texto".into(), "trancada".into()] { e.extend(t.encode_utf16().chain([0]).flat_map(u16::to_be_bytes)); }
        d.extend(1u16.to_be_bytes());
        d.extend(u64::from(id).to_be_bytes());
        d.extend((dados.len() as u32).to_be_bytes());
        d.extend((e.len() as u32).to_be_bytes());
        dados.extend(e);
    }
    d.extend(dados);
    d
}

/// O que o jogo de mentira grava quando a conquista `n` sai (tem as de 1 a `n`).
fn conteudo(formato: &str, n: u32) -> Vec<u8> {
    let cada = |f: &dyn Fn(u32) -> String| (1..=n).map(f).collect::<String>();
    match formato {
        f if f.starts_with("goldberg") || f == "pasta-nova" => format!("{{{}\"ACH_Z\":{{\"earned\":false}}}}", cada(&|i| format!("\"ACH_{i}\":{{\"earned\":true,\"earned_time\":{i}}},"))).into_bytes(),
        "codex" | "codex-aberto" => format!("[SteamAchievements]\r\nCount={n}\r\n{}", cada(&|i| format!("[ACH_{i}]\r\nAchieved=1\r\nUnlockTime=17000000{i:02}\r\n"))).into_bytes(),
        "skidrow" => format!("[Achievements]\r\n{}", cada(&|i| format!("ACH_{i}=1\r\n"))).into_bytes(),
        "razor" => cada(&|i| format!("ACH_{i} 1 1700000000\n")).into_bytes(),
        "gta6" => format!("# progresso\n{}", cada(&|i| format!("{i}\t100\t1700000000\n"))).into_bytes(),
        "rpcs3" => tropusr(n + 1),
        "xenia" => gpd(n + 1),
        "switch" => format!("{{\"ouro\": {n}}}").into_bytes(),
        _ => unreachable!("{formato}"),
    }
}

enum Quem { Repack(RepackWatch), Retro(RetroWatch) }
impl Quem {
    fn poll(&self) -> Option<crate::achievement_watch::Earned> {
        match self { Self::Repack(v) => v.poll().map(|(e, _)| e), Self::Retro(v) => v.poll() }
    }
}

/// `MEDIR=<formato>`, `REPS=<quantas>`, e as pastas do Windows trocadas.
#[test]
#[ignore = "medição: scripts/medir-conquistas.sh"]
fn atraso_do_aviso() {
    let raiz = PathBuf::from(std::env::var_os("MATRIX_MEDIDA").expect("só com as pastas do Windows trocadas"));
    assert!(std::env::var_os("APPDATA").is_some_and(|a| Path::new(&a).starts_with(&raiz)));
    let (formato, reps) = (std::env::var("MEDIR").unwrap(), std::env::var("REPS").map_or(30, |r| r.parse::<u32>().unwrap()));
    let formato = formato.as_str();
    let env = |n: &str| PathBuf::from(std::env::var_os(n).unwrap());
    let jogo = raiz.join("jogo");
    std::fs::create_dir_all(&jogo).unwrap();
    std::fs::write(jogo.join("j.exe"), b"MZ").unwrap();
    // Os outros jogos que a pessoa já tem.
    for i in 0..25 {
        let d = env("APPDATA").join("GSE Saves").join((900_000 + i).to_string());
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("achievements.json"), r#"{"ACH_VELHA":{"earned":true}}"#).unwrap();
    }
    // Os nomes já guardados: a rede não entra na conta.
    let nomes: HashMap<String, crate::conquistas_extra::Info> = (1..=99).map(|i| (format!("ACH_{i}"), crate::conquistas_extra::Info { title: format!("Conquista {i}"), ..Default::default() })).collect();
    std::fs::create_dir_all(crate::conquistas_extra::pasta_dos_dados()).unwrap();
    for id in 700..800 { std::fs::write(crate::conquistas_extra::pasta_dos_dados().join(format!("steam-{id}.pt.json")), serde_json::to_vec(&nomes).unwrap()).unwrap(); }
    let gse = |id: u32| env("APPDATA").join("GSE Saves").join(id.to_string()).join("achievements.json");
    let arquivo = match formato {
        "codex" | "codex-aberto" => env("PUBLIC").join("Documents/Steam/CODEX/700/achievements.ini"),
        "skidrow" => jogo.join("SteamEmu/stats.ini"),
        "razor" => env("APPDATA").join(".1911/700/achievement"),
        "gta6" => jogo.join("mods/Local-interactives/local_achievements.txt"),
        "rpcs3" => jogo.join("dev_hdd0/home/00000001/trophy/NPWR00001_00/TROPUSR.DAT"),
        "xenia" => jogo.join("content/E030000000000001/FFFE07D1/00010000/E030000000000001/4D5307E6.gpd"),
        "switch" => jogo.join("portable/bis/user/save/0000000000000001/0/salvo.json"),
        "log" => jogo.join("duckstation.log"),
        _ => gse(700),
    };
    let nasce = formato == "pasta-nova";
    if !nasce {
        std::fs::create_dir_all(arquivo.parent().unwrap()).unwrap();
        std::fs::write(&arquivo, if formato == "log" { b"abriu\n".to_vec() } else { conteudo(formato, 0) }).unwrap();
        // De ontem, como um save de verdade.
        std::fs::File::options().write(true).open(&arquivo).unwrap().set_modified(std::time::SystemTime::now() - Duration::from_secs(86400)).unwrap();
    }
    let exe = jogo.join("j.exe");
    let vigia = match formato {
        "gta6" => Quem::Repack(RepackWatch::gta6(vec![arquivo.clone(), jogo.join("mods/local-achievements/achievements.txt")])),
        "rpcs3" => Quem::Retro(RetroWatch::start(System::Ps3, &exe, "", Tempo::default(), false).unwrap()),
        "xenia" => { std::fs::write(jogo.join("portable.txt"), "").unwrap(); Quem::Retro(RetroWatch::start(System::Xbox360, &exe, "", Tempo::default(), false).unwrap()) }
        "log" => { std::fs::write(jogo.join("portable.txt"), "").unwrap(); Quem::Retro(RetroWatch::start(System::Ps1, &exe, "", Tempo::default(), true).unwrap()) }
        "switch" => {
            std::fs::write(arquivo.parent().unwrap().parent().unwrap().join("ExtraData0"), 0x0F00_0000_0000_1000u64.to_le_bytes()).unwrap();
            let listas = crate::emulators::directory().join("conquistas-dados/trophynx");
            assert!(listas.starts_with(&raiz));
            std::fs::create_dir_all(&listas).unwrap();
            let regras: Vec<String> = (1..=99).map(|i| format!(r#"{{"id":"{i}","name":"Conquista {i}","desc":"","points":5,"rule":{{"type":"flag","path":"ouro","target":{i}}}}}"#)).collect();
            std::fs::write(listas.join("0F00000000001000.json"), format!(r#"{{"title_id":"0F00000000001000","name":"Jogo","reader":"json","save_files":["salvo.json"],"achievements":[{}]}}"#, regras.join(","))).unwrap();
            Quem::Retro(RetroWatch::start(System::Switch, &exe, "Jogo", Tempo::default(), false).unwrap())
        }
        _ => Quem::Repack(RepackWatch::start(&exe.to_string_lossy())),
    };
    // A linha de base de antes lia arquivo por arquivo, 120 ms cada.
    std::thread::sleep(Duration::from_millis(6000));
    assert!(vigia.poll().is_none(), "o que já estava lá não é aviso");
    // Sem repetições: só o gasto parado, e com o jogo regravando o arquivo, sem conquista, dez vezes por segundo.
    if reps == 0 {
        parado(formato);
        let (t, a) = (Instant::now(), gasto());
        while t.elapsed() < Duration::from_secs(10) {
            if formato == "log" { std::fs::File::options().append(true).open(&arquivo).unwrap().write_all(b"outra linha\n").unwrap(); }
            else { std::fs::write(&arquivo, conteudo(formato, 0)).unwrap(); }
            std::thread::sleep(Duration::from_millis(100));
        }
        let (s, b) = (t.elapsed().as_secs_f64(), gasto());
        println!("REGRAVANDO {formato:14} {:6.2} acordadas/s {:7.3} Mciclos/s", (b.0 as i64 - a.0 as i64) as f64 / s, (b.1 - a.1) as f64 / 1e6 / s);
        return;
    }
    let (t0, g0) = (Instant::now(), gasto());
    std::thread::sleep(Duration::from_secs(9));
    let (t1, g1) = (t0.elapsed().as_secs_f64(), gasto());
    let mut aberto = matches!(formato, "codex-aberto" | "log").then(|| std::fs::File::options().write(true).open(&arquivo).unwrap());
    let (mut ms, mut errados) = (Vec::new(), 0);
    let alca = crate::wake::handle().unwrap();
    for n in 1..=reps {
        // Espalhadas por um ciclo inteiro do relógio de antes (1,5 s; 2 s no Switch), sem favorecer nenhum lado.
        std::thread::sleep(Duration::from_millis(100 + u64::from(n) * 1237 % if formato == "switch" { 2000 } else { 1500 }));
        let quando = Instant::now();
        match formato {
            "log" => {
                let a = aberto.as_mut().unwrap();
                a.seek(SeekFrom::End(0)).unwrap();
                a.write_all(format!("Achievement {n} (Conquista {n}) for game 34 unlocked\n").as_bytes()).unwrap();
            }
            "codex-aberto" => {
                let a = aberto.as_mut().unwrap();
                a.seek(SeekFrom::Start(0)).unwrap();
                a.write_all(&conteudo(formato, n)).unwrap();
            }
            "goldberg-renomeia" => {
                let t = arquivo.with_extension("tmp");
                std::fs::write(&t, conteudo(formato, n)).unwrap();
                std::fs::rename(&t, &arquivo).unwrap();
            }
            "pasta-nova" => {
                let f = gse(700 + n);
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                std::fs::write(&f, conteudo(formato, 1)).unwrap();
            }
            "goldberg-partes" => {
                let c = conteudo("goldberg", n);
                let mut a = std::fs::File::create(&arquivo).unwrap();
                for p in c.chunks(c.len() / 3 + 1) { a.write_all(p).unwrap(); std::thread::sleep(Duration::from_millis(3)); }
            }
            _ => std::fs::write(&arquivo, conteudo(formato, n)).unwrap(),
        }
        // O do SKIDROW não diz o appid: sai o nome interno.
        let esperado = if nasce { "Conquista 1".to_string() } else if formato == "skidrow" { n.to_string() } else { format!("Conquista {n}") };
        while quando.elapsed() < Duration::from_secs(12) {
            if let Some(e) = vigia.poll() {
                if e.title == esperado || matches!(formato, "rpcs3" | "gta6") { ms.push(quando.elapsed().as_secs_f64() * 1000.); break; }
                errados += 1;
                eprintln!("aviso errado: {} {}", e.key, e.title);
                continue;
            }
            unsafe { windows::Win32::System::Threading::WaitForSingleObject(alca, 100); }
        }
    }
    std::thread::sleep(Duration::from_secs(2));
    let repetidas = std::iter::from_fn(|| vigia.poll()).count();
    ms.sort_by(f64::total_cmp);
    println!("MEDIDA {formato:18} {:2}/{reps} mediana {:8.1} pior {:8.1} ms | errados {errados} repetidos {repetidas} | parado: {:6.2} acordadas/s {:7.3} Mciclos/s",
        ms.len(), ms.get(ms.len() / 2).copied().unwrap_or(f64::NAN), ms.last().copied().unwrap_or(f64::NAN), (g1.0 as i64 - g0.0 as i64) as f64 / t1, (g1.1 - g0.1) as f64 / 1e6 / t1);
    let t = Instant::now();
    drop(vigia);
    println!("FECHAR {formato} {:.2} ms", t.elapsed().as_secs_f64() * 1000.);
}

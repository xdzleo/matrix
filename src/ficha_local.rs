//! O que a ficha mostra do jogo NO DISCO: a API gráfica que ele usa e o tamanho da pasta.
//!
//! As duas coisas custam leitura de disco (o executável inteiro, a pasta inteira), então
//! saem numa thread própria e chegam à ficha em dois tempos: a API primeiro, que é rápida,
//! e o tamanho depois.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

/// A resposta para a ficha. `alvo` é a chave: a ficha pode ter trocado no caminho.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Local {
    pub alvo: String,
    /// "DX12", "DX11", "Vulkan"… vazio quando não deu para saber.
    pub api: &'static str,
    /// O tamanho da pasta do jogo; `None` enquanto ainda soma.
    pub bytes: Option<u64>,
}

pub struct Servico {
    tx: mpsc::Sender<crate::renodx::Jogo>,
    rx: mpsc::Receiver<Local>,
}

impl Servico {
    pub fn start() -> Self {
        let (tx, pedidos) = mpsc::channel::<crate::renodx::Jogo>();
        let (respostas, rx) = mpsc::channel::<Local>();
        let _ = std::thread::Builder::new().name("vitrine-ficha-local".into()).spawn(move || {
            let mut guardadas = Guardadas::abrir(crate::celular_base::raiz_vitrine().join("api-graficas-1.json"));
            while let Ok(mut jogo) = pedidos.recv() {
                // Só a última ficha pedida interessa.
                while let Ok(depois) = pedidos.try_recv() {
                    jogo = depois;
                }
                let jogo = jogo.com_pasta();
                let Some(pasta) = jogo.pasta.clone().filter(|p| p.is_dir()) else { continue };
                let exe = jogo.exe.clone().filter(|e| e.is_file())
                    .or_else(|| crate::renodx::executavel_do_jogo(&pasta, &jogo.nome, None));
                let api = exe.as_deref().map(|e| guardadas.api(e)).unwrap_or("");
                let mut local = Local { alvo: jogo.alvo.clone(), api, bytes: None };
                let _ = respostas.send(local.clone());
                crate::wake::notify();
                local.bytes = Some(tamanho_da_pasta(&pasta));
                let _ = respostas.send(local);
                crate::wake::notify();
            }
        });
        Self { tx, rx }
    }

    pub fn send(&self, jogo: crate::renodx::Jogo) {
        let _ = self.tx.send(jogo);
    }

    pub fn poll(&self) -> Option<Local> {
        self.rx.try_recv().ok()
    }
}

/// A soma dos arquivos da pasta, descendo nas de dentro. Atalhos de pasta (junções)
/// não são seguidos: contariam outro disco, ou dariam a volta. O tamanho vem na própria listagem,
/// e várias pastas são lidas ao mesmo tempo.
pub fn tamanho_da_pasta(pasta: &Path) -> u64 {
    crate::indice_arquivos::tamanho_da_pasta(pasta).map_or(0, |t| t.bytes)
}

/// A API gráfica do jogo, pelo executável que renderiza.
///
/// É O QUE O BINÁRIO DIZ, E NÃO UMA MEDIÇÃO: o jogo não está aberto. A tabela de
/// importação responde na maioria; o resto carrega a API por `LoadLibrary` e só a
/// menciona por nome, então o arquivo é varrido atrás dela. Um jogo que traz as duas
/// (Direct3D 11 e 12) sai como "DX11/DX12": qual das duas roda é opção dele.
pub fn api_grafica(exe: &Path) -> &'static str { api_e_certeza(exe).0 }

/// As respostas que custaram ler o executável inteiro. Num jogo em outro PC da rede eram segundos a cada
/// ficha aberta. Vale enquanto o arquivo tiver o mesmo tamanho e a mesma data.
struct Guardadas {
    arquivo: PathBuf,
    /// Pelo caminho: (tamanho, data, Agility SDK ao lado, resposta).
    mapa: HashMap<String, (u64, u64, bool, String)>,
}

impl Guardadas {
    /// Um arquivo cortado ou estragado é o mesmo que nenhum.
    fn abrir(arquivo: PathBuf) -> Self {
        let mapa = std::fs::read(&arquivo).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { arquivo, mapa }
    }

    fn api(&mut self, exe: &Path) -> &'static str {
        let chave = exe.to_string_lossy().to_lowercase();
        let marca = || {
            let m = std::fs::metadata(exe).ok()?;
            Some((m.len(), m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64, tem_agility(exe.parent()?)))
        };
        let antes = marca();
        if let (Some(a), Some((tam, data, sdk, api))) = (antes, self.mapa.get(&chave)) {
            // Uma resposta que esta versão não conhece é procurada de novo.
            if a == (*tam, *data, *sdk) { if let Some(r) = RESPOSTAS.iter().find(|r| *r == api) { return r; } }
        }
        let (api, certeza) = api_e_certeza(exe);
        // O arquivo trocado durante a leitura não diz nada do que ficou.
        if let Some((tam, data, sdk)) = antes.filter(|a| certeza && marca() == Some(*a)) {
            if self.mapa.len() >= 4000 { self.mapa.clear(); }
            self.mapa.insert(chave, (tam, data, sdk, api.into()));
            if let Ok(b) = serde_json::to_vec(&self.mapa) { let _ = crate::session_store::atomic_write(&self.arquivo, &b); }
        }
        api
    }
}

/// Tudo o que `decidir` responde.
const RESPOSTAS: [&str; 10] = ["DX11/DX12", "DX12", "DX11", "Vulkan", "DX10", "DX9", "DX8", "OpenGL", "DirectDraw", ""];

/// O Agility SDK (Direct3D 12 atualizado) vem ao lado do executável.
fn tem_agility(dir: &Path) -> bool { dir.join("D3D12Core.dll").is_file() || dir.join("D3D12").join("D3D12Core.dll").is_file() }

/// Diz se a leitura falhou no meio: a resposta dela serve para a tela, e não para guardar.
struct Leitura<'a> { arquivo: std::fs::File, falhou: &'a std::cell::Cell<bool> }
impl std::io::Read for Leitura<'_> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        self.arquivo.read(b).inspect_err(|e| if e.kind() != std::io::ErrorKind::Interrupted { self.falhou.set(true) })
    }
}

/// A resposta, e se ela saiu do executável lido até onde precisava (só essa se guarda).
fn api_e_certeza(exe: &Path) -> (&'static str, bool) {
    let dir = exe.parent().unwrap_or(Path::new("."));
    /* UNITY: o executável é um lançador de poucos kilobytes, e quem desenha é a
     * `UnityPlayer.dll`. Ela menciona todas as APIs que o motor conhece, então a
     * menção não vale nada aqui: fica o que ela importa (Direct3D 11, o padrão). */
    let unity = dir.join("UnityPlayer.dll");
    // A Unity antiga nao tem a DLL: o motor esta no proprio executavel, e a pasta
    // `<jogo>_Data` ao lado e a assinatura dela.
    let unity_antiga = exe.file_stem().is_some_and(|n| dir.join(format!("{}_Data", n.to_string_lossy())).is_dir());
    if unity.is_file() || unity_antiga {
        // O motor importa o OpenGL e abre o Direct3D por nome (o Cuphead saia "OpenGL").
        // O padrao dele no Windows e o Direct3D 11; o 12 so conta se vier importado.
        let motor = if unity.is_file() { unity.as_path() } else { exe };
        let dx12 = crate::renodx::ler_pe(motor).is_some_and(|p| p.imports.iter().any(|i| i == "d3d12.dll"));
        return (if dx12 { "DX12" } else { "DX11" }, false);
    }
    let (alvo, varrer) = (exe, true);
    let pe = crate::renodx::ler_pe(alvo).map(|p| p.imports);
    let entendeu = pe.is_some();
    let importa = pe.unwrap_or_default();
    let agility = tem_agility(dir);
    let arquivo = (varrer && std::fs::metadata(alvo).is_ok_and(|m| m.len() <= 768 << 20)).then(|| std::fs::File::open(alvo).ok()).flatten();
    match arquivo {
        Some(arquivo) => {
            let falhou = std::cell::Cell::new(false);
            let api = decidir(&importa, agility, Leitura { arquivo, falhou: &falhou });
            (api, entendeu && !falhou.get())
        }
        None => (decidir(&importa, agility, std::io::empty()), false),
    }
}

/// As que se procuram pelo nome dentro do binário, na ordem de `Mencoes`.
const PELO_NOME: [&[u8]; 4] = [b"d3d12", b"d3d11", b"vulkan-1", b"d3d10"];

/// UMA PASSADA SÓ, em pedaços de 1 MB: eram até oito buscas (quatro nomes, em ASCII e em UTF-16)
/// sobre o executável inteiro na memória, e um de centenas de MB levava segundos a cada ficha. O
/// ponto do ".dll" é o que se procura; o nome que vem antes dele decide. `basta`: já dá para responder.
fn mencoes(mut f: impl std::io::Read, basta: impl Fn(&[bool; 4]) -> bool) -> [bool; 4] {
    const PEDACO: usize = 1 << 20;
    // O maior nome em UTF-16 ("vulkan-1.dll") tem 24 bytes: o fim de um pedaço entra no seguinte.
    const SOBRA: usize = 32;
    let mut achou = [false; 4];
    let (mut b, mut tem) = (vec![0u8; PEDACO + SOBRA], 0);
    while !basta(&achou) {
        let mut fim = tem;
        while fim < b.len() {
            match f.read(&mut b[fim..]) {
                Ok(0) => break,
                Ok(n) => fim += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                // Como antes: um arquivo que não se lê inteiro não menciona nada.
                Err(_) => return [false; 4],
            }
        }
        if fim == tem { break; }
        let v = &b[..fim];
        for i in memchr::memchr_iter(b'.', v) {
            let (antes, depois) = (&v[..i], &v[i + 1..]);
            if depois.get(..3).is_some_and(|x| x.eq_ignore_ascii_case(b"dll")) {
                for (n, a) in PELO_NOME.iter().zip(&mut achou) {
                    *a |= antes.len() >= n.len() && antes[antes.len() - n.len()..].eq_ignore_ascii_case(n);
                }
            } else if depois.get(..7).is_some_and(|x| [x[0], x[2], x[4], x[6]] == [0; 4] && [x[1], x[3], x[5]].eq_ignore_ascii_case(b"dll")) {
                for (n, a) in PELO_NOME.iter().zip(&mut achou) {
                    let l = n.len() * 2;
                    *a |= antes.len() >= l && antes[antes.len() - l..].chunks(2).zip(*n).all(|(c, q)| c[1] == 0 && c[0].eq_ignore_ascii_case(q));
                }
            }
        }
        tem = fim.min(SOBRA);
        b.copy_within(fim - tem..fim, 0);
    }
    achou
}

/// As importações, o Agility SDK na pasta e o binário, que só é lido se elas não bastam.
fn decidir(importa: &[String], agility: bool, binario: impl std::io::Read) -> &'static str {
    let tem = |n: &str| importa.iter().any(|i| i == n);
    let dx12_declarado = tem("d3d12.dll") || agility;
    let dx11_declarado = tem("d3d11.dll");
    let [m12, m11, vulkan, dx10] = mencoes(binario, |m| dx12_declarado || m[0] && (dx11_declarado || m[1]));
    let dx12 = dx12_declarado || m12;
    let dx11 = dx11_declarado || m11;
    if dx12 && dx11 && !dx12_declarado {
        "DX11/DX12"
    } else if dx12 {
        "DX12"
    } else if dx11 {
        "DX11"
    } else if tem("vulkan-1.dll") || vulkan {
        "Vulkan"
    } else if tem("d3d10.dll") || tem("d3d10_1.dll") || dx10 {
        "DX10"
    } else if tem("d3d9.dll") {
        "DX9"
    } else if tem("d3d8.dll") {
        "DX8"
    } else if tem("opengl32.dll") {
        "OpenGL"
    } else if tem("ddraw.dll") {
        "DirectDraw"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um executável de verdade (o deste teste) com um nome a mais no fim.
    fn exe_com(caminho: &Path, fim: &[u8]) {
        let b = std::fs::read(Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32").join("where.exe")).unwrap();
        std::fs::write(caminho, [&b[..], fim].concat()).unwrap();
    }

    #[test]
    fn a_api_guardada_so_vale_para_o_mesmo_arquivo() {
        let d = std::env::temp_dir().join(format!("vitrine-api-guardada-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (exe, lista) = (d.join("Jogo.exe"), d.join("api.json"));
        let nova = || Guardadas::abrir(lista.clone());
        exe_com(&exe, b" d3d11.dll ");
        assert_eq!(nova().api(&exe), "DX11");
        // Guardada mesmo: a resposta trocada à mão é a que volta, sem ler o executável.
        let trocar = |de: &str, para: &str| { let t = std::fs::read_to_string(&lista).unwrap(); assert!(t.contains(de), "{t}"); std::fs::write(&lista, t.replace(de, para)).unwrap(); };
        trocar("\"DX11\"", "\"DX9\"");
        assert_eq!(nova().api(&exe), "DX9");
        // Uma resposta desconhecida, um arquivo cortado, vazio ou de lixo: procura de novo.
        trocar("\"DX9\"", "\"DX99\"");
        assert_eq!(nova().api(&exe), "DX11");
        let inteiro = std::fs::read(&lista).unwrap();
        for n in 0..inteiro.len() { std::fs::write(&lista, &inteiro[..n]).unwrap(); assert_eq!(nova().api(&exe), "DX11", "cortado em {n}"); }
        std::fs::write(&lista, b"[1,2]").unwrap();
        assert_eq!(nova().api(&exe), "DX11");
        // O jogo atualizado: outro tamanho.
        let mut g = nova();
        exe_com(&exe, b" vulkan-1.dll    ");
        assert_eq!(g.api(&exe), "Vulkan");
        // Mesmo tamanho, outra data.
        exe_com(&exe, b" d3d10.dll       ");
        std::fs::File::options().write(true).open(&exe).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(g.api(&exe), "DX10");
        // O Agility SDK posto ao lado depois.
        std::fs::write(d.join("D3D12Core.dll"), b"x").unwrap();
        assert_eq!((g.api(&exe), nova().api(&exe)), ("DX12", "DX12"));
        // O que não se leu não se guarda: arquivo que sumiu e arquivo que não é executável.
        std::fs::remove_file(&exe).unwrap();
        std::fs::write(d.join("texto.exe"), b"nada").unwrap();
        let quantas = g.mapa.len();
        g.api(&exe); g.api(&d.join("texto.exe"));
        assert_eq!(g.mapa.len(), quantas);
        // Sem poder gravar, responde do mesmo jeito.
        exe_com(&exe, b"");
        std::fs::remove_file(d.join("D3D12Core.dll")).unwrap();
        assert_eq!(Guardadas::abrir(d.join("nao-existe").join("x").join("api.json")).api(&exe), api_grafica(&exe));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Preso por outro programa no meio da leitura, o executável responde e não é guardado.
    #[test]
    fn leitura_que_falha_nao_e_guardada() {
        use std::os::windows::io::AsRawHandle;
        let d = std::env::temp_dir().join(format!("vitrine-api-falha-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join("Jogo.exe");
        exe_com(&exe, &vec![b'x'; 3 << 20]);
        let dono = std::fs::File::options().read(true).write(true).open(&exe).unwrap();
        // Só o fim preso: o cabeçalho se lê, e a varredura falha no meio.
        unsafe { windows::Win32::Storage::FileSystem::LockFile(windows::Win32::Foundation::HANDLE(dono.as_raw_handle()), 2 << 20, 0, 1 << 20, 0).unwrap(); }
        let mut g = Guardadas::abrir(d.join("api.json"));
        g.api(&exe);
        assert!(g.mapa.is_empty() && !d.join("api.json").exists());
        drop(dono);
        g.api(&exe);
        assert_eq!(g.mapa.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Só lê os jogos (a lista fica na pasta temporária), e não diz o nome de nenhum.
    #[test]
    #[ignore = "mede os jogos da Steam deste PC e dos outros da rede"]
    fn medir_api_guardada() {
        let ms = |f: &mut dyn FnMut()| { let t = std::time::Instant::now(); f(); t.elapsed().as_secs_f64() * 1e3 };
        let lista = std::env::temp_dir().join(format!("vitrine-api-medida-{}.json", std::process::id()));
        let comeco = std::time::Instant::now();
        let mut somas = [[0f64; 3]; 2];
        for (n, j) in crate::installed::steam_games().into_iter().enumerate() {
            if comeco.elapsed().as_secs() > 75 { println!("GUA\tparou no {n}"); break; }
            let fora = crate::jogos_no_disco::em_outro_pc(&j.install_dir);
            let Some(exe) = crate::renodx::executavel_do_jogo(&j.install_dir, &j.name, None) else { continue };
            let (mut a, mut b, mut c) = ("", "", "");
            let antes = ms(&mut || a = api_grafica(&exe));
            Guardadas::abrir(lista.clone()).api(&exe);
            let mut v: Vec<f64> = (0..5).map(|_| { let mut g = Guardadas::abrir(lista.clone()); ms(&mut || b = g.api(&exe)) }).collect();
            v.sort_by(f64::total_cmp);
            let quente = ms(&mut || c = api_grafica(&exe));
            assert_eq!((a, a), (b, c), "jogo {n}");
            for (s, x) in somas[fora as usize].iter_mut().zip([antes, v[2], quente]) { *s += x; }
            println!("GUA\t{n}\t{}\t{} MB\t{a}\tantes {antes:.1}\tagora {:.1} (pior {:.1})\tantes, ja na memoria {quente:.1}", if fora { "rede" } else { "aqui" }, std::fs::metadata(&exe).map_or(0, |m| m.len() >> 20), v[2], v[4]);
        }
        println!("GUA\tSOMA aqui {:.0?}\trede {:.0?}\tlista {} bytes", somas[0], somas[1], std::fs::metadata(&lista).map_or(0, |m| m.len()));
        let _ = std::fs::remove_file(&lista);
    }

    fn i(nomes: &[&str]) -> Vec<String> {
        nomes.iter().map(|n| n.to_string()).collect()
    }

    fn classificar(importa: &[String], agility: bool, bytes: &[u8]) -> &'static str { decidir(importa, agility, bytes) }

    /// A busca de antes, nome por nome: a passada única tem de achar os mesmos.
    fn contem(b: &[u8], agulha: &[u8]) -> bool {
        // A primeira letra, nas duas caixas, corta a busca: a varredura cobre centenas de MB.
        let (a, z) = (agulha[0].to_ascii_lowercase(), agulha[0].to_ascii_uppercase());
        agulha.len() <= b.len()
            && b.windows(agulha.len()).any(|w| (w[0] == a || w[0] == z) && w.eq_ignore_ascii_case(agulha))
    }

    /// A resposta de antes, com o executável inteiro na memória e uma busca por nome.
    fn api_de_antes(exe: &Path) -> &'static str {
        let dir = exe.parent().unwrap();
        let importa = crate::renodx::ler_pe(exe).map(|p| p.imports).unwrap_or_default();
        let agility = dir.join("D3D12Core.dll").is_file() || dir.join("D3D12").join("D3D12Core.dll").is_file();
        let bytes = if std::fs::metadata(exe).is_ok_and(|m| m.len() <= 768 << 20) { std::fs::read(exe).unwrap_or_default() } else { Vec::new() };
        let tem = |n: &str| importa.iter().any(|i| i == n);
        let menciona = |n: &str| contem(&bytes, n.as_bytes()) || contem(&bytes, &n.bytes().flat_map(|c| [c, 0]).collect::<Vec<u8>>());
        let declarado = tem("d3d12.dll") || agility;
        let dx12 = declarado || menciona("d3d12.dll");
        let dx11 = tem("d3d11.dll") || menciona("d3d11.dll");
        if dx12 && dx11 && !declarado { "DX11/DX12" } else if dx12 { "DX12" } else if dx11 { "DX11" }
        else if tem("vulkan-1.dll") || menciona("vulkan-1.dll") { "Vulkan" }
        else if tem("d3d10.dll") || tem("d3d10_1.dll") || menciona("d3d10.dll") { "DX10" }
        else { [("d3d9.dll", "DX9"), ("d3d8.dll", "DX8"), ("opengl32.dll", "OpenGL"), ("ddraw.dll", "DirectDraw")].iter().find(|(n, _)| tem(n)).map_or("", |(_, r)| r) }
    }

    fn tamanho_de_antes(pasta: &Path) -> u64 {
        let (mut total, mut fila) = (0, vec![pasta.to_path_buf()]);
        while let Some(dir) = fila.pop() {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let Ok(tipo) = e.file_type() else { continue };
                if tipo.is_symlink() { continue; }
                if tipo.is_dir() { fila.push(e.path()) } else if let Ok(m) = e.metadata() { total += m.len() }
            }
        }
        total
    }

    /// `cargo test ... medida_nos_jogos_deste_pc -- --ignored --nocapture`: antes e depois, com a mesma
    /// resposta, nos jogos dos discos daqui. Só lê, e não diz o nome de nenhum.
    #[test]
    #[ignore]
    fn medida_nos_jogos_deste_pc() {
        let raiz = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Vitrine");
        let jogos = crate::installed::scan_com(&crate::download::Prefs::ler(&raiz).pastas_de_jogos(&raiz));
        let ms = |f: &dyn Fn()| { let mut v: Vec<f64> = (0..5).map(|_| { let t = std::time::Instant::now(); f(); t.elapsed().as_secs_f64() * 1000. }).collect(); v.sort_by(f64::total_cmp); (v[2], v[4]) };
        let mut somas = [0f64; 4];
        for (n, j) in jogos.iter().filter(|j| j.install_dir.is_dir() && !crate::jogos_no_disco::em_outro_pc(&j.install_dir)).enumerate() {
            let Some(exe) = crate::renodx::executavel_do_jogo(&j.install_dir, &j.name, None) else { println!("{n}: sem executável"); continue };
            let mb = std::fs::read(&exe).map_or(0, |b| b.len() >> 20);
            let dir = exe.parent().unwrap();
            let unity = dir.join("UnityPlayer.dll").is_file() || exe.file_stem().is_some_and(|n| dir.join(format!("{}_Data", n.to_string_lossy())).is_dir());
            if !unity {
                assert_eq!(api_grafica(&exe), api_de_antes(&exe), "jogo {n}");
                let (a, d) = (ms(&|| { api_de_antes(&exe); }), ms(&|| { api_grafica(&exe); }));
                (somas[0], somas[1]) = (somas[0] + a.0, somas[1] + d.0);
                println!("{n}: API, {mb} MB: {:.1} (pior {:.1}) -> {:.1} (pior {:.1}) ms", a.0, a.1, d.0, d.1);
            }
            assert_eq!(tamanho_da_pasta(&j.install_dir), tamanho_de_antes(&j.install_dir), "jogo {n}");
            let (a, d) = (ms(&|| { tamanho_de_antes(&j.install_dir); }), ms(&|| { tamanho_da_pasta(&j.install_dir); }));
            (somas[2], somas[3]) = (somas[2] + a.0, somas[3] + d.0);
            println!("{n}: tamanho: {:.1} (pior {:.1}) -> {:.1} (pior {:.1}) ms", a.0, a.1, d.0, d.1);
        }
        println!("somas das medianas: API {:.0} -> {:.0} ms; tamanho {:.0} -> {:.0} ms", somas[0], somas[1], somas[2], somas[3]);
    }

    #[test]
    fn uma_passada_acha_os_mesmos_nomes() {
        let nomes = ["d3d12.dll", "d3d11.dll", "vulkan-1.dll", "d3d10.dll"];
        let largo = |n: &str| n.bytes().flat_map(|c| [c, 0]).collect::<Vec<u8>>();
        let mut s = 7u64;
        let mut dado = move |n: usize| { s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (s >> 33) as usize % n };
        for volta in 0..60 {
            let mut b: Vec<u8> = (0..(2 << 20) + 5000 * volta).map(|i| if i % 7 == 0 { b'.' } else { (i * 31 >> 3) as u8 }).collect();
            for n in nomes {
                let n = if dado(2) == 0 { n.to_ascii_uppercase() } else { n.to_string() };
                let mut n = if dado(2) == 0 { largo(&n) } else { n.into_bytes() };
                // Um em três sai com uma letra trocada: não é o nome.
                if dado(3) == 0 { let i = dado(n.len()); n[i] ^= 1; }
                // Na emenda dos pedaços, no começo, no fim ou no meio.
                let onde = [(1 << 20) + dado(64), dado(3), b.len() - n.len(), dado(b.len() - 100)][dado(4)];
                b[onde..onde + n.len()].copy_from_slice(&n);
            }
            let certo = nomes.map(|n| contem(&b, n.as_bytes()) || contem(&b, &largo(n)));
            assert_eq!(mencoes(&b[..], |_| false), certo, "volta {volta}");
        }
    }

    #[test]
    fn a_api_sai_do_que_o_binario_importa_ou_menciona() {
        assert_eq!(classificar(&i(&["kernel32.dll", "d3d12.dll", "dxgi.dll"]), false, b""), "DX12");
        // Unreal de shipping importa as duas RHI: a mais nova é a que conta.
        assert_eq!(classificar(&i(&["d3d11.dll", "d3d12.dll"]), false, b""), "DX12");
        assert_eq!(classificar(&i(&["d3d11.dll"]), false, b""), "DX11");
        // Importa a 11 e carrega a 12 por nome: o jogo escolhe.
        assert_eq!(classificar(&i(&["d3d11.dll"]), false, b"xx D3D12.DLL xx"), "DX11/DX12");
        // O Agility SDK ao lado do executável decide pela 12.
        assert_eq!(classificar(&i(&["d3d11.dll"]), true, b""), "DX12");
        // Só a menção, em UTF-16.
        let largo: Vec<u8> = "d3d11.dll".bytes().flat_map(|c| [c, 0]).collect();
        assert_eq!(classificar(&i(&["kernel32.dll"]), false, &largo), "DX11");
        assert_eq!(classificar(&i(&["vulkan-1.dll"]), false, b""), "Vulkan");
        assert_eq!(classificar(&i(&["d3d9.dll"]), false, b""), "DX9");
        assert_eq!(classificar(&i(&["opengl32.dll"]), false, b""), "OpenGL");
        assert_eq!(classificar(&i(&["kernel32.dll"]), false, b"nada"), "");
    }

    #[test]
    fn a_pasta_soma_os_arquivos_de_dentro() {
        let raiz = std::env::temp_dir().join(format!("vitrine-ficha-local-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        std::fs::create_dir_all(raiz.join("a").join("b")).unwrap();
        std::fs::write(raiz.join("x.bin"), [0u8; 100]).unwrap();
        std::fs::write(raiz.join("a").join("b").join("y.bin"), [0u8; 23]).unwrap();
        assert_eq!(tamanho_da_pasta(&raiz), 123);
        assert_eq!(tamanho_da_pasta(&raiz.join("nao-existe")), 0);
        let _ = std::fs::remove_dir_all(&raiz);
    }
}

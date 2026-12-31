//! O ENSAIO DA INSTALAÇÃO DIRETA: um repack pequeno de mentira, em volta de um `setup.exe` de verdade, vai
//! até o fim ou até o ponto em que o instalador oficial seria aberto. Ele nunca é: o que se guarda é como
//! seria chamado e o que encontraria na pasta.
//!
//! Os ensaios pedem `VITRINE_ENSAIO_SETUP` (o `setup.exe` de um repack da FitGirl com última etapa) e por
//! isso são `#[ignore]`: rodam um por vez, com `--ignored --test-threads=1 ensaio`.

use super::*;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Ensaio {
    raiz: PathBuf,
    /// O disco livre que cada pergunta recebe; a última resposta se repete.
    livre: Vec<u64>,
    memoria: Option<u64>,
    /// Quem desempacota é o `HOSPEDEIRO`, e quanto ele demora em cada parte (ms).
    demora: Option<u64>,
    /// A lista de somas no lugar da que vem no setup: (nome, soma).
    somas: Option<Vec<(String, String)>>,
    aberturas: Vec<Abertura>,
}

/// Como o instalador oficial seria aberto.
#[derive(Debug, PartialEq)]
struct Abertura {
    programa: PathBuf,
    args: String,
    partes: Vec<PathBuf>,
    destino: Vec<PathBuf>,
    /// partes, atual, apagadas, liberados, arquivos, lido, total, fase, modo, etapa, fração, gasto.
    progresso: (Vec<u64>, Option<f32>, bool),
    sobras: Vec<PathBuf>,
}

static ENSAIOS: Mutex<Vec<Ensaio>> = Mutex::new(Vec::new());

fn no_ensaio<T>(p: &Path, f: impl FnOnce(&mut Ensaio) -> Option<T>) -> Option<T> {
    ENSAIOS.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|e| p.starts_with(&e.raiz)).and_then(f)
}

pub(super) fn livre(destino: &Path) -> Option<u64> {
    no_ensaio(destino, |e| if e.livre.len() > 1 { Some(e.livre.remove(0)) } else { e.livre.first().copied() })
}

pub(super) fn memoria(destino: &Path) -> Option<u64> {
    no_ensaio(destino, |e| e.memoria)
}

/// O DESEMPACOTADOR DE MENTIRA: copia o que está em `fonte\\<parte>` e conta o andamento no mesmo diário do
/// de verdade; um arquivo `estragado` na fonte é a parte que não abre. Obedece ao recado de parar.
const HOSPEDEIRO: &str = r#"
$a=$args; $f=@(); $o=$null
for($i=1;$i -lt $a.Count;$i++){ switch($a[$i]){ '--dest'{$d=$a[++$i]} '--progresso'{$p=$a[++$i]} '--yield'{$y=$a[++$i]} '--order'{$o=$a[++$i]} '--dll'{$i++} '--temp'{$i++} '--lane'{$i+=2} default{$f+=$a[$i]} } }
$w=New-Object IO.StreamWriter((New-Object IO.FileStream($p,'Create','Write','ReadWrite'))); $w.AutoFlush=$true
$lido=0; $raiz=Split-Path (Split-Path (Split-Path $f[0]))
foreach($n in ("$o" -split '[, ]+')){ $n=[int]$n; $preso=[IO.File]::Open($f[$n],'Open','Read','Read')
 $w.WriteLine('{"event":"archive","index":'+$n+',"path":'+(ConvertTo-Json $f[$n])+'}')
 $de=Join-Path $raiz ('fonte\'+(Split-Path $f[$n] -Leaf)); $t=(Get-Item -LiteralPath $f[$n]).Length
 for($k=1;$k -le 10;$k++){ if(Test-Path -LiteralPath "$y.parar"){ [Diagnostics.Process]::GetCurrentProcess().Kill() }; Start-Sleep -Milliseconds ([int]$a[0]/10)
  $w.WriteLine('{"event":"progress","read":'+($lido+[long]($t*$k/10))+',"index":'+$n+',"inside":'+[long]($t*$k/10)+'}') }
 if(Test-Path -LiteralPath "$de\estragado"){ $w.WriteLine('{"event":"unarc_error","message":"archive data corrupted"}'); $w.WriteLine('{"event":"error","message":"parou"}'); exit 1 }
 Get-ChildItem -LiteralPath $de | Copy-Item -Destination $d -Recurse -Force; $preso.Close(); $lido+=$t
 $w.WriteLine('{"event":"archive_done","index":'+$n+'}') }
$w.WriteLine('{"event":"done","code":0}'); $w.Close()
"#;

pub(super) fn desempacotador(setup: &Path, programa: PathBuf, parametros: String) -> (PathBuf, String) {
    let Some((demora, raiz)) = no_ensaio(setup, |e| e.demora.map(|d| (d, e.raiz.clone()))) else { return (programa, parametros) };
    let roteiro = raiz.join("hospedeiro.ps1");
    std::fs::write(&roteiro, HOSPEDEIRO).unwrap();
    // A vírgula separaria a ordem em vários argumentos.
    let powershell = pasta_do_sistema().join(r"WindowsPowerShell\v1.0\powershell.exe");
    (powershell, format!("-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"{}\" {demora} {parametros}", roteiro.display()))
}

pub(super) fn trocar_somas(setup: &Path, pasta: &Path) {
    let Some(somas) = no_ensaio(setup, |e| e.somas.clone()) else { return };
    let _ = std::fs::remove_dir_all(pasta);
    std::fs::create_dir_all(pasta).unwrap();
    let texto: String = somas.iter().map(|(n, s)| format!("{s} *..\\{}\r\n", n.replace('/', "\\"))).collect();
    std::fs::write(pasta.join("fitgirl.md5"), texto).unwrap();
}

pub(super) fn abertura(programa: &Path, args: &str, partes: &[PathBuf], destino: Option<&Path>, p: &Progresso) -> Option<String> {
    let destino = destino?;
    no_ensaio(destino, |e| {
        let n = |a: &AtomicU32| a.load(Ordering::Relaxed) as u64;
        e.aberturas.push(Abertura {
            programa: programa.into(),
            args: args.into(),
            partes: partes.to_vec(),
            destino: tudo_em(destino),
            progresso: (
                vec![
                    n(&p.partes), n(&p.atual), n(&p.apagadas), p.liberados.load(Ordering::Relaxed), n(&p.arquivos), p.lido.load(Ordering::Relaxed),
                    p.total.load(Ordering::Relaxed), p.fase.load(Ordering::Relaxed) as u64, p.modo.load(Ordering::Relaxed) as u64, p.etapa.load(Ordering::Relaxed) as u64,
                ],
                p.fracao(),
                p.gasto.load(Ordering::Relaxed),
            ),
            sobras: sobras(),
        });
        Some("ensaio: o instalador oficial abriria aqui".to_string())
    })
}

fn tudo_em(pasta: &Path) -> Vec<PathBuf> {
    let mut achados = Vec::new();
    let mut pilha = vec![pasta.to_path_buf()];
    while let Some(p) = pilha.pop() {
        for e in std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()) {
            if e.is_dir() { pilha.push(e.clone()); }
            achados.push(e);
        }
    }
    achados.sort();
    achados
}

/// As pastas de trabalho que este processo deixou para trás.
fn sobras() -> Vec<PathBuf> {
    let nosso = format!("vitrine-dodi-{}-", std::process::id());
    std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(&nosso)).map(|e| e.path()).collect()
}

fn md5(b: &[u8]) -> String {
    use md5::Digest;
    md5::Md5::digest(b).iter().map(|b| format!("{b:02x}")).collect()
}

type Arquivos = Vec<(&'static str, Vec<u8>)>;

/// Um FreeArc só guardado, que o nosso leitor de índice abre. O `unarc.dll` não (a soma do descritor é
/// própria dele): quem o desempacota é o `HOSPEDEIRO`.
fn freearc(arquivos: &Arquivos) -> Vec<u8> {
    const SINAL: &[u8] = b"ArC\x01";
    let numero = |n: usize| -> Vec<u8> { std::iter::once(0xff).chain((n as u64).to_le_bytes()).collect() };
    let texto = |t: &str| -> Vec<u8> { t.bytes().chain([0]).collect() };
    let descritor = |tipo: u8, bloco: &[u8]| {
        let mut d = [SINAL, &[tipo * 2], &texto("storing"), &numero(bloco.len()), &numero(bloco.len())].concat();
        d.extend([0; 8]);
        d
    };
    let dados: Vec<u8> = arquivos.iter().flat_map(|(_, b)| b.iter().copied()).collect();
    let partido: Vec<(String, &str)> = arquivos.iter().map(|(n, _)| n.rsplit_once('/').map_or((String::new(), *n), |(p, n)| (p.replace('/', "\\"), n))).collect();
    let mut pastas: Vec<&String> = partido.iter().map(|(p, _)| p).collect();
    pastas.sort();
    pastas.dedup();
    let mut dir = [numero(1), numero(arquivos.len()), texto("storing"), numero(dados.len()), numero(dados.len()), numero(pastas.len())].concat();
    pastas.iter().for_each(|p| dir.extend(texto(p)));
    partido.iter().for_each(|(_, n)| dir.extend(texto(n)));
    partido.iter().for_each(|(p, _)| dir.extend(numero(pastas.iter().position(|q| *q == p).unwrap())));
    arquivos.iter().for_each(|(_, b)| dir.extend(numero(b.len())));
    dir.extend(vec![0; arquivos.len() * 5]);
    let d = descritor(3, &dir);
    let mut rodape = [numero(1), numero(3), texto("storing"), numero(dir.len() + d.len()), numero(dir.len()), numero(dir.len())].concat();
    rodape.extend([0; 4]);
    let fim = descritor(4, &rodape);
    [SINAL, &dados, &dir, &d, &rodape, &fim].concat()
}

fn conta(p: &Path) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let mut f = std::fs::File::open(p).unwrap();
    std::io::copy(&mut f, &mut h).unwrap();
    format!("{:x}", h.finalize())
}

struct Repack {
    raiz: PathBuf,
    setup: PathBuf,
    destino: PathBuf,
    log: PathBuf,
}

const LINHA: &str = r#"cmd /c ""fitgirl2-path\work\fgpack.exe" c10 som som_&&del som&&"fitgirl2-path\x5.exe" som_ som.x5 som&&del som_&&del som.x5""#;
const BAT: &str = "\"fitgirl2-path\\work\\run.exe\" \" \" x \"fitgirl2-path\\work\\l.txt\" 0\r\n";

fn programa(n: usize) -> Vec<u8> {
    [b"MZ".to_vec(), (0..n).map(|i| (i * 31 % 251) as u8).collect()].concat()
}

/// As partes de um jogo que dá certo: o jogo e um idioma num pacote dentro do pacote.
fn boas() -> Vec<(&'static str, Arquivos)> {
    let voz = freearc(&vec![("Voz/ola.wav", b"bom dia".to_vec()), ("Voz/tchau.wav", b"ate mais".to_vec())]);
    vec![
        ("fg-01.bin", vec![("Jogo.exe", programa(3 << 20)), ("Dados/mapa", b"mapa".to_vec())]),
        ("fg-selective-english.bin", vec![("eng.fgpack", voz)]),
    ]
}

fn somas_boas() -> Vec<(String, String)> {
    [("Jogo.exe", programa(3 << 20)), ("Dados/mapa", b"mapa".to_vec()), ("Voz/ola.wav", b"bom dia".to_vec()), ("Voz/tchau.wav", b"ate mais".to_vec())]
        .iter().map(|(n, b)| (n.to_string(), md5(b))).collect()
}

/// O mesmo, com uma correção que a ferramenta de verdade vai recusar, e o roteiro dela.
fn com_roteiro(bat: &str, lista: &str) -> Vec<(&'static str, Arquivos)> {
    let mut p = boas();
    p[0].1.extend([("Dados/som", programa(1 << 16)), ("Dados/som.x5", b"HDIFF13&\0nada disto".to_vec())]);
    p.push(("fg-02.bin", vec![("work/work/build01.bat", bat.into()), ("work/work/l.txt", lista.into()), ("work/work/fgpack.exe", b"MZ nao sou programa".to_vec())]));
    p
}

fn montar(nome: &str, partes: &[(&str, Arquivos)], somas: Vec<(String, String)>) -> Repack {
    let raiz = std::env::temp_dir().join(format!("ensaio-{nome}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&raiz);
    let repack = raiz.join("Jogos").join("Jogo [x]");
    std::fs::create_dir_all(&repack).unwrap();
    let setup = repack.join("setup.exe");
    std::fs::copy(std::env::var("VITRINE_ENSAIO_SETUP").unwrap(), &setup).unwrap();
    for (n, arquivos) in partes {
        std::fs::write(repack.join(n), freearc(arquivos)).unwrap();
        for (a, b) in arquivos.iter().filter(|(a, _)| !a.starts_with("..")) {
            let p = raiz.join("fonte").join(n).join(a);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b).unwrap();
        }
    }
    std::fs::write(repack.join("fg-optional-bonus.bin"), b"trilha").unwrap();
    let r = Repack { destino: raiz.join("Jogos").join("Jogo"), log: raiz.join("setup.log"), setup, raiz };
    ENSAIOS.lock().unwrap_or_else(|e| e.into_inner()).push(Ensaio { raiz: r.raiz.clone(), somas: Some(somas), demora: Some(10), livre: vec![100 << 30], memoria: Some(20 << 30), ..Default::default() });
    r
}

impl Repack {
    fn ajustar(&self, f: impl FnOnce(&mut Ensaio)) { no_ensaio(&self.raiz, |e| { f(e); Some(()) }).unwrap(); }
    fn aberturas(&self) -> Vec<Abertura> { no_ensaio(&self.raiz, |e| Some(std::mem::take(&mut e.aberturas))).unwrap() }
    fn repack(&self) -> Vec<(PathBuf, String)> { tudo_em(self.setup.parent().unwrap()).into_iter().map(|p| { let c = conta(&p); (p, c) }).collect() }
    fn tudo(&self) -> (Resultado, Arc<Progresso>, Vec<(f64, Instant)>) {
        let p = Arc::new(Progresso::default());
        let olho = Olho::abrir(p.clone());
        let r = instalar_tudo(&self.setup, &self.destino, &self.log, false, &p);
        (r, p, olho.fechar())
    }
}

impl Drop for Repack {
    fn drop(&mut self) {
        ENSAIOS.lock().unwrap_or_else(|e| e.into_inner()).retain(|e| e.raiz != self.raiz);
        apagar_pasta(&self.raiz);
    }
}

/// Olha a barra como a tela olha, e guarda cada mudança.
struct Olho(Arc<AtomicBool>, std::thread::JoinHandle<Vec<(f64, Instant)>>);
impl Olho {
    fn abrir(p: Arc<Progresso>) -> Self {
        let fim = Arc::new(AtomicBool::new(false));
        let f = fim.clone();
        Self(fim, std::thread::spawn(move || {
            let mut visto: Vec<(f64, Instant)> = Vec::new();
            loop {
                let acabou = f.load(Ordering::Acquire);
                let total = p.total.load(Ordering::Relaxed);
                let agora = if total > 0 { p.lido.load(Ordering::Relaxed) as f64 / total as f64 } else { 0.0 };
                if acabou || visto.last().is_none_or(|(v, _)| *v != agora) { visto.push((agora, Instant::now())); }
                if acabou { return visto; }
                std::thread::sleep(Duration::from_millis(20));
            }
        }))
    }
    fn fechar(self) -> Vec<(f64, Instant)> {
        self.0.store(true, Ordering::Release);
        self.1.join().unwrap()
    }
}

fn nunca_volta_nem_passa(visto: &[(f64, Instant)]) {
    assert!(visto.windows(2).all(|v| v[1].0 >= v[0].0), "a barra voltou");
    assert!(visto.iter().all(|v| v.0 <= 1.0), "a barra passou de 100%");
}

/// Deu certo: o jogo inteiro, sem marca nossa, e o repack saiu.
#[test]
#[ignore = "VITRINE_ENSAIO_SETUP"]
fn ensaio_o_que_da_certo() {
    let r = montar("certo", &boas(), somas_boas());
    let (fim, _, visto) = r.tudo();
    assert!(fim.ok, "{}", fim.motivo);
    nunca_volta_nem_passa(&visto);
    assert_eq!(visto.last().unwrap().0, 1.0);
    let nomes: Vec<String> = tudo_em(&r.destino).iter().filter(|p| p.is_file()).map(|p| p.strip_prefix(&r.destino).unwrap().to_string_lossy().replace('\\', "/")).collect();
    assert_eq!(nomes, ["Dados/mapa", "Jogo.exe", "Voz/ola.wav", "Voz/tchau.wav"]);
    assert!(r.aberturas().is_empty() && arquivos_diretos(&r.setup).is_empty() && sobras().is_empty());
}

/// Cada recusa: o repack não perde um byte, nada nosso fica, e o instalador oficial começaria IGUAL ao que
/// começa hoje, com a mesma linha de comando e a mesma pasta vazia.
#[test]
#[ignore = "VITRINE_ENSAIO_SETUP"]
fn ensaio_a_recusa_volta_ao_instalador_oficial() {
    let com = |i: usize, extra: (&'static str, Vec<u8>)| { let mut p = boas(); p[i].1.push(extra); p };
    let dentro = |arquivos: Arquivos| { let mut p = boas(); p[1].1[0].1 = freearc(&arquivos); p };
    let sem = |nome: &str| somas_boas().into_iter().filter(|(n, _)| n != nome).collect::<Vec<_>>();
    let mais = |nome: &str, b: &[u8]| somas_boas().into_iter().chain([(nome.to_string(), md5(b))]).collect::<Vec<_>>();
    let trocada: Vec<_> = somas_boas().into_iter().map(|(n, s)| if n == "Dados/mapa" { (n, md5(b"outro")) } else { (n, s) }).collect();
    let bom_roteiro = com_roteiro(BAT, LINHA);
    let mut orfao = com_roteiro(BAT, &LINHA.replace("som", "voz"));
    orfao[0].1.retain(|(n, _)| *n != "nada");
    // (nome, partes, somas, o que o caminho direto disse; vazio: nem começou)
    let casos: Vec<(&str, Vec<(&str, Arquivos)>, Vec<(String, String)>, &str)> = vec![
        ("soma-errada", boas(), trocada, "não bateu"),
        ("arquivo-faltando", boas(), mais("Dados/fim", b"x"), "não trouxe 1"),
        ("arquivo-a-mais", com(0, ("Dados/estranho", b"x".to_vec())), somas_boas(), "não bateu"),
        ("sem-a-soma-de-um", boas(), sem("Voz/ola.wav"), "não bateu"),
        ("sem-lista", boas(), Vec::new(), "última etapa"),
        ("comando-no-bat", com_roteiro(&format!("{BAT}start calc\r\n"), LINHA), somas_boas(), "não conheço o roteiro"),
        ("comando-na-lista", com_roteiro(BAT, &format!("{LINHA}\r\ndel /q C:\\*")), somas_boas(), "não conheço o roteiro"),
        ("caminho-na-lista", com_roteiro(BAT, &LINHA.replace("som", "..\\som")), somas_boas(), "não conheço o roteiro"),
        ("roteiro-de-quem-nao-veio", orfao, somas_boas(), "não veio"),
        ("ferramenta-que-falha", bom_roteiro, somas_boas(), "fgpack.exe"),
        ("correcao-estragada", { let mut p = com_roteiro(BAT, LINHA); p.pop(); p }, somas_boas(), "x5.exe falhou"),
        ("parte-estragada", com(1, ("estragado", b"x".to_vec())), somas_boas(), "corrupted"),
        ("sai-da-pasta-no-pacote", dentro(vec![("../../fora.txt", b"x".to_vec())]), mais("../../fora.txt", b"x"), "não é do jeito"),
        ("absoluto-no-pacote", dentro(vec![("C:/fora.txt", b"x".to_vec())]), somas_boas(), "não é do jeito"),
        ("pacote-por-cima", dentro(vec![("Jogo.exe", b"MZ".to_vec())]), somas_boas(), "Jogo.exe"),
        ("pacote-cortado", { let mut p = boas(); p[1].1[0].1.truncate(60); p }, somas_boas(), "não é do jeito"),
        ("sai-da-pasta", com(0, ("../fora.txt", b"x".to_vec())), somas_boas(), ""),
        ("correcao-sem-dono", com(0, ("Dados/nada.x5", b"HDIFF13".to_vec())), somas_boas(), ""),
        ("dois-iguais", com(1, ("DADOS/MAPA", b"x".to_vec())), somas_boas(), ""),
    ];
    let mut falhas = Vec::new();
    for (nome, partes, somas, disse) in casos {
        let r = montar(nome, &partes, somas);
        conferir_a_volta(nome, &r, disse, &mut falhas);
    }
    // Pouco disco: visto antes de começar, e o que some entre a decisão e o começo. Pouca memória não recusa.
    for (nome, livre, disse) in [("pouco-disco", vec![5 << 30], ""), ("disco-que-some", vec![100 << 30, 5 << 30], "última etapa"),
        ("disco-que-enche", vec![100 << 30, 100 << 30, 100 << 20], "acabou o espaço")] {
        let mut p = boas();
        if nome == "disco-que-enche" { p[1].1.push(("estragado", b"x".to_vec())); }
        let r = montar(nome, &p, somas_boas());
        r.ajustar(|e| e.livre = livre);
        conferir_a_volta(nome, &r, disse, &mut falhas);
    }
    assert!(falhas.is_empty(), "\n{}", falhas.join("\n"));
}

fn conferir_a_volta(nome: &str, r: &Repack, disse: &str, falhas: &mut Vec<String>) {
    let antes = r.repack();
    // O de hoje: direto no instalador oficial.
    let livre = no_ensaio(&r.raiz, |e| Some(e.livre.clone())).unwrap();
    instalar(&r.setup, &r.destino, &r.log, true, &Arc::new(Progresso::default()));
    let hoje = r.aberturas();
    r.ajustar(|e| e.livre = livre);
    let comeco = Instant::now();
    let (fim, _, visto) = r.tudo();
    let agora = r.aberturas();
    let mut confere = |ok: bool, o_que: &str| if !ok { falhas.push(format!("{nome}: {o_que}: {} | {agora:?} | {hoje:?}", fim.motivo)) };
    confere(hoje.len() == 1 && hoje[0].destino.is_empty(), "o de hoje abriria numa pasta vazia");
    confere(agora == hoje, "abriria diferente de hoje");
    confere(r.repack() == antes, "o repack mudou");
    confere(!r.destino.exists() && sobras().is_empty(), "sobrou coisa nossa");
    confere(!r.raiz.join("fora.txt").exists() && !r.raiz.join("Jogos/fora.txt").exists(), "escreveu fora da pasta");
    confere(if disse.is_empty() { !fim.motivo.contains("caminho direto") } else { fim.motivo.contains(disse) }, "o motivo não é o esperado");
    confere(visto.iter().all(|v| v.0 <= 1.0), "a barra passou de 100%");
    println!("{nome}: {:.1} s · {}", comeco.elapsed().as_secs_f64(), fim.motivo);
}

/// Pouca memória: uma faixa, uma tarefa por vez, e o jogo sai igual.
#[test]
#[ignore = "VITRINE_ENSAIO_SETUP"]
fn ensaio_pouca_memoria_termina() {
    let r = montar("memoria", &boas(), somas_boas());
    r.ajustar(|e| e.memoria = Some(1 << 20));
    let (fim, _, visto) = r.tudo();
    assert!(fim.ok, "{}", fim.motivo);
    nunca_volta_nem_passa(&visto);
}

/// A PASTA QUE JÁ TINHA ALGO NÃO É NOSSA: quem instala nela é o setup, e nada dali sai.
#[test]
#[ignore = "VITRINE_ENSAIO_SETUP"]
fn ensaio_pasta_com_algo_da_pessoa() {
    let r = montar("pessoa", &boas(), somas_boas());
    std::fs::create_dir_all(&r.destino).unwrap();
    std::fs::write(r.destino.join("save.dat"), b"100 horas").unwrap();
    let (_, _, _) = r.tudo();
    assert_eq!(r.aberturas().len(), 1, "vai pelo instalador oficial");
    assert_eq!(std::fs::read(r.destino.join("save.dat")).unwrap(), b"100 horas");
    let direto = instalar_direto(&r.setup, &r.destino, true, &Arc::new(Progresso::default()));
    assert!(!direto.ok && direto.motivo.contains("última etapa"), "{}", direto.motivo);
    assert_eq!(tudo_em(&r.destino), [r.destino.join("save.dat")], "nem marca, nem apagado");
}

/// A luz cai enquanto o repack sai: o jogo já está conferido, e a volta só termina de tirar as partes.
#[test]
#[ignore = "VITRINE_ENSAIO_SETUP"]
fn ensaio_queda_enquanto_o_repack_sai() {
    let r = montar("queda", &boas(), somas_boas());
    let (fim, _, _) = r.tudo();
    assert!(fim.ok, "{}", fim.motivo);
    let jogo = tudo_em(&r.destino);
    // De volta ao instante do meio: a primeira parte já saiu, a segunda ainda não.
    std::fs::write(r.destino.join(crate::etapa_final::CONFERIDO), b"").unwrap();
    let resta = r.setup.with_file_name("fg-02.bin");
    std::fs::write(&resta, freearc(&boas().remove(1).1)).unwrap();
    let (fim, _, _) = r.tudo();
    assert!(fim.ok, "{}", fim.motivo);
    assert!(!resta.exists() && r.aberturas().is_empty());
    assert_eq!(tudo_em(&r.destino), jogo);
}

/// PARAR EM CADA FASE: volta rápido, sem processo vivo, sem jogo pela metade, com o repack inteiro; e a
/// instalação seguinte termina.
#[test]
#[ignore = "VITRINE_ENSAIO_SETUP"]
fn ensaio_parar_em_cada_fase() {
    for ms in [0u64, 150, 400, 800, 1200, 1600, 2000, 2600, 3200] {
        let r = montar(&format!("parar-{ms}"), &boas(), somas_boas());
        r.ajustar(|e| e.demora = Some(1000));
        let antes = r.repack();
        let p = Arc::new(Progresso::default());
        let q = p.clone();
        let maestro = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(ms)); q.parar.store(true, Ordering::Release); Instant::now() });
        let fim = instalar_tudo(&r.setup, &r.destino, &r.log, false, &p);
        let agora = Instant::now();
        let pedido = maestro.join().unwrap();
        println!("parar em {ms} ms: {} em {:.2} s", if fim.ok { "já tinha acabado" } else { &fim.motivo }, agora.saturating_duration_since(pedido).as_secs_f64());
        if fim.ok { continue; }
        assert_eq!(fim.motivo, FECHOU);
        assert!(agora.saturating_duration_since(pedido) < Duration::from_secs(3), "demorou a parar");
        assert!(r.repack() == antes && !r.destino.exists() && sobras().is_empty() && r.aberturas().is_empty(), "{:?} {:?}", tudo_em(&r.destino), sobras());
        r.ajustar(|e| e.demora = Some(10));
        let (fim, _, _) = r.tudo();
        assert!(fim.ok, "{}", fim.motivo);
    }
}

/// PELO SERVIÇO DE DOWNLOADS, como a tela pede: o X não interrompe uma instalação (diz por quê), a linha
/// anda de 0 a 100 sem voltar, e o jogo entra na biblioteca.
#[test]
#[ignore = "VITRINE_ENSAIO_SETUP"]
fn ensaio_pela_tela_de_downloads() {
    use crate::download::{Command, Service};
    let r = montar("tela", &boas(), somas_boas());
    r.ajustar(|e| e.demora = Some(1500));
    let raiz = r.raiz.join("Jogos");
    let repack = r.setup.parent().unwrap().to_path_buf();
    std::fs::write(r.raiz.join("baixar.txt"), format!("pasta={}\n", raiz.display())).unwrap();
    std::fs::write(repack.join("vitrine.jogo"), format!("titulo=Jogo\nuri=\nalvo={}\nestado=instalar\n", r.setup.display())).unwrap();
    let servico = Service::start(r.raiz.clone());
    servico.send(Command::Carregar);
    servico.send(Command::Olhando(true));
    let (mut visto, mut pediu, mut disse, mut barra, mut fim) = (0u64, false, String::new(), Vec::new(), None);
    let comeco = Instant::now();
    while fim.is_none() && comeco.elapsed().as_secs() < 60 {
        if let Some(s) = servico.poll(&mut visto) {
            if pediu && s.status.contains("não pode ser interrompida") { disse = s.status.clone(); }
            if let Some(l) = s.linhas.iter().find(|l| l.titulo == "Jogo") {
                if l.rotulo == "INSTALANDO" {
                    barra.push(l.fracao);
                    if l.fracao > 0.2 && !pediu { pediu = true; servico.send(Command::Cancelar(l.id)); servico.send(Command::Pausar(l.id)); }
                } else { fim = Some((l.rotulo.clone(), l.motivo.clone())); }
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    drop(servico);
    println!("fim {fim:?} · disse «{disse}» · {} pontos da barra", barra.len());
    assert_eq!(fim.map(|f| f.0).as_deref(), Some("INSTALADO"));
    assert!(pediu && !disse.is_empty(), "o X responde");
    assert!(barra.windows(2).all(|b| b[1] >= b[0]) && barra.iter().all(|f| *f <= 1.0), "{barra:?}");
    assert!(raiz.join("Jogo").join("Voz/ola.wav").is_file() && !repack.join("fg-01.bin").exists());
}

/// Num repack de verdade, sem apagar nada dele: `VITRINE_ENSAIO_REAL` (o setup) e `VITRINE_ENSAIO_DESTINO`.
/// `VITRINE_ENSAIO_PARAR=segundos` (0: já na última etapa, sozinha), `VITRINE_ENSAIO_JOGO=de-ate`,
/// `VITRINE_ENSAIO_MEMORIA=bytes`, `VITRINE_ENSAIO_LIVRE=bytes`, `VITRINE_ENSAIO_BAIXAR=bytes`.
#[test]
#[ignore = "VITRINE_ENSAIO_REAL e VITRINE_ENSAIO_DESTINO"]
fn ensaio_repack_de_verdade() {
    let var = |n: &str| std::env::var(format!("VITRINE_ENSAIO_{n}")).ok();
    let numero = |n: &str| var(n).and_then(|v| v.parse::<u64>().ok());
    let (setup, destino) = (PathBuf::from(var("REAL").unwrap()), PathBuf::from(var("DESTINO").unwrap()));
    ENSAIOS.lock().unwrap().push(Ensaio { raiz: destino.clone(), livre: numero("LIVRE").into_iter().collect(), memoria: numero("MEMORIA"), ..Default::default() });
    let p = Arc::new(Progresso::default());
    let olho = Olho::abrir(p.clone());
    let comeco = Instant::now();
    let fim = Arc::new(AtomicBool::new(false));
    let mandou: Arc<Mutex<Option<Instant>>> = Default::default();
    let baixando = numero("BAIXAR").map(|n| std::thread::spawn(move || baixar(n)));
    let (q, f, m) = (p.clone(), fim.clone(), mandou.clone());
    let (parar, jogo) = (numero("PARAR"), var("JOGO").and_then(|j| j.split_once('-').map(|(a, b)| (a.parse::<u64>().unwrap(), b.parse::<u64>().unwrap()))));
    let maestro = std::thread::spawn(move || {
        let mut aberto = false;
        while !f.load(Ordering::Acquire) {
            let s = comeco.elapsed().as_secs();
            let sozinha = q.total.load(Ordering::Relaxed) > 0 && q.lido.load(Ordering::Relaxed) >= q.total.load(Ordering::Relaxed) / 5 * 4 && q.atual.load(Ordering::Relaxed) == q.partes.load(Ordering::Relaxed);
            if parar.is_some_and(|x| if x == 0 { sozinha } else { s >= x }) && m.lock().unwrap().is_none() {
                *m.lock().unwrap() = Some(Instant::now());
                q.parar.store(true, Ordering::Release);
            }
            let a = jogo.is_some_and(|(de, ate)| s >= de && s < ate);
            if a != aberto { aberto = a; crate::prioridade::com_jogo(a); println!("jogo {} em {s} s", if a { "aberto" } else { "fechado" }); }
            std::thread::sleep(Duration::from_millis(100));
        }
        crate::prioridade::com_jogo(false);
    });
    let r = instalar_direto(&setup, &destino, false, &p);
    let acabou = Instant::now();
    fim.store(true, Ordering::Release);
    maestro.join().unwrap();
    let visto = olho.fechar();
    println!("ENSAIO {} em {:.1} s · {}", if r.ok { "instalou" } else { "não instalou" }, (acabou - comeco).as_secs_f64(), r.motivo);
    if let Some(m) = *mandou.lock().unwrap() { println!("parou {:.2} s depois do pedido", (acabou - m).as_secs_f64()); }
    nunca_volta_nem_passa(&visto);
    let mut paradas: Vec<(f64, f64, f64)> = visto.windows(2).map(|v| ((v[1].1 - v[0].1).as_secs_f64(), v[0].0 * 100.0, (v[0].1 - comeco).as_secs_f64())).collect();
    paradas.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("maiores paradas da barra (s, %, em): {:.1?}", &paradas[..paradas.len().min(5)]);
    assert!(sobras().is_empty(), "sobrou pasta de trabalho: {:?}", sobras());
    if !r.ok { assert!(!destino.exists(), "sobrou jogo pela metade"); }
    if let Some(b) = baixando { println!("{}", b.join().unwrap()); }
}

/// Um download ao lado, pelo serviço de verdade, de um servidor neste PC, no ritmo de uma internet de 1 Gbit.
fn baixar(tamanho: u64) -> String {
    use std::io::{Read, Write};
    let ouvinte = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let porta = ouvinte.local_addr().unwrap().port();
    let bloco: Arc<Vec<u8>> = Arc::new((0..1usize << 20).map(|i| (i * 31 % 251) as u8).collect());
    let certo = bloco.clone();
    let (servidos, desde) = (Arc::new(AtomicU64::new(0)), Instant::now());
    std::thread::spawn(move || {
        for mut fluxo in ouvinte.incoming().flatten() {
            let (bloco, servidos) = (bloco.clone(), servidos.clone());
            std::thread::spawn(move || {
                let mut pedido = [0u8; 8192];
                let n = fluxo.read(&mut pedido).unwrap_or(0);
                let texto = String::from_utf8_lossy(&pedido[..n]).to_ascii_lowercase();
                let faixa = texto.split("range: bytes=").nth(1).and_then(|t| t.lines().next()).unwrap_or("0-").trim().to_string();
                let (de, ate) = faixa.split_once('-').unwrap_or(("0", ""));
                let de: u64 = de.parse().unwrap_or(0);
                let ate = ate.parse::<u64>().map_or(tamanho, |a| (a + 1).min(tamanho));
                let _ = write!(fluxo, "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {de}-{}/{tamanho}\r\nETag: \"a\"\r\nConnection: close\r\n\r\n", ate - de, ate - 1);
                let mut onde = de;
                while onde < ate {
                    let i = (onde % (1 << 20)) as usize;
                    let n = ((1 << 20) - i).min((ate - onde) as usize);
                    if fluxo.write_all(&bloco[i..i + n]).is_err() { return; }
                    onde += n as u64;
                    let ja = servidos.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
                    std::thread::sleep(Duration::from_secs_f64(ja as f64 / 115e6).saturating_sub(desde.elapsed()));
                }
            });
        }
    });
    let raiz = std::env::temp_dir().join(format!("ensaio-baixar-{}", std::process::id()));
    std::fs::create_dir_all(&raiz).unwrap();
    let servico = crate::download::Service::start(raiz.clone());
    servico.send(crate::download::Command::Carregar);
    servico.send(crate::download::Command::Olhando(true));
    servico.send(crate::download::Command::Enfileirar { titulo: "Outro".into(), uri: format!("http://127.0.0.1:{porta}/outro.dat") });
    let comeco = Instant::now();
    let (mut visto, mut ultima) = (0, String::new());
    let achado = loop {
        if let Some(r) = servico.poll(&mut visto) { ultima = format!("{:?} {}", r.linhas.iter().map(|l| format!("{} {}", l.rotulo, l.percentual)).collect::<Vec<_>>(), r.status); }
        let inteiro = tudo_em(&raiz).into_iter().find(|p| p.is_file() && !p.to_string_lossy().contains("parcial") && std::fs::metadata(p).is_ok_and(|m| m.len() == tamanho));
        if inteiro.is_some() || comeco.elapsed().as_secs() > 400 { break inteiro; }
        std::thread::sleep(Duration::from_millis(200));
    };
    let levou = comeco.elapsed().as_secs_f64();
    drop(servico);
    let igual = achado.as_ref().is_some_and(|p| {
        let mut f = std::fs::File::open(p).unwrap();
        let mut b = vec![0u8; 1 << 20];
        let mut resta = tamanho;
        while resta > 0 {
            let n = (1u64 << 20).min(resta) as usize;
            if f.read_exact(&mut b[..n]).is_err() || b[..n] != certo[..n] { return false; }
            resta -= n as u64;
        }
        true
    });
    apagar_pasta(&raiz);
    format!("DOWNLOAD de {} MB: inteiro {} em {levou:.1} s ({:.0} MB/s) {}", tamanho >> 20, igual, (tamanho >> 20) as f64 / levou, if igual { "" } else { &ultima })
}

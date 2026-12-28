//! Os jogos da conta baixados pela Loja do Windows, sem abrir o app Xbox.
//!
//! POR QUE A LOJA E NÃO O CAMINHO DIRETO (`xodus-cli streaming`): o caminho direto põe o
//! jogo numa pasta comum e, para abrir, descriptografa o executável e troca o
//! `xgameruntime.dll` da Microsoft pelo aberto. Jogo com anti-cheat (Gears of War: E-Day,
//! com Easy Anti-Cheat) recusa isso, e jogo de outra loja no Game Pass (Ubisoft+, EA Play)
//! chega só como um marcador de 10 MB. A Loja do Windows instala o pacote de verdade,
//! registrado no Gaming Services, como o app Xbox faz: o jogo abre pelo próprio Windows,
//! com o runtime e o anti-cheat originais, e a Loja o mantém atualizado sozinha.
//!
//! É O MESMO PEDIDO DO APP XBOX: `AppInstallManager.StartAppInstallAsync(produto)`. A conta é
//! a que está na Loja do Windows deste PC.
//!
//! CIFRADO DO COMEÇO AO FIM. O Windows baixa o MSIXVC como a Microsoft o serve, os Serviços de
//! Jogos o montam cifrado em `<disco>:\XboxGames`, e a chave vem da licença da conta: o executável
//! não se deixa ler nem copiar, e só roda aberto pelo Windows. Nada aqui o descriptografa. É sempre
//! o primeiro caminho; o direto só entra se a pessoa o escolher, quando a Loja recusa por falta da
//! conta (ver `Falha::conta` e `xbox_loja::baixar_direto`).
//!
//! Como no app Xbox: sem os Serviços de Jogos, eles são instalados antes; e o jogo vai para o disco
//! da pasta de jogos escolhida em Downloads.
//!
//! DIRETO NA API DELA (`loja_api`), sem PowerShell. Pausar, retomar e cancelar acham o item de novo
//! pelo produto: nenhum objeto da Loja fica guardado deste lado.

use crate::loja_api::{Andamento, Item, Loja, Recusa, SEM_RESPOSTA};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Onde o pedido está, do jeito que a barra mostra.
#[derive(Clone, Debug, PartialEq)]
pub struct Passo {
    pub pct: f32,
    pub etapa: &'static str,
    pub bytes_por_segundo: u64,
    pub pausado: bool,
}

/// Os Serviços de Jogos da Microsoft: sem eles o Windows não monta um jogo do Xbox.
const SERVICOS: (&str, &str) = ("9MWPM2CQNLHN", "Microsoft.GamingServices_8wekyb3d8bbwe");

/// O que se quer da Loja.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pedido {
    Instalar,
    /// A versão nova de um jogo que ela já instalou.
    Atualizar,
    /// Só acompanhar o que já está na fila (pedido antes, ou pelo app Xbox).
    Acompanhar,
}

/// O que terminou: a família do pacote (o catálogo às vezes não a diz) e a pasta.
#[derive(Clone, Debug, PartialEq)]
pub struct Pronto { pub familia: String, pub pasta: PathBuf }

/// Por que não deu. Motivo vazio: a pessoa cancelou.
#[derive(Clone, Debug, PartialEq)]
pub struct Falha {
    pub motivo: String,
    /// A Loja recusou o pedido por causa da conta (nenhuma nela, ou uma sem o jogo).
    pub conta: bool,
}

impl From<String> for Falha { fn from(motivo: String) -> Self { Falha { motivo, conta: false } } }
impl From<&str> for Falha { fn from(motivo: &str) -> Self { motivo.to_string().into() } }

/// A recusa é da conta? Os códigos de "não tem o jogo" são certos; os de quando não há conta
/// nenhuma variam com o Windows, então vale tudo o que não tem outro motivo conhecido: disco,
/// rede, produto e sem código.
fn por_conta(codigo: i32) -> bool {
    let c = codigo as u32;
    !matches!(c, 0 | 0x8007_0070 | 0x8019_0194 | 0x8024_0438 | 0x8024_402C | 0x8007_2EE7)
}

/// O jogo instalado pela Loja: o alvo de abrir (`shell:appsFolder\...`) e a pasta.
pub fn instalado(familia: &str) -> Option<(String, PathBuf)> {
    crate::installed_package::instalado(familia)
}

/// Só letras e números.
fn produto_valido(produto: &str) -> bool {
    !produto.is_empty() && produto.len() <= 32 && produto.chars().all(|c| c.is_ascii_alphanumeric())
}

/// `Nome.Do.Pacote_8wekyb3d8bbwe`, o nome do pacote sem a versão. Vazia: ainda não se sabe.
fn familia_valida(familia: &str) -> bool {
    familia.len() <= 160 && familia.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// O disco da pasta de jogos ("D:"), quando não é o do Windows. Uma pasta de rede não serve.
fn disco_de(pasta: &std::path::Path, do_windows: &str) -> Option<String> {
    let texto = pasta.to_string_lossy();
    let mut c = texto.chars();
    let (letra, dois) = (c.next()?, c.next()?);
    let disco = format!("{}:", letra.to_ascii_uppercase());
    (letra.is_ascii_alphabetic() && dois == ':' && !disco.eq_ignore_ascii_case(do_windows.trim_end_matches('\\'))).then_some(disco)
}

/// Os produtos na fila da Loja agora: (produto, é uma atualização, está parado).
pub fn fila() -> Vec<(String, bool, bool)> {
    let Ok(itens) = Loja::nova().and_then(|l| l.itens()) else { return Vec::new() };
    itens.iter().filter_map(|i| na_fila(i.produto(), i.atualiza(), i.agora().ok()?.estado)).collect()
}

fn na_fila(id: String, atualiza: bool, estado: &str) -> Option<(String, bool, bool)> {
    (produto_valido(&id) && !acabou(estado)).then(|| (id, atualiza, estado == "ReadyToDownload" || pausado(estado)))
}

fn acabou(estado: &str) -> bool { matches!(estado, "Completed" | "Canceled" | "Error") }

fn etapa(estado: &str) -> &'static str {
    match estado {
        "Pending" | "Starting" | "ReadyToDownload" => "na fila da Loja do Windows",
        "AcquiringLicense" => "pegando a licença",
        "RestoringData" => "restaurando dados",
        "Installing" => "instalando",
        "Completed" => "instalado",
        "Paused" => "pausado",
        "PausedLowBattery" => "pausado: bateria fraca",
        "PausedWiFiRecommended" | "PausedWiFiRequired" => "pausado: esperando Wi-Fi",
        _ => "baixando pela Loja do Windows",
    }
}

fn pausado(estado: &str) -> bool {
    estado.starts_with("Paused")
}

/// Um erro da Loja em palavras. Os códigos são os que a Loja devolve no item.
fn motivo(codigo: i32) -> String {
    match codigo as u32 {
        0x803F_8001 | 0x803F_6107 => "a conta da Loja do Windows não tem este jogo (entre na Loja com a conta que tem o jogo ou o Game Pass)".into(),
        0x8007_0070 => "falta espaço no disco".into(),
        0x8019_0194 => "a Loja do Windows não achou este jogo".into(),
        0x8024_0438 | 0x8024_402C | 0x8007_2EE7 => "a Loja do Windows ficou sem internet".into(),
        0 => "a Loja do Windows parou sem dizer por quê".into(),
        c => format!("a Loja do Windows recusou (erro 0x{c:08X})"),
    }
}

/// Espera o pacote se registrar depois que a Loja termina (leva uns segundos).
fn esperar_registro(familia: &str) -> Option<PathBuf> {
    let inicio = Instant::now();
    while inicio.elapsed() < Duration::from_secs(60) {
        if let Some(pasta) = crate::installed_package::pasta(familia) { return Some(pasta); }
        std::thread::sleep(Duration::from_secs(2));
    }
    None
}

/// Pede o jogo à Loja e acompanha até o fim. `passo` recebe o andamento; `ativo` diz se
/// a pessoa ainda quer o download (cancelado, volta logo). `jogos`: a pasta escolhida em
/// Downloads, de que só o disco importa: a pasta quem escolhe é o Windows (`XboxGames`).
pub fn baixar(produto: &str, familia: &str, pedido: Pedido, jogos: &std::path::Path, passo: &dyn Fn(Passo), ativo: &dyn Fn() -> bool) -> Result<Pronto, Falha> {
    if pedido == Pedido::Instalar {
        if let Some((_, pasta)) = instalado(familia) { return Ok(Pronto { familia: familia.into(), pasta }); }
        if produto_valido(produto) && crate::installed_package::pasta(SERVICOS.1).is_none() {
            // Como o app Xbox na primeira vez. Se não der, o motivo é este, e não o do jogo.
            let antes = |p: Passo| passo(Passo { etapa: "instalando os Serviços de Jogos da Microsoft", ..p });
            pedir(SERVICOS.0, SERVICOS.1, Pedido::Instalar, None, &antes, ativo)
                .map_err(|e| if e.motivo.is_empty() { e } else { Falha { motivo: format!("faltam os Serviços de Jogos da Microsoft: {}", e.motivo), ..e } })?;
        }
    }
    let sistema = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let disco = disco_de(jogos, &sistema).filter(|_| pedido == Pedido::Instalar);
    pedir(produto, familia, pedido, disco.as_deref(), passo, ativo)
}

fn pedir(produto: &str, familia: &str, pedido: Pedido, disco: Option<&str>, passo: &dyn Fn(Passo), ativo: &dyn Fn() -> bool) -> Result<Pronto, Falha> {
    if !produto_valido(produto) || !familia_valida(familia) {
        return Err("produto inválido".into());
    }
    let loja = Loja::nova().map_err(|e| format!("não consegui falar com a Loja do Windows: {}", e.message()))?;
    let mut achada = familia.to_string();
    let terminou = |familia: String| esperar_registro(&familia).map(|pasta| Pronto { familia, pasta })
        .ok_or_else(|| Falha::from("a Loja do Windows terminou, mas o jogo não apareceu instalado"));
    let item = match achar_ou_pedir(&loja, produto, familia, pedido, disco) {
        Ok(Some(i)) => i,
        Ok(None) => return if ativo() { terminou(achada) } else { Err("".into()) },
        Err(_) if !ativo() => return Err("".into()),
        Err(Recusa::Nossa(motivo)) => return Err(motivo.into()),
        Err(Recusa::Dela(e)) => return Err(recusado(&e)),
    };
    let (mut anterior, mut taxa) = (None::<(Instant, u64)>, 0u64);
    loop {
        if !ativo() { return Err("".into()); }
        let a = item.agora().map_err(|e| recusado(&e))?;
        if achada.is_empty() {
            let f = item.familia();
            if familia_valida(&f) { achada = f; }
        }
        match a.estado {
            "Completed" => return terminou(achada),
            "Canceled" => return Err("cancelado na Loja do Windows".into()),
            "Error" => return Err(Falha { motivo: motivo(a.erro), conta: por_conta(a.erro) }),
            _ => {}
        }
        passo(andar(&a, &mut anterior, &mut taxa));
        // Saiu da fila sem dizer o fim: ele já se instalou.
        if matches!(loja.item(produto), Ok(None)) { return terminou(achada); }
        // Uma linha por segundo; o cancelamento não espera por ela.
        for _ in 0..10 {
            if !ativo() { return Err("".into()); }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// O item na fila da Loja, pedido agora se ainda não estava. `None`: não há o que baixar.
fn achar_ou_pedir(loja: &Loja, produto: &str, familia: &str, pedido: Pedido, disco: Option<&str>) -> Result<Option<Item>, Recusa> {
    if let Some(i) = loja.item(produto)? {
        // Já na fila e parado (uma atualização à espera, um download pausado ou que falhou): pedir é mandar seguir.
        if pedido != Pedido::Acompanhar && i.agora().is_ok_and(|a| pausado(a.estado) || matches!(a.estado, "ReadyToDownload" | "Error")) && i.seguir() {
            std::thread::sleep(Duration::from_millis(1500));
        }
        return Ok(Some(i));
    }
    match pedido {
        Pedido::Acompanhar => return Ok(None),
        Pedido::Atualizar => return Ok(loja.atualizar(familia)?),
        Pedido::Instalar => {}
    }
    if !loja.permitido(produto)? { return Err(Recusa::Nossa("a Loja do Windows não deixa instalar este jogo neste PC".into())); }
    loja.instalar(produto, disco).map(Some)
}

/// O andamento para a barra. A Loja entrega em rajadas: a velocidade é uma média curta.
fn andar(a: &Andamento, anterior: &mut Option<(Instant, u64)>, taxa: &mut u64) -> Passo {
    let agora = Instant::now();
    if let Some((t, b)) = *anterior {
        let dt = agora.duration_since(t).as_secs_f64();
        if dt > 0.0 && a.feito >= b {
            let instante = ((a.feito - b) as f64 / dt) as u64;
            *taxa = if *taxa == 0 { instante } else { (*taxa * 2 + instante) / 3 };
        }
    }
    *anterior = Some((agora, a.feito));
    let pausado = pausado(a.estado);
    if pausado { *taxa = 0; }
    Passo { pct: (a.pct as f32).clamp(0.0, 100.0), etapa: etapa(a.estado), bytes_por_segundo: *taxa, pausado }
}

/// A Loja não aceitou o pedido: o motivo em palavras, e se é por causa da conta.
fn recusado(e: &windows::core::Error) -> Falha {
    if e.code() == SEM_RESPOSTA {
        // Sem conta, a Loja pode ficar esperando um login que ninguém vê.
        return Falha { motivo: "a Loja do Windows não respondeu em dois minutos".into(), conta: true };
    }
    let (codigo, texto) = (e.code().0, e.message());
    let motivo = match codigo as u32 {
        0x803F_8001 | 0x803F_6107 | 0x8007_0070 | 0x8019_0194 | 0x8024_0438 | 0x8024_402C | 0x8007_2EE7 => motivo(codigo),
        _ if !texto.trim().is_empty() => format!("a Loja do Windows recusou o pedido: {} (0x{:08X})", texto.trim(), codigo as u32),
        _ => motivo(codigo),
    };
    Falha { motivo, conta: por_conta(codigo) }
}

fn no_item(produto: &str, acao: impl Fn(&Item) -> bool) -> bool {
    produto_valido(produto) && Loja::nova().and_then(|l| l.item(produto)).ok().flatten().is_some_and(|i| acao(&i))
}

/// Pausa ou retoma o download do produto na Loja. `false` quando ele não está lá.
pub fn pausar(produto: &str, pausar: bool) -> bool {
    no_item(produto, |i| if pausar { i.pausar() } else { i.seguir() })
}

/// Cancela o download do produto na Loja. `false` quando ele não está lá.
pub fn cancelar(produto: &str) -> bool {
    no_item(produto, Item::cancelar)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_erros_da_loja_viram_frase() {
        assert!(motivo(0x803F_8001u32 as i32).contains("não tem este jogo"));
        assert_eq!(motivo(0x8007_0070u32 as i32), "falta espaço no disco");
        assert_eq!(motivo(0x8000_4005u32 as i32), "a Loja do Windows recusou (erro 0x80004005)");
        // Só a recusa da conta oferece o outro caminho.
        let c = |c: u32| por_conta(c as i32);
        assert!(c(0x803F_8001) && c(0x803F_6107) && c(0x8007_0520));
        assert!(!c(0) && !c(0x8007_0070) && !c(0x8019_0194) && !c(0x8007_2EE7));
    }

    #[test]
    fn estados_da_loja_na_barra() {
        assert!(pausado("Paused") && pausado("PausedWiFiRequired") && !pausado("Downloading"));
        assert_eq!(etapa("Downloading"), "baixando pela Loja do Windows");
        assert_eq!(etapa("AcquiringLicense"), "pegando a licença");
    }

    #[test]
    fn so_aceita_um_produto_de_verdade() {
        assert!(produto_valido("9N4PT8HGCDHQ"));
        assert!(!produto_valido("9N4'; rm"));
        assert!(!produto_valido(""));
        assert!(familia_valida("Microsoft.Fairlightbasegame_8wekyb3d8bbwe") && familia_valida("") && !familia_valida("a'; rm"));
    }

    #[test]
    fn o_jogo_vai_para_o_disco_da_pasta_de_jogos() {
        let d = |p: &str| disco_de(std::path::Path::new(p), "C:");
        assert_eq!(d("d:\\Jogos").as_deref(), Some("D:"));
        assert_eq!((d("C:\\Vitrine"), d("c:\\"), d("\\\\nas\\jogos"), d("")), (None, None, None, None));
    }

    #[test]
    fn a_fila_da_loja_vira_linhas() {
        let v: Vec<_> = [("9N4PT8HGCDHQ", false, "Downloading"), ("9MV0B5HZVK9Z", true, "ReadyToDownload"), ("9P5Z076K079H", false, "Completed"), ("", false, "Pending"), ("9A", true, "Paused")]
            .into_iter().filter_map(|(id, nova, e)| na_fila(id.into(), nova, e)).collect();
        assert_eq!(v, [("9N4PT8HGCDHQ".to_string(), false, false), ("9MV0B5HZVK9Z".into(), true, true), ("9A".into(), true, true)]);
    }

    /// O Gears of War: E-Day que a Loja instalou neste PC é achado pela família do pacote,
    /// e pedir de novo volta na hora com a pasta, sem falar com a Loja.
    #[test]
    #[ignore = "precisa do E-Day instalado pela Loja do Windows"]
    fn o_e_day_da_loja_esta_instalado() {
        let (alvo, pasta) = instalado("Microsoft.Fairlightbasegame_8wekyb3d8bbwe").expect("não achei o E-Day");
        println!("{alvo} | {}", pasta.display());
        assert!(alvo.starts_with("shell:appsFolder\\Microsoft.Fairlightbasegame_8wekyb3d8bbwe!"));
        assert!(crate::xbox_loja::title_id(&pasta.join("MicrosoftGame.Config")).is_some());
        let familia = "Microsoft.Fairlightbasegame_8wekyb3d8bbwe";
        assert_eq!(baixar("9N4PT8HGCDHQ", familia, Pedido::Instalar, std::path::Path::new("C:\\Jogos"), &|_| {}, &|| true), Ok(Pronto { familia: familia.into(), pasta: pasta.clone() }));
        // CIFRADO: o executável do jogo instalado assim não se deixa ler, nem por um administrador.
        assert!(std::fs::read(pasta.join("start_protected_game.exe")).is_err());
    }

    /// Lê, só de leitura, o que a fila da Loja tem agora (sem pedir nada).
    #[test]
    #[ignore = "fala com a Loja do Windows deste PC"]
    fn a_fila_da_loja_responde() {
        // Como era: um PowerShell por pergunta.
        let script = "$null = [Windows.ApplicationModel.Store.Preview.InstallControl.AppInstallManager, Windows.ApplicationModel.Store.Preview, ContentType = WindowsRuntime]; $m = New-Object Windows.ApplicationModel.Store.Preview.InstallControl.AppInstallManager; 'itens: ' + @($m.AppInstallItems).Count";
        for vez in 1..=3 {
            let t = Instant::now();
            let s = std::process::Command::new("powershell.exe").args(["-NoProfile", "-NonInteractive", "-Command", script]).output().unwrap();
            let antes = t.elapsed();
            let deles: usize = String::from_utf8_lossy(&s.stdout).trim().strip_prefix("itens: ").unwrap().parse().unwrap();
            let t = Instant::now();
            let nossos = Loja::nova().unwrap().itens().unwrap();
            println!("{vez}: PowerShell {antes:.0?}, API {:.1?}, {deles} itens, {:?}", t.elapsed(), fila());
            assert_eq!(nossos.len(), deles);
        }
        // Em dia, e fora da fila: não há o que acompanhar.
        assert!(Loja::nova().unwrap().item("9ZZZZZZZZZZZ").unwrap().is_none());
    }

    /// Um produto que não existe: a Loja recusa e o motivo chega em palavras (nada instala).
    #[test]
    #[ignore = "fala com a Loja do Windows deste PC"]
    fn produto_que_nao_existe_e_recusado() {
        let passos = std::cell::RefCell::new(Vec::new());
        // Sem disco, e com o disco do Windows dito às claras (o pedido com `AppInstallOptions`).
        for disco in [None, Some("C:")] {
            let fim = pedir("9ZZZZZZZZZZZ", "Vitrine.NaoExiste_0000000000000", Pedido::Instalar, disco, &|p| passos.borrow_mut().push(p), &|| true);
            println!("{disco:?}: {fim:?} | passos: {:?}", passos.borrow());
            let erro = fim.expect_err("produto inexistente não pode instalar");
            assert!(!erro.motivo.is_empty() && !erro.conta && erro.motivo != "a Loja do Windows parou de responder", "{erro:?}");
        }
    }
}

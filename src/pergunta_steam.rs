//! A PERGUNTA DA STEAM ANTES DO JOGO: "como você quer iniciar?", o contrato de uso, o save da nuvem em
//! conflito. A Steam para e espera, numa janela dela, sem pedir a frente. A tela "Abrindo" cobria essa
//! janela, e quem estava no controle esperava para sempre (visto com o Dying Light, que tem o jogo e o
//! "Custom Game").
//!
//! COMO SE SABE. A Steam escreve cada passo da abertura em `logs/console_log.txt`: "waiting for user
//! response to X" quando para, e "continues" ou o passo seguinte quando anda. A janela sozinha não basta:
//! a do "Iniciando…" aparece em toda abertura e não pergunta nada. Dois desses passos (`CreatingProcess`,
//! `ShowInterstitials`) a Steam responde sozinha no mesmo segundo: só conta a espera que dura.
//!
//! O JEITO DE INICIAR O MATRIX JÁ PERGUNTOU antes, na tela dele (ver `inicio_steam`). Isto é para o que
//! sobra: o contrato de uso, o save em conflito, e o jogo cuja ficha não se leu.
//!
//! O QUE SE FAZ: a janela dela vem para a tela do console, com o controle de mouse, como qualquer
//! janela que aparece por cima. Quem responde é a pessoa.
use crate::bridge_model::Target;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

/// A espera mais curta que é mesmo da pessoa.
const DURA: Duration = Duration::from_millis(1200);
/* O REGISTRO DELA FICA ABERTO, e a cada volta do laço se pergunta só o tamanho dele. O aviso do Windows
 * para pasta que muda (`ReadDirectoryChangesW`) foi medido em 28/12/2026 e chega centenas de
 * milissegundos depois de a linha já estar lá. Isto é a garantia: outro arquivo no lugar, janela que demorou. */
const A_CADA: Duration = Duration::from_millis(500);
/// Com ela perguntando, a janela dela é procurada mais de perto.
const DE_PERTO: Duration = Duration::from_millis(100);
/// Um pouco do que já estava escrito: a Steam pode ter andado antes de o vigia nascer.
const ANTES: u64 = 4096;
/// Sem janela só da pergunta por este tempo: ela está dentro da janela principal da Steam.
const NA_PRINCIPAL: Duration = Duration::from_millis(2500);
/// Sem nenhum passo por este tempo, com uma janela da Steam aberta: ela quer alguma coisa que não está
/// no registro (entrar na conta, atualizar). A janela vem.
const CALADA: Duration = Duration::from_secs(10);
/// O instalador da primeira vez passa disto quando trava (o .NET 3.5 no Windows 11, visto com o Hotline
/// Miami: ele nunca termina, e o jogo nunca abria).
const INSTALA: Duration = Duration::from_secs(20);
/// O bastante por leitura; o resto fica para a próxima.
const TANTO: u64 = 256 * 1024;

pub struct Vigia {
    appid: u32,
    nome: String,
    arquivo: PathBuf,
    lido: u64,
    /// O fim de uma linha que ainda não chegou inteira.
    resto: Vec<u8>,
    esperando: Option<Instant>,
    /// O que ela perguntou, com o nome do passo dela ("ShowInterstitials").
    tipo: String,
    passos: u32,
    /// Quando foi o último passo, e se dali em diante é o jogo que está abrindo.
    ultimo: Instant,
    com_o_jogo: bool,
    /// Desde quando ela está instalando uma peça do jogo.
    instalando: Option<Instant>,
    /// A Steam desistiu de abrir: o número do erro e o detalhe dela.
    falha: Option<(u32, String)>,
    ocupado: u32,
    conferido: Option<Instant>,
    /// O registro aberto, para saber se ele cresceu sem abri-lo de novo.
    aberto: Option<std::fs::File>,
    /// Quando as janelas dela foram olhadas, e se de lá para cá ela andou ou passou a esperar.
    olhada: Option<Instant>,
    novidade: bool,
    dita: bool,
    /// As janelas já trazidas: a que a pessoa minimizou não volta sozinha.
    trazidas: Vec<u64>,
    /// O que a Steam escreveu antes disto é de outro pedido ("2026-12-28 04:19:36"; vazio: vale tudo).
    desde: String,
}

/// A linha é de antes de `desde`. As datas do registro se comparam como texto.
fn velha(linha: &str, desde: &str) -> bool {
    linha.strip_prefix("[2").and_then(|_| linha.get(1..20)).is_some_and(|quando| quando < desde)
}

/// O que esta linha diz da abertura deste jogo. `Some(true)`: a Steam parou para perguntar.
fn passo(linha: &str, appid: u32) -> Option<bool> {
    /* PEDIDO JÁ COM A RESPOSTA, A STEAM NÃO ESCREVE PASSO NENHUM: só que o processo do jogo nasceu. Sem
     * esta linha o Matrix achava que ela não tinha andado e pedia de novo aos 10 s, e a pergunta aparecia
     * por cima do jogo que já estava na tela (medido em 27/12/2026: BERSERK, Dying Light e Black Myth). */
    if let Some((_, resto)) = linha.split_once("Game process added : AppID ") {
        return (resto.split_whitespace().next()?.parse() == Ok(appid)).then_some(false);
    }
    let resto = linha.split_once("GameAction [AppID ")?.1;
    let (id, resto) = resto.split_once(',')?;
    if id.trim().parse() != Ok(appid) { return None; }
    Some(resto.contains(" waiting for user response to "))
}

/// O último processo do jogo saiu.
fn saiu(linha: &str, appid: u32) -> bool {
    linha.split_once("Game process removed: AppID ").and_then(|(_, r)| r.split_whitespace().next()).is_some_and(|n| n.parse() == Ok(appid))
}

/// O passo que espera resposta: `... waiting for user response to ShowEula ""`.
fn pedido(linha: &str) -> String {
    let Some((_, r)) = linha.split_once(" waiting for user response to ") else { return String::new() };
    let mut p = r.split_whitespace();
    let passo = p.next().unwrap_or_default();
    // O save da nuvem tem três perguntas diferentes: qual delas vem no detalhe.
    match p.next().map(|d| d.trim_matches('"')).filter(|d| passo == "SynchronizingCloud" && !d.is_empty()) {
        Some(d) => format!("{passo} {d}"),
        None => passo.to_string(),
    }
}

/// A Steam desistiu: `... : LaunchApp failed with AppError_16 with "detalhe"`.
fn erro(linha: &str) -> Option<(u32, String)> {
    let r = linha.split_once(" failed with AppError_")?.1;
    let n: String = r.chars().take_while(char::is_ascii_digit).collect();
    let detalhe = r.split_once('"').map(|(_, d)| d.trim_end().trim_end_matches('"').to_string()).unwrap_or_default();
    Some((n.parse().ok()?, detalhe))
}

/// O jogo ainda está aberto para a Steam (acabou de fechar, quase sempre).
pub const JA_ABERTO: u32 = 16;

/* POR QUE A STEAM NÃO ABRIU, na tela do Matrix. Antes era uma janela de erro dela. Os números são os da
 * tela da Steam (`Steam_AppUpdateError_N`, lidos em 27/12/2026). */
pub fn motivo(n: u32, detalhe: &str) -> String {
    let d = detalhe.trim();
    let t = match n {
        5 if d == "FamilySharing" => "Este jogo é da família na Steam, e a cópia está em uso por outra pessoa.",
        5 => "Esta conta da Steam não tem este jogo.",
        6 | 7 | 21 => "A Steam está sem conexão. Confira a internet e tente de novo.",
        8 | 25 => "Este jogo ainda não foi lançado.",
        10 => "O disco deu erro ao ler o jogo. Verifique os arquivos dele na Steam.",
        11 | 38 => "A Steam não conseguiu gravar na pasta do jogo.",
        12 | 43 => return if d.is_empty() { "Falta espaço no disco para este jogo.".into() } else { format!("Falta espaço no disco para este jogo ({d}).") },
        13 | 27 | 31 | 36 | 40 | 42 | 49 | 50 => "Há arquivos do jogo faltando ou estragados. Mande a Steam verificar os arquivos dele.",
        14 | 15 | 52 | 53 => "O disco onde este jogo está instalado não está ligado.",
        JA_ABERTO => "A Steam ainda vê este jogo aberto. Espere ele terminar de fechar e tente de novo.",
        17 => return if d.is_empty() { "Falta uma peça da Steam que este jogo usa.".into() } else { format!("Este jogo precisa de outro instalado: {d}.") },
        18 => "Este jogo não está instalado.",
        19 | 2 | 3 | 4 => "Este jogo tem uma atualização para baixar antes de abrir.",
        20 | 39 => "A Steam está ocupada com os arquivos deste jogo. Tente de novo daqui a pouco.",
        26 => "Este jogo não está liberado no seu país.",
        28 => "O executável do jogo sumiu. Mande a Steam verificar os arquivos dele.",
        29 | 41 => "Este jogo não roda neste Windows.",
        30 => "Este jogo precisa estar num disco NTFS.",
        32 => "Os downloads estão desligados na Steam, e este jogo precisa baixar algo.",
        33 => "A biblioteca da família está em uso por outra pessoa.",
        34 => "A compra deste jogo ainda está pendente na Steam.",
        35 => "Esta conta da Steam está jogando em outro lugar.",
        45 | 48 | 56 => "O controle dos pais da Steam bloqueou este jogo.",
        46 => return if d.is_empty() { "O Windows não deixou o jogo abrir.".into() } else { format!("O Windows não deixou o jogo abrir: {d}.") },
        47 => "A Steam precisa ser atualizada antes de abrir este jogo.",
        _ => return if d.is_empty() { format!("A Steam não conseguiu abrir este jogo (erro {n}).") } else { format!("A Steam não conseguiu abrir este jogo (erro {n}: {d}).") },
    };
    t.into()
}

/* OS AVISOS DA STEAM QUE NÃO PEDEM ESCOLHA, só um "continuar". A lista é a da tela dela, lida em
 * 27/12/2026. O contrato, o jeito de abrir e o save em conflito têm mais de uma resposta e não entram. */
fn aviso(tipo: &str) -> Option<(&'static str, &'static str)> {
    Some(match tipo {
        "ShowInterstitials" => ("A Steam não achou um controle", "Este jogo foi feito para jogar com controle, e a Steam não está vendo nenhum ligado neste PC.\n\nLigue o controle e abra o jogo de novo, ou jogue assim mesmo, com o teclado e o mouse."),
        "RunningInstallScript" => ("Um instalador do jogo falhou", "A Steam tentou instalar uma peça que o jogo pede (DirectX, Visual C++ e parecidos), e não conseguiu.\n\nMuitas vezes a peça já está no PC e o jogo abre normalmente."),
        "ShowGameArgs" => ("Este jogo está abrindo com parâmetros", "Quem pediu para abrir mandou parâmetros junto. Se foi você, ou um atalho seu, pode continuar."),
        "ShowVROculusOnly" => ("Este jogo é de realidade virtual", "Ele pede uns óculos que a Steam não está vendo, e pode não funcionar neste PC."),
        "ShowCDKey" => ("Este jogo tem uma chave de ativação", "O jogo pode pedir essa chave na primeira vez. Na Steam ela aparece na página do jogo, em Gerenciar, Chaves do produto."),
        "SynchronizingCloud syncfailed" => ("O save da nuvem não chegou", "A Steam não conseguiu conversar com a nuvem. Se você jogou em outro PC, o progresso de lá pode não estar aqui.\n\nDá para jogar com o save que está neste PC."),
        "SynchronizingCloud pendingcloudsessions" => ("Outro PC ainda não mandou o save", "Você jogou este jogo em outro PC, e o progresso de lá ainda não subiu para a nuvem.\n\nSe jogar agora, vai ser com o save antigo, e depois a Steam pede para escolher um dos dois. Para não perder nada, ligue o outro PC e espere a Steam dele terminar."),
        _ => return None,
    })
}

impl Vigia {
    pub fn novo(appid: u32, nome: &str, steam: &Path) -> Self {
        let arquivo = steam.join("logs").join("console_log.txt");
        let lido = std::fs::metadata(&arquivo).map_or(0, |m| m.len()).saturating_sub(ANTES);
        Self { appid, nome: nome.into(), arquivo, lido, resto: Vec::new(), esperando: None, tipo: String::new(), passos: 0, ultimo: Instant::now(), com_o_jogo: false, instalando: None, falha: None, ocupado: 0, conferido: None, aberto: None, olhada: None, novidade: false, dita: false, trazidas: Vec::new(), desde: String::new() }
    }

    /// A PERGUNTA DO PEDIDO ANTERIOR NÃO É DESTE. Sem resposta, ela ainda estava no pedaço lido, e o
    /// aviso aparecia no Matrix antes de a Steam perguntar (visto com o Silksong em 28/12/2026).
    pub fn so_deste_pedido(mut self) -> Self {
        let agora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        if let Some(t) = crate::perfil::hora_local(agora.saturating_sub(2), None) {
            self.desde = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
        }
        self
    }

    pub fn e_de(&self, appid: u32) -> bool { self.appid == appid }

    fn ler(&mut self) {
        self.conferido = Some(Instant::now());
        self.aberto = std::fs::File::open(&self.arquivo).ok();
        let Some(mut f) = self.aberto.as_ref() else { return };
        let tem = f.metadata().map_or(0, |m| m.len());
        // A Steam recomeçou o arquivo.
        if tem < self.lido { self.lido = 0; self.resto.clear(); }
        if tem == self.lido || f.seek(SeekFrom::Start(self.lido)).is_err() { return; }
        let mut novo = Vec::new();
        let Ok(n) = f.take(TANTO).read_to_end(&mut novo) else { return };
        self.lido += n as u64;
        self.resto.append(&mut novo);
        let Some(fim) = self.resto.iter().rposition(|b| *b == b'\n') else { return };
        let inteiras: Vec<u8> = self.resto.drain(..=fim).collect();
        for l in String::from_utf8_lossy(&inteiras).lines() {
            if velha(l, &self.desde) { continue; }
            let p = passo(l, self.appid);
            /* O QUE JÁ FECHOU NÃO ESTÁ ABRINDO. A linha da partida anterior ainda estava no pedaço lido, e a
             * pergunta da Steam ficava atrás do "Abrindo" para sempre (reaberto logo depois de fechar). */
            if saiu(l, self.appid) { self.com_o_jogo = false; }
            if p.is_some() {
                self.novidade = true;
                self.passos += 1;
                self.ultimo = Instant::now();
                self.com_o_jogo = ["Game process added", "to CreatingProcess", "to WaitingGameWindow", "to Completed", "\"CreatingProcess\""].iter().any(|t| l.contains(t));
                self.instalando = l.contains("changed task to RunningInstallScript").then(Instant::now);
                if l.contains("changed task to ") && !l.contains("changed task to Failed") { self.falha = None; }
                if let Some(e) = erro(l) { self.falha = Some(e); }
            }
            match p {
                // Pergunta nova: a janela dela pode ser a mesma da tentativa anterior, e vem de novo.
                Some(true) => if self.esperando.is_none() { self.tipo = pedido(l); self.esperando = Some(Instant::now()); self.trazidas.clear(); },
                Some(false) => self.esperando = None,
                None => {}
            }
        }
    }

    /// Só o que for escrito a partir de agora.
    pub fn daqui(&mut self) { self.lido = std::fs::metadata(&self.arquivo).map_or(0, |m| m.len()); }

    /// A Steam já deu algum passo deste jogo desde a última olhada.
    pub fn andou(&mut self) -> bool { self.ler(); self.passos > 0 }

    /// A pessoa já respondeu na tela do Matrix: o que estava escrito não é pergunta nova.
    pub fn respondida(&mut self) { self.daqui(); self.resto.clear(); self.esperando = None; self.falha = None; self.instalando = None; self.ultimo = Instant::now(); self.trazidas.clear(); }

    /// A Steam desistiu de abrir. Uma vez por desistência.
    pub fn falhou(&mut self) -> Option<(u32, String)> {
        self.olhar();
        self.falha.take()
    }

    /// Barato para chamar a cada quadro: sem linha nova, é uma pergunta ao Windows.
    pub fn olhar(&mut self) {
        let lido = self.lido;
        let cresceu = self.aberto.as_mut().is_some_and(|f| f.seek(SeekFrom::End(0)).is_ok_and(|n| n != lido));
        if cresceu || self.conferido.is_none_or(|t| t.elapsed() >= A_CADA) { self.ler(); }
        // Passou a ser uma espera da pessoa agora mesmo.
        let espera = self.perguntando();
        self.novidade |= espera && !self.dita;
        self.dita = espera;
    }

    /// Ela está rodando um instalador do jogo, e há quanto tempo.
    pub fn instalando(&self) -> Option<Duration> { self.instalando.map(|t| t.elapsed()) }
    /// ... e já passou do que um instalador leva.
    pub fn instalador_preso(&self) -> bool { self.instalando.is_some_and(|t| t.elapsed() >= INSTALA) }

    /// Ela disse que o jogo já está aberto: vale pedir de novo (`true`), ou já se tentou o bastante.
    pub fn de_novo(&mut self) -> bool { self.ocupado += 1; self.ocupado <= 3 }

    /// Um aviso que só pede "jogar assim mesmo": título e texto, para a tela do Matrix.
    pub fn aviso(&mut self) -> Option<(&'static str, &'static str)> {
        self.olhar();
        if self.perguntando() { aviso(&self.tipo) } else { None }
    }

    /// Fecha a pergunta na Steam: para ela, a pessoa desistiu daquele pedido.
    pub fn fechar(&mut self) {
        for j in unsafe { janelas_da_steam(false) } { unsafe { let _ = PostMessageW(HWND(j.hwnd as _), WM_CLOSE, WPARAM(0), LPARAM(0)); } }
    }

    /// A Steam está parada esperando a pessoa.
    pub fn perguntando(&self) -> bool { self.esperando.is_some_and(|t| t.elapsed() >= DURA) }

    /// A janela da pergunta, uma vez só. Chamado a cada volta do laço; as janelas só são olhadas quando ela
    /// anda, ou de tempos em tempos.
    pub fn janela(&mut self) -> Option<Target> {
        self.olhar();
        let folga = if self.perguntando() { DE_PERTO } else { A_CADA };
        if !std::mem::take(&mut self.novidade) && self.olhada.is_some_and(|t| t.elapsed() < folga) { return None; }
        self.olhada = Some(Instant::now());
        if !self.perguntando() {
            if self.com_o_jogo || self.instalando.is_some() || self.ultimo.elapsed() < CALADA { return None; }
            let j = escolher(unsafe { janelas_da_steam(false) }, &self.nome, |t| (t.hwnd, t.title.clone()))?;
            if self.trazidas.contains(&j.hwnd) { return None; }
            self.trazidas.push(j.hwnd);
            return Some(j);
        }
        /* COM A STEAM JÁ ABERTA, O CONTRATO APARECE DENTRO DA JANELA PRINCIPAL DELA, e não numa só dele.
         * A principal ficava fora da conta e o "Abrindo" cobria a pergunta (visto com o Undertale). */
        let achada = match escolher(unsafe { janelas_da_steam(false) }, &self.nome, |t| (t.hwnd, t.title.clone())) {
            Some(j) => j,
            None if self.esperando.is_some_and(|t| t.elapsed() >= NA_PRINCIPAL) => unsafe { janelas_da_steam(true) }.into_iter().next()?,
            None => return None,
        };
        if self.trazidas.contains(&achada.hwnd) { return None; }
        self.trazidas.push(achada.hwnd);
        Some(achada)
    }
}

/// A pergunta leva o nome do jogo no título; sem ele, a de cima, que é a mais nova.
fn escolher<T>(janelas: Vec<T>, nome: &str, dados: impl Fn(&T) -> (u64, String)) -> Option<T> {
    let dela = janelas.iter().position(|j| dados(j).1.trim().eq_ignore_ascii_case(nome.trim())).unwrap_or(0);
    janelas.into_iter().nth(dela)
}

/// As janelas à vista da Steam, da de cima para a de baixo, menos a principal. `principal`: só ela, que
/// minimizada volta ao tamanho dela (com o contrato dentro, a Steam não a abre sozinha).
unsafe fn janelas_da_steam(principal: bool) -> Vec<Target> {
    unsafe extern "system" fn cada(h: HWND, l: LPARAM) -> BOOL {
        let (principal, v) = &mut *(l.0 as *mut (bool, Vec<Target>));
        let mut r = RECT::default();
        if *principal && IsWindowVisible(h).as_bool() && IsIconic(h).as_bool() && crate::console_guard::is_steam_client(h) {
            // Na próxima olhada ela já está do tamanho certo.
            let _ = ShowWindowAsync(h, SW_SHOWNOACTIVATE);
        }
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || GetWindowRect(h, &mut r).is_err() { return true.into(); }
        if r.right - r.left < 200 || r.bottom - r.top < 120 || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 { return true.into(); }
        if crate::monitors::encoberta(h) || !crate::console_guard::is_steam_window(h) || crate::console_guard::is_steam_client(h) != *principal { return true.into(); }
        v.extend(crate::bridge_win::target(h));
        true.into()
    }
    let mut v: (bool, Vec<Target>) = (principal, Vec::new());
    let _ = EnumWindows(Some(cada), LPARAM(&mut v as *mut _ as isize));
    v.1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// As linhas são as do registro de verdade, do dia em que o jogo ficou parado.
    const PAROU: &str = "[2026-12-26 04:43:55] GameAction [AppID 239140, ActionID 14] : LaunchApp changed task to ShowLaunchOption with \"\"\r\n[2026-12-26 04:43:55] GameAction [AppID 239140, ActionID 14] : LaunchApp waiting for user response to ShowLaunchOption \"\"\r\n";
    const ANDOU: &str = "[2026-12-26 04:47:32] GameAction [AppID 239140, ActionID 15] : LaunchApp continues with user response \"0\"\r\n";

    /// Quanto uma linha nova demora a ser vista, num laço de 60 voltas por segundo, e o registro
    /// trocado por outro no meio (a Steam faz isso ao abrir).
    #[test]
    fn a_linha_nova_e_vista_na_volta_seguinte() {
        let d = std::env::temp_dir().join(format!("matrix-vigia-ja-{}", std::process::id()));
        std::fs::create_dir_all(d.join("logs")).unwrap();
        let arq = d.join("logs/console_log.txt");
        std::fs::write(&arq, "começo\r\n").unwrap();
        let mut v = Vigia::novo(239140, "Dying Light", &d);
        let mut f = std::fs::OpenOptions::new().append(true).open(&arq).unwrap();
        let mut levou = Vec::new();
        for i in 0..12u32 {
            v.passos = 0;
            for _ in 0..(3 + i % 5) { v.olhar(); std::thread::sleep(Duration::from_millis(16)); }
            assert_eq!(v.passos, 0);
            f.write_all(ANDOU.as_bytes()).unwrap();
            let t = Instant::now();
            while v.passos == 0 { std::thread::sleep(Duration::from_millis(16)); v.olhar(); assert!(t.elapsed() < Duration::from_secs(2)); }
            levou.push(t.elapsed());
        }
        levou.sort();
        println!("linha nova vista: mediana {:.1?}, pior {:.1?}", levou[6], levou[11]);
        assert!(levou[6] < Duration::from_millis(100), "{levou:?}");
        let t = Instant::now();
        for _ in 0..10_000 { v.olhar(); }
        println!("cada olhada sem novidade: {:.2} µs", t.elapsed().as_secs_f64() * 100.0);
        // Outro arquivo no lugar.
        drop(f);
        std::fs::rename(&arq, d.join("logs/console_log.previous.txt")).unwrap();
        std::fs::write(&arq, ANDOU).unwrap();
        v.passos = 0;
        let t = Instant::now();
        while v.passos == 0 { std::thread::sleep(Duration::from_millis(16)); v.olhar(); assert!(t.elapsed() < Duration::from_secs(3), "não viu o registro novo"); }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_partida_que_ja_acabou_nao_conta_como_abrindo() {
        let d = std::env::temp_dir().join(format!("matrix-vigia-{}", std::process::id()));
        std::fs::create_dir_all(d.join("logs")).unwrap();
        // Como ficou no registro em 28/12/2026.
        let (nasceu, saiu_) = ("[2026-12-28 00:06:14] Game process added : AppID 3132990 \"x\", ProcID 5560, IP 0.0.0.0:0\r\n", "[2026-12-28 00:09:02] Game process removed: AppID 3132990 \"x\", ProcID 27864 \r\n");
        for (texto, com) in [(nasceu.to_string(), true), (format!("{nasceu}{saiu_}"), false), (format!("{saiu_}{nasceu}"), true)] {
            std::fs::write(d.join("logs/console_log.txt"), texto).unwrap();
            let mut v = Vigia::novo(3132990, "Black Myth", &d);
            v.ler();
            assert_eq!(v.com_o_jogo, com);
        }
        assert!(!saiu(saiu_, 313299));
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn a_pergunta_do_pedido_anterior_nao_volta() {
        let l = PAROU.lines().next().unwrap();
        assert!(!velha(l, "") && !velha(l, "2026-12-26 04:43:55") && velha(l, "2026-12-26 04:43:56"));
        assert!(!velha("[x] y", "2026") && !velha("", "2026") && !velha("[2é", "3"));
        let d = std::env::temp_dir().join(format!("matrix-vigia-velha-{}", std::process::id()));
        std::fs::create_dir_all(d.join("logs")).unwrap();
        std::fs::write(d.join("logs/console_log.txt"), PAROU).unwrap();
        let mut v = Vigia::novo(239140, "Dying Light", &d).so_deste_pedido();
        assert_eq!(v.desde.len(), 19);
        v.ler();
        assert!(v.esperando.is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn a_steam_parada_e_so_a_deste_jogo() {
        let l: Vec<&str> = PAROU.lines().collect();
        assert_eq!((passo(l[0], 239140), passo(l[1], 239140)), (Some(false), Some(true)));
        assert_eq!(passo(l[1], 23914), None);
        assert_eq!((pedido(l[1]).as_str(), pedido(l[0]).as_str()), ("ShowLaunchOption", ""));
        // O que tem mais de uma resposta nunca vira "jogar assim mesmo".
        for t in ["ShowLaunchOption", "ShowEula", "SynchronizingCloud", "KickingOtherSession", ""] { assert!(aviso(t).is_none(), "{t}"); }
        assert!(aviso("ShowInterstitials").is_some());
        assert_eq!(passo(ANDOU, 239140), Some(false));
        assert_eq!(passo("[2026-12-26 04:43:55] ExecuteSteamURL: \"steam://rungameid/239140\"", 239140), None);
        let nuvem = r#"[2026-10-27 11:14:38] GameAction [AppID 2358720, ActionID 1] : LaunchApp waiting for user response to SynchronizingCloud "syncfailed""#;
        assert!(pedido(nuvem) == "SynchronizingCloud syncfailed" && aviso(&pedido(nuvem)).is_some() && aviso("SynchronizingCloud cloudconflict").is_none());
        // Pedido já com a resposta: a única linha é a do processo.
        let nasceu = r#"[2026-12-27 15:56:20] Game process added : AppID 239140 ""C:\Jogos\DyingLightGame.exe"", ProcID 80888, IP 0.0.0.0:0"#;
        assert_eq!((passo(nasceu, 239140), passo(nasceu, 23914)), (Some(false), None));
    }

    #[test]
    fn o_vigia_segue_o_registro_e_ve_a_resposta() {
        let casa = std::env::temp_dir().join(format!("matrix-pergunta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&casa);
        std::fs::create_dir_all(casa.join("logs")).unwrap();
        let arquivo = casa.join("logs").join("console_log.txt");
        std::fs::write(&arquivo, "x".repeat(9000) + "\r\n").unwrap();
        let por = |t: &str| std::fs::OpenOptions::new().append(true).open(&arquivo).unwrap().write_all(t.as_bytes()).unwrap();
        let mut v = Vigia::novo(239140, "Dying Light", &casa);
        v.ler();
        assert!(v.esperando.is_none());
        // Uma linha que chega em dois pedaços.
        let (a, b) = PAROU.split_at(PAROU.len() - 20);
        por(a);
        v.ler();
        assert!(v.esperando.is_none());
        por(b);
        v.ler();
        assert!(v.esperando.is_some() && !v.perguntando(), "a espera ainda é curta");
        por("[x] GameAction [AppID 239140, ActionID 15] : LaunchApp changed task to RunningInstallScript with \"\"\r\n");
        v.ler();
        assert!(v.instalando().is_some() && !v.instalador_preso());
        v.instalando = Instant::now().checked_sub(INSTALA);
        assert!(v.instalador_preso());
        por(PAROU);
        v.ler();
        assert!(v.instalando().is_none() && v.esperando.is_some());
        v.esperando = Instant::now().checked_sub(DURA);
        assert!(v.perguntando());
        // A que a pessoa minimizou não volta nesta pergunta; na próxima, volta.
        v.trazidas.push(7);
        v.ler();
        assert_eq!(v.trazidas, [7]);
        por(ANDOU);
        v.ler();
        assert!(!v.perguntando());
        por(PAROU);
        v.ler();
        assert!(v.trazidas.is_empty());
        // O arquivo recomeçado do zero.
        std::fs::write(&arquivo, PAROU).unwrap();
        v.ler();
        assert!(v.esperando.is_some());
        let _ = std::fs::remove_dir_all(&casa);
    }

    #[test]
    fn a_desistencia_da_steam_vira_uma_frase() {
        let l = |n: &str| format!(r#"[2026-11-14 23:17:49] GameAction [AppID 3240220, ActionID 2] : LaunchApp failed with AppError_{n}"#);
        assert_eq!(erro(&l(r#"16 with "16176""#)), Some((16, "16176".into())));
        assert_eq!(erro(&l("5 with \"\"")), Some((5, String::new())));
        assert_eq!(erro(PAROU), None);
        assert!(motivo(12, "3 GB").contains("(3 GB)") && motivo(99, "").contains("erro 99"));
        let casa = std::env::temp_dir().join(format!("matrix-desistiu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&casa);
        std::fs::create_dir_all(casa.join("logs")).unwrap();
        let arquivo = casa.join("logs").join("console_log.txt");
        let acao = |t: &str| format!("[x] GameAction [AppID 7, ActionID 2] : LaunchApp {t}\r\n");
        std::fs::write(&arquivo, acao("failed with AppError_16 with \"\"") + &acao("changed task to Failed with \"\"")).unwrap();
        let mut v = Vigia::novo(7, "Jogo", &casa);
        assert_eq!(v.falhou(), Some((JA_ABERTO, String::new())));
        assert_eq!(v.falhou(), None);
        // Um pedido novo depois da falha: ela já não vale.
        v.respondida();
        std::fs::write(&arquivo, acao("failed with AppError_16 with \"\"").repeat(9) + &acao("changed task to CheckShaderDepotManifest with \"\"")).unwrap();
        assert_eq!(v.falhou(), None);
        assert!(v.de_novo() && v.de_novo() && v.de_novo() && !v.de_novo());
        let _ = std::fs::remove_dir_all(&casa);
    }

    #[test]
    fn a_janela_com_o_nome_do_jogo_ganha_da_que_so_diz_iniciando() {
        let j = |v: &[&str]| v.iter().enumerate().map(|(i, t)| (i as u64, t.to_string())).collect::<Vec<_>>();
        assert_eq!(escolher(j(&["Iniciando…", "Dying Light"]), "Dying Light", Clone::clone).unwrap().0, 1);
        assert_eq!(escolher(j(&["Conflito", "Iniciando…"]), "Dying Light", Clone::clone).unwrap().0, 0);
        assert!(escolher(j(&[]), "Dying Light", Clone::clone).is_none());
    }
}

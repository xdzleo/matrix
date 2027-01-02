//! A single serialized owner for the game session. No process enumeration in a frame.
use std::{path::{Path, PathBuf}, sync::mpsc, time::{Duration, Instant}};
use windows::{core::PWSTR, Win32::{Foundation::*, System::{Diagnostics::ToolHelp::*, Threading::*}, UI::WindowsAndMessaging::*}};

#[derive(Clone, Debug, Default)]
pub struct Game {
    pub target: String,
    pub name: String,
    pub steam_id: u32,
    pub xbox_id: Option<u64>,
    pub xbox_account: String,
    /// O jeito de abrir que a pessoa escolheu, no jogo da Steam que tem mais de um.
    pub inicio: Option<u32>,
    /// O emulador que está rodando este jogo, quando a pessoa o abriu por fora.
    pub emulador: Option<PathBuf>,
    /// O executável à vista, no jogo aberto por fora: o alvo é o da Biblioteca, que pode ser outro.
    pub rodando: Option<PathBuf>,
}
pub enum Command { Launch(Game),
    /// Os jogos da Biblioteca (alvo, nome): é por eles que se reconhece o que a pessoa abre por fora.
    Biblioteca(Vec<(String,String)>), Resume, ProcessExited, Shutdown, Close, Capture(crate::game_capture::Kind), Metrics,
    /// Quick resume: leva o jogo aberto para o SSD; fecha um dos guardados.
    Guardar, Descartar(String),
    /// Há uma janela desta abertura na tela esperando a pessoa (um launcher que
    /// a sessão não enxerga, por morar fora da pasta do jogo): o prazo recomeça.
    Hold,
    /// Nasceu ou veio para a frente a janela de um programa que pode ser um jogo (ver `janela_nova`).
    JanelaNova,
    /// A loja recusou o jogo que está abrindo: a tentativa acaba aqui, com este motivo.
    Recusado(String) }
#[derive(Debug)]
pub enum Event { /// Um jogo rodando que a Tungsten não abriu (ou perdeu de vista) virou a sessão.
    Adopted(Game), /// O adotado abriu agora mesmo: se a dashboard ficou por cima dele, ele vem para a frente.
    AbriuPorFora, /// A janela do jogo que estava na tela sumiu, e ele agora tem esta outra.
    JanelaTrocou(crate::bridge_model::Target), /// A janela do jogo da sessão, assim que ela existe, esteja quem estiver na frente.
    Janela(crate::bridge_model::Target), /// Fechou um jogo que estava aberto atrás do da sessão.
    FechouAtras(String), ResumeTarget(crate::bridge_model::Target,u64), Launcher(crate::bridge_model::Target), TimedOut(String), Preparing(String,u8), Notice(String), Capture(crate::bridge_model::Target,crate::game_capture::Kind), Metrics(Metrics), Started(Game), Recovered(Game),
    /// Este jogo da Steam tem mais de um jeito de abrir: a tela pergunta e manda o `Launch` de novo.
    Escolher(Game,Vec<crate::inicio_steam::Opcao>),
    /// A pessoa ainda não aceitou estes contratos de uso: a tela os mostra e manda o `Launch` de novo.
    Contratos(Game,Vec<crate::contrato_steam::Contrato>),
    /// O Windows recusou o executável do jogo: o motivo, e o ReShade e o anti-cheat que há na pasta.
    NaoAbriu(Game,String,Option<(PathBuf,Option<&'static str>)>),
    /// O jogo está indo para o SSD; já foi, e a sessão ficou vazia; a lista dos guardados mudou.
    Guardando(String), Guardado(Game), Guardados,
    History(std::collections::BTreeMap<String,crate::session_store::Played>), Ended, Error(String) }
static FOCUS_EPOCH:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(1);
/// O que a tela diz quando o jogo morre logo ao abrir.
fn fechou_ao_abrir(nome: &str, code: u32) -> String {
    let nome = if nome.is_empty() { "O jogo" } else { nome };
    format!("{nome} fechou ao abrir (código 0x{code:08X}). Os arquivos podem estar incompletos, \
        ou o jogo não roda nesta versão do Windows.")
}

/// O jogo saiu depois de mostrar um aviso dele: o motivo é o que ele disse, e não um código.
fn avisou_e_fechou(nome: &str, aviso: &str) -> String {
    let nome = if nome.is_empty() { "O jogo" } else { nome };
    format!("{nome} não abriu. O jogo avisou: “{aviso}”")
}
/// O que a tela diz quando o jogo carregou um tempo e saiu sem nunca ter mostrado janela.
fn fechou_sozinho(nome: &str, code: u32) -> String {
    let nome = if nome.is_empty() { "O jogo" } else { nome };
    format!("{nome} fechou sozinho antes de aparecer (código 0x{code:08X}). Tente abrir de novo. \
        Se repetir, verifique os arquivos do jogo ou reinicie o PC.")
}
/// OS PROCESSOS DO JOGO QUE NÃO TÊM JANELA. Quem saía sem mostrar nada não era visto por ninguém: a tela
/// ficava em "Abrindo" até o prazo e dizia "não iniciou" (o Wukong, visto em 27/12/2026).
#[derive(Default)]
struct Calados { de: Option<Instant>, vistos: Vec<(Process, Instant, Duration)>, mortos: Option<Instant> }
impl Calados {
    /// O código da queda, se todos já saíram e nenhum outro tomou o lugar.
    fn olhar(&mut self, sessao: Instant, root: &Path) -> Option<u32> {
        if self.de != Some(sessao) { *self = Self { de: Some(sessao), ..Self::default() }; }
        for p in discover(root, false) {
            if p.path().and_then(Path::file_name).is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().contains("crash")) { continue; }
            if !self.vistos.iter().any(|(v, ..)| v.pid == p.pid && v.alive()) { self.vistos.push((p, Instant::now(), Duration::ZERO)); }
        }
        for (p, desde, viveu) in &mut self.vistos { if p.alive() { *viveu = desde.elapsed(); } }
        if self.vistos.is_empty() || self.vistos.iter().any(|(p, ..)| p.alive()) { self.mortos = None; return None; }
        let ha = self.mortos.get_or_insert_with(Instant::now).elapsed();
        self.queda(ha)
    }
    fn queda(&self, ha: Duration) -> Option<u32> {
        let fins: Vec<_> = self.vistos.iter().filter_map(|(p, _, viveu)| Some((*viveu, p.exit_code()?))).collect();
        queda_calada(&fins, ha)
    }
}
/// UM EXECUTÁVEL QUE SÓ CHAMA A LOJA E SAI NÃO É QUEDA: ele dura pouco e o jogo vem depois. Queda é o
/// código de erro do Windows, ou sair com erro depois de carregar um tempo.
fn queda_calada(fins: &[(Duration, u32)], ha: Duration) -> Option<u32> {
    if ha < Duration::from_secs(10) { return None; }
    fins.iter().rev().find(|&&(viveu, code)| code >= 0xC000_0000 && code != u32::MAX || code != 0 && code != u32::MAX && viveu >= Duration::from_secs(20)).map(|f| f.1)
}
#[cfg(test)]
#[test]
fn so_e_queda_calada_quem_carregou_e_saiu_com_erro() {
    let s = Duration::from_secs;
    assert_eq!(queda_calada(&[(s(90), 1)], s(12)), Some(1));
    assert_eq!(queda_calada(&[(s(3), 0xC000_0409)], s(12)), Some(0xC000_0409));
    // Ainda pode vir outro; o que chama a loja e sai; o que saiu bem.
    assert_eq!(queda_calada(&[(s(90), 1)], s(3)), None);
    assert_eq!(queda_calada(&[(s(2), 1)], s(60)), None);
    assert_eq!(queda_calada(&[(s(90), 0)], s(60)), None);
    assert!(fechou_sozinho("Wukong", 1).starts_with("Wukong fechou sozinho antes de aparecer (código 0x00000001)"));
}

#[cfg(test)]
#[test]
fn a_mensagem_de_queda_diz_o_jogo_e_o_codigo() {
    let m = fechou_ao_abrir("DRAGON BALL FighterZ", 0x05B2_1F34);
    assert!(m.starts_with("DRAGON BALL FighterZ fechou ao abrir (código 0x05B21F34)"), "{m}");
    assert!(fechou_ao_abrir("", 1).starts_with("O jogo fechou"));
}

fn next_focus()->u64 {FOCUS_EPOCH.fetch_add(1,std::sync::atomic::Ordering::AcqRel)+1}
pub fn current_focus(ticket:u64)->bool {FOCUS_EPOCH.load(std::sync::atomic::Ordering::Acquire)==ticket}
pub struct Service { tx: mpsc::Sender<(u64,Command)>, rx: mpsc::Receiver<Event> }
impl Service {
    pub fn start() -> Self {
        let (tx, commands) = mpsc::channel();
        let (events, rx) = crate::wake::channel();
        let exit_tx=tx.clone();
        let janela_tx=tx.clone();
        let _=std::thread::Builder::new().name("vitrine-sessao".into()).spawn(move || {
            use crate::session_store::{Store,now};
            let mut store=match Store::open(crate::session_store::directory()) {
                // Aviso, não erro: `Event::Error` é "a abertura do jogo falhou" e leva a pessoa
                // para a Home. Sem o histórico (preso por outra instância, por exemplo) os jogos
                // abrem do mesmo jeito; tirar a pessoa da ficha ou da biblioteca por isso era o defeito.
                Ok(store)=>Some(store),Err(e)=>{let _=events.send(Event::Notice(format!("Histórico indisponível: {e}")));None}
            };
            crate::retomar::carregar();
            crate::aquecer::limpar();
            let mut pecas=crate::retomar::Pecas::default();
            let mut podei=Instant::now();
            let mut active=store.as_ref().and_then(|s|s.active()).and_then(Session::restore);
            if let Some(store)=store.as_mut(){
                if let Some(s)=&active {
                    if let Err(e)=store.checkpoint(s.identities(),now()){let _=events.send(Event::Notice(e.to_string()));}
                    let _=events.send(Event::Recovered(s.game.clone()));
                } else if store.active().is_some(){let _=store.end();}
                let _=events.send(Event::History(store.history()));
            }
            let mut last_launcher:Option<crate::bridge_model::Target>=None;
            // A janela do jogo que foi posta na tela, e de que jogo ela é.
            let mut mostrada:Option<(String,crate::bridge_model::Target)>=None;
            let mut waiting_second=None;
            // O que os processos do jogo já fizeram: quando se mediu, quanto era e se andou desde a vez anterior.
            let mut trabalho=(Instant::now(),0u64,false);
            let mut calados=(Instant::now(),Calados::default());
            let mut erro_visto=Instant::now();
            // O último aviso (a caixa com "OK") que o jogo mostrou nesta abertura.
            let mut aviso:Option<(Instant,String)>=None;
            let mut checkpoint=Instant::now();
            let mut meter=Meter::default();
            let mut guarda=crate::tela_cheia::Guarda::default();
            let mut marcados=std::collections::HashSet::<PathBuf>::new();
            let mut sem_foco = crate::jogo_sem_foco::Sessao::default();
            // A última olhada inteira nos processos e nas janelas, e a janela que ela achou.
            let mut olhada:Option<(Instant,crate::bridge_model::Target)>=None;
            let mut onde = Onde::novo();
            // Os outros jogos abertos, atrás do da sessão, e quem está na frente dele agora.
            let mut atras:Vec<Atras>=Vec::new();
            let mut frente=Frente::default();
            let (nasci,mut acabou)=(Instant::now(),Instant::now());
            // Quem diz qual jogo está no emulador aberto por fora (ver `emulador_aberto`).
            let mut emuladores:Vec<crate::emulador_aberto::Vigia>=Vec::new();
            /* A JANELA APARECE ANTES DE O JOGO ESTAR PRONTO: o 3D ainda carrega, a janela ainda cresce até a
             * tela inteira. Olha-se já, e de perto por três segundos; depois volta ao ritmo de sempre. */
            let mut nasceu:Option<Instant>=None;
            let mut procurei=Instant::now();
            crate::janela_nova::ouvir(move||{let _=janela_tx.send((0,Command::JanelaNova));});
            loop {
                // Até o jogo aparecer, a janela dele acorda o laço na hora: se o Windows lhe negou a frente, é aqui que ele a ganha.
                crate::janela_nova::esperar(active.as_ref().is_none_or(|s|!s.started));
                let command = if active.is_some() {
                    nasceu=None;
                    let delay=active.as_ref().filter(|s|!s.started).map_or(Duration::from_millis(500),|s|s.deadline().saturating_sub(s.waiting.elapsed()).min(Duration::from_millis(500)))
                        // O componente entrando no jogo que abriu agora: chega antes da tela cheia dele.
                        
                        .min(Duration::from_millis(match active.as_ref().filter(|s|s.opened.elapsed().as_secs()<60) {
                            Some(s) if sem_foco.com_pressa()||!s.started&&pecas.com_pressa() => 120,
                            // Já entrou num, mas ele pode ser só quem chama o jogo de verdade.
                            Some(s) if !s.started && sem_foco.necessaria() => 200,
                            _ => 500,
                        }));
                    match commands.recv_timeout(delay) {
                        Ok((_,Command::JanelaNova)) => {crate::janela_nova::lido();None}
                        Ok(c) => Some(c), Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(_) => break,
                    }
                } else {
                    let de_perto=nasceu.is_some_and(|t|t.elapsed()<Duration::from_secs(3));
                    let c=commands.recv_timeout(if de_perto {Duration::from_millis(150)} else {Duration::from_secs(2)});
                    if matches!(c,Ok((_,Command::JanelaNova))) {nasceu=Some(Instant::now());crate::janela_nova::lido();}
                    match c {
                        // Uma rajada de janelas vira uma procura só.
                        Ok((_,Command::JanelaNova)) if procurei.elapsed()<Duration::from_millis(120) => None,
                        Err(mpsc::RecvTimeoutError::Timeout)|Ok((_,Command::JanelaNova)) => {
                            procurei=Instant::now();
                            // O jogo que ficou atrás volta a ser o da sessão: já, se a pessoa está nele, ou
                            // depois da despedida do que fechou (as últimas conquistas dele ainda chegam).
                            let volta=(!atras.is_empty()).then(||unsafe{crate::bridge_win::dono(janela_da_frente())})
                                .and_then(|pid|atras.iter().position(|a|a.s.dono_de(pid)).or_else(||(acabou.elapsed()>=Duration::from_secs(20)).then(||atras.len()-1)));
                            // Sem a Biblioteca não se sabe de quem é o executável; ela chega logo ao abrir.
                            let pronta=onde.recebida||nasci.elapsed()>=Duration::from_secs(12);
                            let achado=match volta {
                                Some(i)=>{let a=atras.remove(i);marcar_atras(&atras);pecas=a.pecas;let mut s=a.s;s.counted=Instant::now();s.last_alive=Instant::now();Some(s)}
                                None if pronta=>adotar(&mut onde,&mut emuladores,&atras),
                                None=>None,
                            };
                            if let Some(s) = achado {
                                if let Some(store) = store.as_mut() {
                                    if let Err(e) = if volta.is_some(){store.de_novo(s.saved(now()))}else{store.begin(s.saved(now()))} { let _ = events.send(Event::Notice(e.to_string())); }
                                    let _ = events.send(Event::History(store.history()));
                                }
                                checkpoint = Instant::now();
                                let _ = events.send(Event::Adopted(s.game.clone()));
                                if volta.is_none() && s.processes.iter().any(|p| idade(p).is_some_and(acabou_de_abrir) || onde.janelas.nova(p.pid, Instant::now())) { let _ = events.send(Event::AbriuPorFora); }
                                active = Some(s);
                            }
                            None
                        }
                        Ok(c) => Some(c),
                        Err(_) => break,
                    }
                };
                let so_o_relogio=matches!(command,None|Some((_,Command::Metrics)));
                match command {
                    Some((_,Command::Shutdown))=>break,
                    Some((_,Command::ProcessExited))=>{
                        // O jogo morreu (fechou ou caiu): a tela volta para a
                        // dashboard ANTES da varredura de processos, que custa
                        // milissegundos com a tela sem dono.
                        // Com o launcher aberto a sessão continua (a regra está na volta de baixo).
                        if active.as_ref().is_some_and(|s|s.started&&s.game_processes_ended()&&s.launcher().is_none()) {
                            let _=events.send(Event::Ended);
                            if let Some(s)=active.take(){finish(&mut store,&s,&events);}
                        }
                    },
                    Some((_,Command::Metrics))=>{let _=events.send(Event::Metrics(meter.sample(active.as_ref())));},
                    Some((_,Command::Hold))=>{if let Some(s)=active.as_mut(){if !s.started{s.waiting=Instant::now();}}},
                    Some((_,Command::Capture(kind)))=>{
                        let target=active.as_ref().and_then(Session::window);
                        if let Some(target)=target{let _=events.send(Event::Capture(target,kind));}
                        else{let _=events.send(Event::Error("Nenhuma janela do jogo está disponível para captura.".into()));}
                    },
                    Some((_,Command::Guardar))=>{
                        if let Some(s)=active.as_mut(){
                            match s.guardavel(&pecas){
                                Some(quem)=>if guardar(s,quem,None,&mut store,&events)!=Ficou::Aberto{active=None;},
                                None=>{let _=events.send(Event::Error(format!("{} não pode ser guardado. {}",s.game.name,crate::retomar::sem_peca(&pecas))));}
                            }
                        } else {
                            // Sem resposta, o menu ficaria ocupado para sempre.
                            let _=events.send(Event::Error("Não há jogo aberto para guardar.".into()));
                        }
                    }
                    Some((_,Command::Biblioteca(jogos)))=>onde.receber(jogos),
                    Some((_,Command::Descartar(alvo)))=>{crate::retomar::descartar(&alvo);let _=events.send(Event::Guardados);}
                    Some((_,Command::Recusado(motivo)))=>{
                        if active.as_ref().is_some_and(|s|!s.started){active=None;let _=events.send(Event::Error(motivo));}
                    }
                    Some((_,Command::Close))=>{
                        crate::inicio_steam::desistir();
                        if let Some(s)=active.as_mut(){
                            match s.close(){Ok(())=>{finish(&mut store,s,&events);active=None;let _=events.send(Event::Ended);},Err(e)=>{let _=events.send(Event::Error(e));}}
                        }
                    }
                    Some((ticket,Command::Resume)) => { if current_focus(ticket) {if let Some(s) = &active { s.resume(ticket,&events); }} }
                    Some((_,Command::Launch(mut game))) => {
                        crate::inicio_steam::desistir();
                        if store.is_none(){let _=events.send(Event::Error("Não foi possível adquirir o histórico de sessões. Outro Matrix pode estar aberto; consulte o diagnóstico.".into()));continue;}
                        // Crack de hypervisor sem o Windows preparado: o carregador só mostraria um erro em inglês.
                        if let Some(aviso)=crate::crack_hv::bloqueio(&game.target){let _=events.send(Event::Error(aviso));continue;}
                        if active.as_ref().is_some_and(|s| s.game.target == game.target && s.alive()) {
                            active.as_ref().unwrap().resume(next_focus(),&events);
                            if active.as_ref().unwrap().started {let _ = events.send(Event::Started(game));}
                            continue;
                        }
                        // Já está aberto, atrás de outro: é trazer, e não abrir de novo nem fechar o da frente.
                        if active.as_ref().is_none_or(|s|s.started) {
                            if let Some(i)=atras.iter().position(|a|a.s.game.target.eq_ignore_ascii_case(&game.target)&&a.s.alive()) {
                                let volta=atras.remove(i);
                                trocar(&mut active,&mut atras,&mut pecas,volta,true,&mut store,&events);
                                sem_foco=crate::jogo_sem_foco::Sessao::default();guarda=crate::tela_cheia::Guarda::default();
                                olhada=None;last_launcher=None;waiting_second=None;checkpoint=Instant::now();frente=Frente::default();
                                if let Some(s)=&active{let _=events.send(Event::Started(s.game.clone()));s.resume(next_focus(),&events);}
                                continue;
                            }
                        }
                        /* A PERGUNTA VEM ANTES DE TUDO: enquanto a pessoa não responde, o jogo aberto
                         * continua aberto e a Steam não sabe de nada. O que volta do SSD já escolheu. */
                        if !crate::retomar::guardado(&game.target) {
                            let contratos=crate::contrato_steam::faltando(&game.target);
                            if !contratos.is_empty(){let _=events.send(Event::Contratos(game,contratos));continue;}
                        }
                        if game.inicio.is_none() && !crate::retomar::guardado(&game.target) {
                            match crate::inicio_steam::resolver(&game.target,&game.name) {
                                crate::inicio_steam::Resolve::Perguntar(opcoes)=>{let _=events.send(Event::Escolher(game,opcoes));continue;}
                                crate::inicio_steam::Resolve::Com(n)=>game.inicio=Some(n),
                                crate::inicio_steam::Resolve::Direto=>{}
                            }
                        }
                        if let Some(id)=crate::inicio_steam::appid(&game.target).filter(|_|!crate::retomar::guardado(&game.target)) {crate::sem_launcher::descobrir(id,game.inicio);}
                        // QUICK RESUME: o jogo aberto vai para o SSD em vez de fechar.
                        if let Some((s,quem)) = active.as_mut().and_then(|s|s.guardavel(&pecas).map(|q|(s,q))) {
                            if guardar(s,quem,Some(&game.target),&mut store,&events)==Ficou::Aberto {continue;}
                            active=None;
                        }
                        if let Some(s) = active.as_mut() {
                            if let Err(error) = s.close() { let _ = events.send(Event::Error(error)); continue; }
                            finish(&mut store,s,&events);
                        }
                        if active.take().is_some() { let _ = events.send(Event::Ended); }
                        sem_foco = crate::jogo_sem_foco::Sessao::default();
                        waiting_second=None;last_launcher=None;
                        pecas = crate::retomar::Pecas::default();
                        let _=events.send(Event::Preparing(game.name.clone(),launch_deadline(&game).as_secs() as u8));
                        if crate::retomar::guardado(&game.target) {
                            use crate::retomar::Volta;
                            let volta=crate::retomar::voltar(&game.target);
                            let _=events.send(Event::Guardados);
                            let voltou=match volta {
                                // Continua inteiro no SSD. Abrir do começo criaria um segundo processo do mesmo jogo.
                                Volta::Continua(aviso)=>{let _=events.send(Event::Error(aviso));continue;}
                                Volta::Voltou(g)=>{let s=Session::de_volta(&g.jogo,&game);
                                    // Ele anda, só a janela não foi achada: a procura de sempre o adota, em vez de outro abrir.
                                    if s.is_none()&&g.jogo.processes.iter().any(|p|Process::open(p.pid).is_some_and(|q|q.alive()&&process_times(&q).is_some_and(|t|t.0==p.created))){
                                        let _=events.send(Event::Error(format!("{} voltou, mas a janela dele ainda não apareceu.",game.name)));continue;
                                    }
                                    s}
                                Volta::Perdido=>None,
                            };
                            if let Some(s)=voltou {
                                if let Some(store)=store.as_mut(){
                                    // É a mesma partida que continua: ela não conta como outra.
                                    if let Err(e)=store.de_novo(s.saved(now())){let _=events.send(Event::Notice(e.to_string()));}
                                    let _=events.send(Event::History(store.history()));
                                }
                                // A janela dele é a mesma de antes, e tem de ser posta na tela outra vez.
                                mostrada=None;olhada=None;
                                checkpoint=Instant::now();guarda=crate::tela_cheia::Guarda::default();
                                let _=events.send(Event::Started(game));
                                s.resume(next_focus(),&events);
                                active=Some(s);
                                continue;
                            }
                            let _=events.send(Event::Notice(format!("{} não voltou do quick resume e está abrindo do começo.",game.name)));
                        }
                        // Os arquivos que ele vai pedir já vêm para a RAM, ao lado da abertura.
                        if !game.target.starts_with(crate::emulators::PREFIX) {
                            let loja=pela_loja(&game);
                            let raiz=if loja{pasta_da_loja(game.steam_id,&game.target)}else{Some(Path::new(&game.target)).filter(|p|p.is_file()).map(crate::tela_cheia::raiz_do_exe)};
                            if let Some(raiz)=raiz{crate::aquecer::abrindo(&game.target,&raiz,loja);}
                        }
                        // A loja diz se o jogo é online: perguntado já, a resposta chega antes do jogo.
                        if crate::retomar::ligado(){let _=crate::jogo_online::parecer(game.steam_id,crate::jogo_online::de_loja(&game.target));}
                        /* OS PREPAROS, UM AO LADO DO OUTRO, e o jogo só abre com todos prontos: ele lê tudo isto ao nascer.
                         * - REPACK SEM A LISTA DE CONQUISTAS (Goldberg, SKIDROW): o emulador só a lê ao iniciar.
                         * - TELA CHEIA DE VERDADE: o Windows para de aplicar a escala nos executáveis do jogo e a
                         *   resolução salva vira a da tela (ver `tela_cheia`).
                         * - O submenu do DLSS 5, que muda o jogo por uma DLL que só entra na abertura. */
                        let exe=Path::new(&game.target);
                        let e_exe=exe.extension().is_some_and(|e|e.eq_ignore_ascii_case("exe"));
                        std::thread::scope(|t|{
                            if game.steam_id==0&&e_exe&&exe.is_file(){t.spawn(||{
                                if let Some(path)=crate::conquistas_extra::preparar_lista(exe){eprintln!("conquistas: lista do repack escrita em {}",path.display());}
                            });}
                            t.spawn(||crate::dlss5::antes_de_abrir(&game.name,&game.target,game.steam_id));
                            if crate::tela_cheia::ligada() && !game.target.starts_with(crate::emulators::PREFIX) {
                                let raiz=if pela_loja(&game){pasta_da_loja(game.steam_id,&game.target)}else{e_exe.then(||crate::tela_cheia::raiz_do_exe(exe))};
                                if let Some(raiz)=raiz{crate::tela_cheia::preparar(&raiz,e_exe.then_some(exe),crate::tela_cheia::nativa());}
                            }
                        });
                        guarda=crate::tela_cheia::Guarda::default();
                        // A Steam aberta fora da tela levaria o jogo junto: ele rodaria sem aparecer.
                        match crate::steam_overlay::trazer_de_outra_area(&game.target) {
                            Ok(true)=>{let _=events.send(Event::Notice("A Steam estava aberta fora da tela e está sendo reaberta".into()));}
                            Ok(false)=>{}
                            Err(e)=>{let _=events.send(Event::Error(e));continue;}
                        }
                        if let Some(aviso)=crate::lojas_pc::fora_da_tela(&game.target){let _=events.send(Event::Error(aviso));continue;}
                        /* OVERLAY DA STEAM DESLIGADO: conferido antes de abrir; se alguém
                         * o religou, a Steam é fechada e o `steam://` a abre já sem ele. */
                        if let Err(e)=crate::steam_overlay::antes_do_jogo(&game.target){let _=events.send(Event::Notice(e));}
                        match Session::launch(game) {
                            Ok(s) => { active = Some(s); }
                            Err(error) => { let _ = events.send(Event::Error(error)); }
                        }
                    }
                    Some((_,Command::JanelaNova))|None => {}
                }
                // O que fechou lá atrás. A lista muda antes do aviso: a tela a consulta ao recebê-lo.
                if atras.iter().any(|a|!a.s.alive()||a.s.game_processes_ended()) {
                    let (vivos,mortos):(Vec<_>,Vec<_>)=atras.drain(..).partition(|a|a.s.alive()&&!a.s.game_processes_ended());
                    atras=vivos;marcar_atras(&atras);
                    for m in mortos{let _=events.send(Event::FechouAtras(m.s.game.target.clone()));}
                }
                /* OUTRO JOGO TOMOU A FRENTE (a Steam abriu um segundo, ou a pessoa voltou ao primeiro): a
                 * sessão vai para ele. O de trás continua aberto, e nada na tela se mexe. */
                if so_o_relogio {
                    if let Some((a,volta))=active.as_mut().filter(|s|s.started).and_then(|s|outro_na_frente(s,&mut atras,&mut frente,&mut onde,&mut emuladores)) {
                        eprintln!("sessão: {} está na frente",a.s.game.name);
                        trocar(&mut active,&mut atras,&mut pecas,a,volta,&mut store,&events);
                        sem_foco=crate::jogo_sem_foco::Sessao::default();guarda=crate::tela_cheia::Guarda::default();
                        olhada=None;last_launcher=None;waiting_second=None;checkpoint=Instant::now();
                        if let Some(s)=&active{let _=events.send(Event::Adopted(s.game.clone()));}
                    }
                }
                /* O JOGO DO EMULADOR ABERTO POR FORA: descoberto depois da janela, ou trocado pelo menu do
                 * próprio emulador. O processo é o mesmo; a sessão passa a ser do outro jogo, sem mexer na tela. */
                if let Some(s)=active.as_mut() {
                    let dele=s.game.emulador.clone().filter(|_|s.started).and_then(|exe|Some((s.processes.iter().find(|p|p.path()==Some(exe.as_path()))?.pid,exe)));
                    emuladores.retain(|v|v.pid==frente.pid||dele.as_ref().is_some_and(|d|d.0==v.pid));
                    let agora=dele.map(|(pid,exe)|crate::emulador_aberto::vigiar(&mut emuladores,pid,&exe).resposta());
                    if let Some(crate::emulador_aberto::Resposta::Jogo(j))=agora {
                        if j.alvo!=s.game.target {
                            eprintln!("sessão: o emulador está com {}",j.nome);
                            s.last_alive=Instant::now();
                            finish(&mut store,s,&events);
                            s.game=Game{target:j.alvo,name:j.nome,emulador:s.game.emulador.take(),..Default::default()};
                            s.counted=Instant::now();
                            if let Some(store)=store.as_mut(){
                                if let Err(e)=store.begin(s.saved(now())){let _=events.send(Event::Notice(e.to_string()));}
                                let _=events.send(Event::History(store.history()));
                            }
                            checkpoint=Instant::now();
                            let _=events.send(Event::Adopted(s.game.clone()));
                        }
                    }
                }
                if let Some(s) = active.as_mut() {
                    /* COM O JOGO ASSENTADO, QUASE NADA. Olhar todos os processos e janelas do PC
                     * custa alguns milissegundos, e duas vezes por segundo era a maior conta da
                     * Tungsten durante o jogo. O fim dele chega por aviso do Windows
                     * (`process_exit`); entre uma olhada e outra só o componente é avisado de
                     * que continuamos aqui. */
                    if so_o_relogio && s.started && s.opened.elapsed()>=Duration::from_secs(30) {
                        if let Some((quando,janela))=&olhada {
                            if quando.elapsed()<Duration::from_secs(3) && unsafe{crate::bridge_win::check(janela)}.is_ok() {
                                if let Some(aviso)=sem_foco.bater(janela.hwnd){let _=events.send(Event::Notice(aviso));}
                                continue;
                            }
                        }
                    }
                    s.refresh();
                    let janela=s.window();
                    /* A JANELINHA DE ABERTURA FECHOU E A DO JOGO FICOU ATRÁS. A frente tinha sido dada a
                     * ela; ao fechar, o Windows a devolve a quem estava antes, que é o Matrix, e ninguém a
                     * passava para a de verdade (medido em 27/12/2026 com o Batman: Arkham Knight). */
                    if s.started { if let Some(j)=&janela {
                        match &mostrada {
                            Some((jogo,m)) if *jogo==s.game.target => if !m.same_window(j)&&sumiu(m) {
                                mostrada=Some((s.game.target.clone(),j.clone()));
                                let _=events.send(Event::Janela(j.clone()));
                                let _=events.send(Event::JanelaTrocou(j.clone()));
                            },
                            _ => {mostrada=Some((s.game.target.clone(),j.clone()));let _=events.send(Event::Janela(j.clone()));}
                        }
                    } }
                    if let Some(alvo)=janela.clone().or_else(||s.antes_da_janela()){pecas.cuidar(&alvo,s.root.as_deref(),&s.game.target,s.game.steam_id);}
                    olhada=janela.filter(|_|s.started).map(|j|(Instant::now(),j));
                    if sem_foco.necessaria() {
                        if let Some(target) = s.window() {
                            let paths: Vec<_> = s.processes.iter().filter_map(|p| p.path().map(Path::to_path_buf)).collect();
                            if let Some(message) = sem_foco.atualizar(&target, s.root.as_deref(), &s.game.target, s.game.steam_id, &paths) {
                                let _ = events.send(Event::Notice(message));
                            }
                            let pids: Vec<u32> = s.processes.iter().map(|p| p.pid).collect();
                            crate::guarda_tv::alvo(target.hwnd, &pids);
                        } else if let Some(target) = s.antes_da_janela() {
                            // Antes da primeira janela: é quando se chega antes da tela cheia do jogo.
                            let paths: Vec<_> = s.processes.iter().filter_map(|p| p.path().map(Path::to_path_buf)).collect();
                            let _ = sem_foco.atualizar(&target, s.root.as_deref(), &s.game.target, s.game.steam_id, &paths);
                            crate::guarda_tv::alvo(0, &[]);
                        } else { sem_foco.suspender(); crate::guarda_tv::alvo(0, &[]); }
                    } else { crate::guarda_tv::alvo(0, &[]); }
                    /* O JOGO CAIU COM O COMPONENTE E PAROU NA CAIXA DE ERRO: a pessoa não fica nela. Ele
                     * fecha e abre de novo, desta vez com o componente mais tarde ou sem ele. */
                    if sem_foco.caiu_na_caixa() {
                        let jogo=s.game.clone();
                        if s.close().is_ok() {
                            finish(&mut store,s,&events);active=None;
                            let _=events.send(Event::Ended);
                            let _=events.send(Event::Preparing(jogo.name.clone(),launch_deadline(&jogo).as_secs() as u8));
                            // A Steam recusa abrir de novo enquanto não vê que ele fechou.
                            let ate=Instant::now()+Duration::from_secs(15);
                            while jogo.target.starts_with("steam://")&&crate::steam_loja::jogo_aberto_na_steam()&&Instant::now()<ate{std::thread::sleep(Duration::from_millis(200));}
                            let _=events.send(Event::Notice(format!("{} caiu ao abrir e está abrindo de novo, de outro jeito",jogo.name)));
                            let _=exit_tx.send((0,Command::Launch(jogo)));
                            continue;
                        }
                    }
                    /* A CAIXA DE ERRO DO WINDOWS, por cima de tudo, e o jogo parado atrás dela esperando o OK. */
                    if s.opened.elapsed()<Duration::from_secs(180)&&erro_visto.elapsed()>=Duration::from_millis(500) {
                        erro_visto=Instant::now();
                        let achado=crate::erro_windows::abertas().into_iter().find_map(|e|{
                            let raiz=s.root.clone().or_else(||Path::new(&s.game.target).parent().filter(|_|Path::new(&s.game.target).is_absolute()).map(Path::to_path_buf))?;
                            let exe=crate::erro_windows::no_jogo(&raiz,&e.exe)?;
                            Some((e,exe,raiz))
                        });
                        if let Some((e,exe,raiz))=achado {
                            e.fechar();
                            let _=s.close();
                            let jogo=s.game.clone();
                            if s.started{finish(&mut store,s,&events);}
                            active=None;
                            let _=events.send(Event::Ended);
                            let mod_=crate::erro_windows::reshade(&exe).map(|p|(p,crate::dlss5_ficha::anti_cheat(&[Some(&raiz),exe.parent()])));
                            let motivo=e.motivo(&jogo.name);
                            let _=events.send(Event::NaoAbriu(jogo,motivo,mod_));
                            continue;
                        }
                    }
                    for p in &mut s.processes {
                        if p.exit_watch.is_none() && p.alive() {p.exit_watch=crate::process_exit::Watch::new(p.handle,exit_tx.clone());}
                    }
                    /* LAUNCHER EM QUALQUER MOMENTO, não só antes do jogo: um jogo que
                     * abre um launcher, depois o jogo, depois outro launcher (ou volta
                     * a ele ao sair) tem cada um apresentado pelo controle, com LB+RB.
                     * Só enquanto nenhuma janela de jogo está à vista. */
                    if !s.started || !s.playing() {
                        if let Some(target)=s.launcher(){
                            /* O PRAZO PAUSA COM UM LAUNCHER À VISTA. Ele é de quanto
                             * esperar o jogo aparecer; um launcher aberto está
                             * esperando a pessoa (configurações, leia-me), não
                             * travado. Fechá-lo aos 90 s jogava fora o que ela
                             * estava fazendo. Some o launcher (Play), o prazo
                             * recomeça inteiro para o jogo abrir. */
                            if !s.started { s.waiting=Instant::now(); }
                            if last_launcher.as_ref().is_none_or(|last|!last.same_window(&target)||last.class!=target.class){
                                if target.class=="#32770"{if let Some(t)=unsafe{crate::bridge_win::texto_do_aviso(crate::bridge_win::hwnd(&target))}{aviso=Some((s.opened,t));}}
                                last_launcher=Some(target.clone());let _=events.send(Event::Launcher(target));
                            }
                        }else{last_launcher=None;}
                    } else { last_launcher=None; }
                    if !s.started {
                        if trabalho.0.elapsed()>=Duration::from_secs(8) {
                            let agora=s.trabalho();
                            trabalho=(Instant::now(),agora,agora>trabalho.1);
                        }
                        let remaining=s.deadline().as_secs().saturating_sub(s.waiting.elapsed().as_secs()) as u8;
                        if waiting_second!=Some(remaining){waiting_second=Some(remaining);let _=events.send(Event::Preparing(s.game.name.clone(),remaining));}
                    }
                    /* JANELA COM BORDA VIRA TELA CHEIA, e o executável que de fato é
                     * o jogo (achado só agora, fora da pasta prevista) fica marcado
                     * para a próxima abertura. */
                    // O emulador aberto por fora fica como a pessoa o deixou: em janela é em janela.
                    if s.started && s.game.emulador.is_none() && crate::tela_cheia::ligada() {
                        // Uma folga para ele pôr a própria tela cheia. Curta: até aqui a janela com borda está à vista.
                        if let Some(t)=s.window().filter(|_|s.opened.elapsed()>=Duration::from_millis(300)){guarda.conferir(crate::bridge_win::hwnd(&t));}
                        for p in s.processes.iter().filter(|p|p.was_game) {
                            if let Some(exe)=p.path(){ if marcados.insert(exe.to_path_buf()){crate::tela_cheia::marcar_dpi(exe);} }
                        }
                    }
                    if s.playing() && !s.started {
                        s.started=true;s.counted=Instant::now();
                        if let Some(store)=store.as_mut(){
                            if let Err(e)=store.begin(s.saved(now())){let _=events.send(Event::Notice(e.to_string()));}
                            let _=events.send(Event::History(store.history()));
                        }
                        checkpoint=Instant::now();let _=events.send(Event::Started(s.game.clone()));
                        s.resume(next_focus(),&events);
                    }
                    /* A janela do jogo sumiu mas um launcher da sessão está aberto (o
                     * jogo voltou para ele, ou abriu outro): a sessão continua, e o
                     * launcher está na tela pelo controle. Fechado ele, a sessão acaba. */
                    if s.started && !s.playing() && last_launcher.is_none() && (s.game_processes_ended() || s.last_alive.elapsed() > Duration::from_secs(3)) {
                        // Restore the shell before journal I/O; disk latency must
                        // never delay recovery after a crashed game.
                        let _ = events.send(Event::Ended);
                        finish(&mut store,s,&events);active = None;
                    } else if !s.started && !s.processes.is_empty() && !s.alive() && s.last_alive.elapsed()>Duration::from_secs(3) {
                        // Closing a launcher before Play is cancellation, not a
                        // ten-minute wait and not a recorded gameplay session.
                        /* SÓ QUE UM JOGO QUE MORRE AO ABRIR NÃO É LANÇADOR FECHADO: com
                         * código de erro e em poucos segundos, a tela diz isso, em vez
                         * de "o launcher foi fechado" e de nada ter acontecido. */
                        let caiu = s.processes.first().and_then(Process::exit_code)
                            .filter(|&code| code >= 0xC000_0000 && code != u32::MAX || code != 0 && code != u32::MAX && s.opened.elapsed() < Duration::from_secs(20));
                        let nome = s.game.name.clone();
                        let desta = s.opened;
                        active=None;
                        match caiu {
                            Some(code) => {
                                let dito=aviso.take().filter(|a|a.0==desta).map(|a|avisou_e_fechou(&nome,&a.1));
                                let _=events.send(Event::Error(dito.unwrap_or_else(||fechou_ao_abrir(&nome, code))));
                            }
                            None => { let _=events.send(Event::Ended); }
                        }
                    } else if let Some(code)=(!s.started&&s.processes.is_empty()&&calados.0.elapsed()>=Duration::from_secs(1))
                        .then(||{calados.0=Instant::now();s.root.as_ref().and_then(|r|calados.1.olhar(s.opened,r))}).flatten() {
                        let nome=s.game.name.clone();
                        active=None;
                        let _=events.send(Event::Error(fechou_sozinho(&nome,code)));
                    } else if !s.started && s.waiting.elapsed()>=s.deadline() {
                        // Re-check immediately before closing only the processes
                        // owned by this attempt. Shared Steam/EA clients are not
                        // part of the game's tracked installation/process tree.
                        s.refresh();
                        if s.playing(){continue;}
                        /* AINDA CARREGANDO NÃO É TRAVADO. O jogo instalado em outro PC lê o executável pela
                         * rede antes da primeira janela: o Wukong levava 85 a 95 s e era fechado bem na hora
                         * de aparecer (medido em 27/12/2026). Enquanto ele anda, espera-se mais. */
                        if trabalho.2&&s.opened.elapsed()<CARREGANDO {
                            s.waiting=Instant::now().checked_sub(s.deadline().saturating_sub(Duration::from_secs(10))).unwrap_or_else(Instant::now);
                            continue;
                        }
                        // Saiu com erro agora há pouco: o prazo venceu antes de se ter certeza, e o motivo é esse.
                        if let Some(code)=calados.1.mortos.filter(|_|calados.1.de==Some(s.opened)).and_then(|_|calados.1.queda(Duration::MAX)) {
                            let nome=s.game.name.clone();
                            active=None;
                            let _=events.send(Event::TimedOut(fechou_sozinho(&nome,code)));
                            continue;
                        }
                        let wait=s.deadline().as_secs();let result=match s.close_launcher(){Ok(false)=>continue,Ok(true)=>Ok(()),Err(e)=>Err(e)};active=None;
                        let message=match result{Ok(())=>format!("O jogo não iniciou em {wait} segundos. O launcher desta tentativa foi fechado. Você pode tentar novamente."),Err(e)=>format!("O jogo não iniciou em {wait} segundos. {e}")};
                        let _=events.send(Event::TimedOut(message));
                    } else if s.started&&checkpoint.elapsed()>=Duration::from_secs(15){
                        if let Some(store)=store.as_mut(){
                            if let Err(e)=store.elapsed(s.identities(),now(),jogado(s.counted.elapsed())){let _=events.send(Event::Notice(e.to_string()));}
                            s.counted+=Duration::from_secs(s.counted.elapsed().as_secs());
                            let _=events.send(Event::History(store.history()));
                        }
                        checkpoint=Instant::now();
                    }
                }
                if active.is_some() { acabou=Instant::now(); }
                if active.is_none() { sem_foco = crate::jogo_sem_foco::Sessao::default(); pecas=crate::retomar::Pecas::default(); crate::guarda_tv::alvo(0, &[]); }
                if crate::retomar::ha_o_que_podar() && podei.elapsed()>=Duration::from_secs(2) {
                    podei=Instant::now();
                    let antes=crate::retomar::quantos();
                    crate::retomar::podar();
                    crate::retomar::esfriar_os_pausados();
                    if crate::retomar::quantos()!=antes{let _=events.send(Event::Guardados);}
                }
            }
            marcar_atras(&[]);
            crate::guarda_tv::alvo(0, &[]);
            drop(sem_foco);
            if let (Some(store),Some(s))=(store.as_mut(),active.as_ref()){
                if s.started{let _=store.elapsed(s.identities(),now(),jogado(s.counted.elapsed()));}
            }
            // Exiting the dashboard never terminates a game. Handles simply close.
        }).expect("a linha da sessão");
        Self { tx, rx }
    }
    pub fn send(&self, command: Command) {
        /* O JOGO PODE TOMAR A FRENTE. Aberto pela Steam (ou por um launcher), o
         * processo do jogo não é filho de quem está na frente e o Windows não o
         * deixa ganhar o foco: ele nasce atrás da Vitrine, e um jogo em tela
         * cheia exclusiva que nasce sem foco cai para janela. Quem está na frente
         * (a Vitrine, que manda abrir) libera o foco para o próximo que pedir. */
        if matches!(command,Command::Launch(_)){crate::foco_trava::liberar();unsafe{let _=AllowSetForegroundWindow(ASFW_ANY);}}
        let ticket=if matches!(command,Command::Resume){next_focus()}else{0};let _=self.tx.send((ticket,command));}
    pub fn poll(&self) -> Option<Event> { self.rx.try_recv().ok() }
}

/// O tempo jogado desde a última conta, que é feita a cada 15 s. O PC DORMINDO CONTA NO RELÓGIO: uma noite
/// suspenso com o jogo aberto virava oito horas jogadas.
fn jogado(desde:Duration)->u64 { desde.as_secs().min(120) }
fn finish(store:&mut Option<crate::session_store::Store>,s:&Session,events:&crate::wake::Sender<Event>){
    if let Some(store)=store.as_mut(){
        // Exclude the exit debounce; never count time after the observed game ended.
        let at=crate::session_store::now().saturating_sub(s.last_alive.elapsed().as_secs());
        let result=if s.started{store.elapsed(s.identities(),at,jogado(s.last_alive.saturating_duration_since(s.counted))).and_then(|_|store.end())}else{store.end()};
        if let Err(e)=result{let _=events.send(Event::Notice(e.to_string()));}
        let _=events.send(Event::History(store.history()));
    }
    // Aberto atrás de outro, ele ainda pode ser guardado de novo, e o arquivo dele poupa quase todo o trabalho.
    if !s.alive(){crate::retomar::esquecer(&s.game.target);}
}
#[derive(PartialEq)]
enum Ficou { Aberto, Guardado, Fechado }
/// O processo que o quick resume guarda, e se a peça está nele.
#[derive(Clone, Copy)]
struct Quem { pid:u32, nasceu:u64, completo:bool }
/// Leva o jogo da sessão para o SSD. O que ficar aberto segue como estava, e a pessoa sabe por quê.
fn guardar(s:&mut Session,Quem{pid,nasceu,completo}:Quem,proximo:Option<&str>,store:&mut Option<crate::session_store::Store>,events:&crate::wake::Sender<Event>)->Ficou{
    use crate::retomar::Falha;
    let _=events.send(Event::Guardando(s.game.name.clone()));
    s.refresh();
    let salvo=s.saved(crate::session_store::now());
    // O completo que não deu certo deixa o jogo andando, como estava: o leve ainda serve, e ninguém perde nada.
    let r=if completo{crate::retomar::guardar(salvo.clone(),pid,nasceu,proximo)}else{Err(Falha::Fica(String::new()))};
    let r=match r{
        Err(Falha::Fica(motivo))=>crate::retomar::guardar_leve(salvo,pid,nasceu).map_err(|e|Falha::Fica(if motivo.is_empty(){e}else{format!("{motivo}, e {e}")})),
        r=>r,
    };
    match r{
        Ok(())=>{finish(store,s,events);let _=events.send(Event::Guardado(s.game.clone()));Ficou::Guardado}
        Err(Falha::Fica(motivo))=>{
            // Logo em seguida é como sempre foi: abrir outro jogo fecha este. Passado um tempo, tenta-se guardar de novo.
            s.nao_guarda=Some(Instant::now());
            let _=events.send(Event::Error(format!("Não consegui guardar {}: {motivo}. Ele continua aberto; se abrir outro jogo no próximo minuto, ele fecha.",s.game.name)));
            Ficou::Aberto
        }
        Err(Falha::Fechou(motivo))=>{
            finish(store,s,events);let _=events.send(Event::Ended);
            let _=events.send(Event::Notice(format!("{} fechou ao ser guardado: {motivo}.",s.game.name)));
            Ficou::Fechado
        }
    }
}

impl Drop for Service { fn drop(&mut self) {let _=self.tx.send((0,Command::Shutdown));} }

struct Process { handle: HANDLE, pid: u32, exe:Option<PathBuf>, was_game:bool, exit_watch:Option<crate::process_exit::Watch> }
impl Drop for Process { fn drop(&mut self) { self.exit_watch.take(); unsafe { let _ = CloseHandle(self.handle); } } }
impl Process {
    fn open(pid: u32) -> Option<Self> {
        unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().map(|handle| Self::from_handle(handle,pid)) }
    }
    fn from_handle(handle:HANDLE,pid:u32)->Self {
        let mut buf=[0u16;32768];let mut len=buf.len() as u32;
        let exe=unsafe{QueryFullProcessImageNameW(handle,PROCESS_NAME_WIN32,PWSTR(buf.as_mut_ptr()),&mut len).ok()}
            .map(|_|PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])));
        Self {handle,pid,exe,was_game:false,exit_watch:None}
    }
    fn alive(&self) -> bool { unsafe { WaitForSingleObject(self.handle, 0) == WAIT_TIMEOUT } }
    /// O código com que o processo saiu, se já saiu.
    fn exit_code(&self) -> Option<u32> {
        if self.alive() { return None; }
        let mut code = 0u32;
        unsafe { windows::Win32::System::Threading::GetExitCodeProcess(self.handle, &mut code).ok()?; }
        Some(code)
    }
    fn path(&self) -> Option<&Path> {self.exe.as_deref()}
    fn terminate(&self) -> Result<(), String> {
        if !self.alive() { return Ok(()); }
        // Duplicate the held handle, never reopen by PID (which could be reused).
        unsafe {
            let mut kill = HANDLE::default();
            DuplicateHandle(GetCurrentProcess(), self.handle, GetCurrentProcess(), &mut kill,
                PROCESS_TERMINATE.0 | PROCESS_SYNCHRONIZE.0, false, DUPLICATE_HANDLE_OPTIONS(0))
                .map_err(|e| format!("Nao consegui encerrar o jogo anterior: {e}"))?;
            let result = TerminateProcess(kill, 0).map_err(|e| format!("O jogo anterior recusou encerrar: {e}"));
            if result.is_ok() { WaitForSingleObject(kill, 5000); }
            let _ = CloseHandle(kill);
            result
        }
    }
}
/// O mais que se espera um jogo que segue carregando sem mostrar janela nenhuma.
const CARREGANDO: Duration = Duration::from_secs(360);
/// Quanto esperar o jogo aparecer.
///
/// UM JOGO DA STEAM GANHA NOVENTA SEGUNDOS: entre o "Jogar" e a janela, a Steam
/// pode sincronizar a nuvem, preparar shaders, instalar pré-requisitos ou abrir
/// o anti-cheat, e nada disso é um launcher desta tentativa para fechar — o
/// cliente é compartilhado. Com quinze, a sessão desistia de jogos que ainda
/// abriam; o jogo chegava sem dono e a Vitrine o tratava como janela estranha.
/// O da Epic, da Ubisoft, da EA, da Rockstar… também: o cliente abre, entra na conta e confere a nuvem antes do jogo.
fn launch_deadline(game: &Game) -> Duration {
    // O da Loja do Windows também: a licença dele é conferida antes da primeira janela.
    Duration::from_secs(if pela_loja(game) || game.target.starts_with(crate::launch::PACKAGE_PREFIX) { 90 } else { 15 })
}
/// Quem abre o jogo é o cliente da loja: o processo dele não é o do jogo, que é achado pela pasta.
fn pela_loja(game: &Game) -> bool {
    game.steam_id != 0 || crate::lojas_pc::pelo_cliente(&game.target)
}
fn pasta_da_loja(steam_id: u32, target: &str) -> Option<PathBuf> {
    if steam_id != 0 { crate::installed::steam_game_by_id(steam_id).map(|g| g.install_dir) } else { crate::lojas_pc::pasta(target) }
}
/// `waiting` é de onde o prazo de abertura conta: recomeça enquanto um launcher
/// visível espera a pessoa (Batman: Arkham, configurações antes do Play).
struct Session { game: Game, root: Option<PathBuf>, processes: Vec<Process>, last_alive: Instant, opened:Instant, waiting:Instant, started:bool, counted:Instant,
    /// Quando o quick resume não deu certo com este jogo. Quase sempre é do momento (uma tela de carregamento, a RAM
    /// cheia): valer para sempre fazia o jogo fechar da próxima vez, com o que não foi salvo.
    nao_guarda:Option<Instant> }
/// Por quanto tempo abrir outro jogo "assim mesmo" fecha o que não pôde ser guardado.
const ASSIM_MESMO: Duration = Duration::from_secs(60);
impl Session {
    /// O processo que o quick resume pode levar: o da janela do jogo, com a peça dentro.
    fn guardavel(&self,pecas:&crate::retomar::Pecas)->Option<Quem>{
        if !crate::retomar::ligado()||self.nao_guarda.is_some_and(|t|t.elapsed()<ASSIM_MESMO)||!self.started{return None;}
        let t=self.window()?;
        if pecas.pronta(t.pid,t.born){return Some(Quem{pid:t.pid,nasceu:t.born,completo:true});}
        pecas.leve_serve().then_some(Quem{pid:t.pid,nasceu:t.born,completo:false})
    }
    /// A sessão de um jogo que voltou do SSD. A janela dele reaparece um instante depois.
    fn de_volta(salvo:&crate::session_store::Active,pedido:&Game)->Option<Self>{
        let ate=Instant::now()+Duration::from_secs(3);
        loop{
            if let Some(mut s)=Self::restore(salvo){s.game=pedido.clone();return Some(s);}
            if Instant::now()>=ate{return None;}
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn deadline(&self) -> Duration { launch_deadline(&self.game) }
    /// Uma conta que só cresce enquanto os processos do jogo trabalham: páginas trazidas do disco ou da
    /// rede (é assim que um executável carrega), processador e leitura. Parado de verdade, ela para.
    /// Os que ainda não têm janela contam: é neles que o carregamento acontece.
    fn trabalho(&self)->u64{
        let sem_janela=self.root.as_ref().map(|r|discover(r,false)).unwrap_or_default();
        use windows::Win32::System::{ProcessStatus::{K32GetProcessMemoryInfo,PROCESS_MEMORY_COUNTERS},Threading::{GetProcessIoCounters,IO_COUNTERS}};
        self.processes.iter().filter(|p|p.alive()&&!sem_janela.iter().any(|s|s.pid==p.pid)).chain(&sem_janela).map(|p|unsafe{
            let mut m=PROCESS_MEMORY_COUNTERS::default();
            let _=K32GetProcessMemoryInfo(p.handle,&mut m,std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
            let mut io=IO_COUNTERS::default();
            let _=GetProcessIoCounters(p.handle,&mut io);
            let (mut c,mut e,mut k,mut u)=(FILETIME::default(),FILETIME::default(),FILETIME::default(),FILETIME::default());
            let _=GetProcessTimes(p.handle,&mut c,&mut e,&mut k,&mut u);
            let ms=|t:FILETIME|((t.dwHighDateTime as u64)<<32|t.dwLowDateTime as u64)/10_000;
            m.PageFaultCount as u64/500+(ms(k)+ms(u))/250+io.ReadTransferCount/(1<<20)
        }).sum()
    }
    fn launcher(&self)->Option<crate::bridge_model::Target>{
        struct Visit<'a>{processes:&'a[Process],found:Option<crate::bridge_model::Target>}
        unsafe extern "system" fn visit(hwnd:HWND,data:LPARAM)->BOOL{
            let v=&mut *(data.0 as *mut Visit);let pid=crate::bridge_win::dono(hwnd);
            if IsWindowVisible(hwnd).as_bool()&&windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(hwnd).as_bool(){
                if let Some(p)=v.processes.iter().find(|p|p.pid==pid&&p.alive()&&!game_window(p,hwnd)){
                    if let Some(target)=crate::bridge_win::target(hwnd).filter(|t|!nao_e_o_jogo(&t.class)){
                        if process_times(p).is_some_and(|(born,_)|born==target.born){v.found=Some(target);return BOOL(0);}
                    }
                }
            }BOOL(1)
        }
        let mut v=Visit{processes:&self.processes,found:None};unsafe{crate::bridge_win::cada_janela(visit,LPARAM(&mut v as *mut _ as isize));}v.found
    }
    fn window(&self)->Option<crate::bridge_model::Target>{
        struct Visit<'a>{processes:&'a[Process],found:Option<crate::bridge_model::Target>,area:i64}
        unsafe extern "system" fn visit(hwnd:HWND,data:LPARAM)->BOOL{
            let v=&mut *(data.0 as *mut Visit);let pid=crate::bridge_win::dono(hwnd);
            if !IsWindowVisible(hwnd).as_bool()||GetWindowLongW(hwnd,GWL_EXSTYLE) as u32&WS_EX_TOOLWINDOW.0!=0{return BOOL(1);}
            if let Some(p)=v.processes.iter().find(|p|p.pid==pid&&p.alive()&&game_window(p,hwnd)){
                // Minimizada, ou em tela cheia exclusiva depois de perder o
                // foco (Lies of P, Unreal), a janela informa 0×0 e fica fora da
                // tela — e continua sendo A janela do jogo. Com área zero ela
                // era descartada e "Retomar" dizia que o jogo não tinha janela.
                let mut rect=RECT::default();let _=GetClientRect(hwnd,&mut rect);let area=((rect.right as i64)*(rect.bottom as i64)).max(1);
                if area>v.area {if let Some(target)=crate::bridge_win::target(hwnd){
                    if process_times(p).is_some_and(|(born,_)|born==target.born){v.area=area;v.found=Some(target);}
                }}
            }BOOL(1)
        }
        let mut v=Visit{processes:&self.processes,found:None,area:0};
        unsafe{crate::bridge_win::cada_janela(visit,LPARAM(&mut v as *mut _ as isize));}v.found
    }
    /// O jogo que acabou de abrir, ainda sem janela: o que o Tungsten abriu, o que esse chamou (o
    /// executável da raiz de um jogo em Unreal só chama o de verdade) ou, aberto pelo cliente da
    /// loja, o que nasceu na pasta dele.
    fn antes_da_janela(&self)->Option<crate::bridge_model::Target>{
        if self.started||self.opened.elapsed().as_secs()>=60{return None;}
        let da_pasta=match &self.root {
            Some(root)=>discover(root,false),
            None if Path::new(&self.game.target).extension().is_some_and(|e|e.eq_ignore_ascii_case("exe"))&&!self.game.target.starts_with(crate::emulators::PREFIX)=>Vec::new(),
            None=>return None,
        };
        let vivos:Vec<&Process>=self.processes.iter().chain(&da_pasta).filter(|p|p.alive()&&launcher_profile(p).is_none()).collect();
        let nomes:Vec<_>=vivos.iter().map(|p|p.path().map_or((String::new(),0),|e|(e.file_name().unwrap_or_default().to_string_lossy().to_lowercase(),std::fs::metadata(e).map_or(0,|m|m.len())))).collect();
        let p=vivos[o_do_jogo(&nomes)?];let exe=p.path()?;
        Some(crate::bridge_model::Target{hwnd:0,pid:p.pid,born:process_times(p)?.0,exe:exe.to_string_lossy().into_owned(),title:String::new(),class:String::new()})
    }
    fn identities(&self)->Vec<crate::session_store::Identity>{
        self.processes.iter().filter(|p|p.alive()).filter_map(|p|Some(crate::session_store::Identity{
            pid:p.pid,created:process_times(p)?.0,exe:p.path()?.to_owned(),
        })).collect()
    }
    fn saved(&self,checkpoint:u64)->crate::session_store::Active{
        crate::session_store::Active{target:self.game.target.clone(),name:self.game.name.clone(),steam_id:self.game.steam_id,
            xbox_id:self.game.xbox_id,processes:self.identities(),checkpoint}
    }
    fn restore(saved:&crate::session_store::Active)->Option<Self>{
        let processes:Vec<_>=saved.processes.iter().filter_map(|identity|{
            let p=Process::open(identity.pid)?;
            (p.alive()&&process_times(&p)?.0==identity.created&&p.path()?==identity.exe).then_some(p)
        }).collect();
        if !processes.iter().any(is_game_process){return None;}
        let root=pasta_da_loja(saved.steam_id,&saved.target);
        // O emulador que já rodava: o que ele tem aberto agora é que diz o jogo.
        let emulador=processes.iter().filter_map(Process::path).find(|p|crate::emulador_aberto::sistema(p).is_some()).map(Path::to_path_buf);
        Some(Self{game:Game{target:saved.target.clone(),name:saved.name.clone(),steam_id:saved.steam_id,xbox_id:saved.xbox_id,emulador,..Default::default()},
            root,processes,last_alive:Instant::now(),opened:Instant::now(),waiting:Instant::now(),started:true,counted:Instant::now(),nao_guarda:None})
    }
    fn launch(game: Game) -> Result<Self, String> {
        let root = if pela_loja(&game) {
            Some(pasta_da_loja(game.steam_id, &game.target)
                .ok_or(if game.steam_id != 0 { "A instalacao desse jogo nao foi encontrada na Steam" } else { "A instalação desse jogo não foi encontrada na loja dele" })?)
        } else {
            None // Local targets are tracked by returned handle, never by a broad folder.
        };
        let handle = if let (Some(n),Some(id))=(game.inicio,crate::inicio_steam::appid(&game.target)){crate::foco_trava::liberar();crate::inicio_steam::abrir(id,n);HANDLE::default()}else if game.target.starts_with(crate::emulators::PREFIX){crate::emulators::start(&game.target)?}else{crate::launch::start_tracked(&game.target).ok_or("Nao consegui abrir esse jogo")?};
        let mut session = Self { game, root, processes: Vec::new(), last_alive: Instant::now(),opened:Instant::now(),waiting:Instant::now(),started:false,counted:Instant::now(),nao_guarda:None };
        // Steam's returned process is the client or a temporary launcher, never the game.
        if !handle.is_invalid() {
            if !pela_loja(&session.game) {
                session.processes.push(Process::from_handle(handle,unsafe{GetProcessId(handle)}));
            } else { unsafe { let _ = CloseHandle(handle); } }
        }
        // The actor keeps accepting Resume/Launch while a login or launcher is open.
        Ok(session)
    }
    fn alive(&self) -> bool { self.processes.iter().any(Process::alive) }
    /// O processo é deste jogo, e está vivo.
    fn dono_de(&self,pid:u32)->bool { pid!=0&&self.processes.iter().any(|p|p.pid==pid&&p.alive()) }
    fn playing(&self)->bool {
        self.processes.iter().any(is_game_process)
    }

    fn refresh(&mut self) {
        // Keep dead parent handles until the session ends, so child ownership
        // can be checked against the parent's lifetime instead of a bare PID.
        for child in discover_children(&self.processes) {
            if !self.processes.iter().any(|p|p.pid==child.pid) { self.processes.push(child); }
        }
        if !self.playing() { if let Some(root) = self.root.as_ref() {
            for p in discover(root,true) {
                if !self.processes.iter().any(|existing| existing.pid == p.pid) { self.processes.push(p); }
            }
        }
        }
        for p in &mut self.processes { if is_game_process(p) { p.was_game=true; } }
        if self.playing() || (!self.started && self.alive()) { self.last_alive = Instant::now(); }
    }
    fn resume(&self,ticket:u64,events:&crate::wake::Sender<Event>) {
        // Resolve identity on the actor; activation belongs to the UI thread,
        // which still owns foreground permission. Never minimize speculatively.
        if let Some(target)=self.window().or_else(||self.launcher()) {
            let _=events.send(Event::ResumeTarget(target,ticket));
        } else { let _=events.send(Event::Error("A janela do jogo não está disponível para retomar.".into())); }
    }
    fn game_processes_ended(&self)->bool {
        self.processes.iter().any(|p|p.was_game) && !self.processes.iter().any(|p|p.was_game&&p.alive())
    }
    fn close_launcher(&mut self)->Result<bool,String>{
        self.refresh();
        if self.playing(){return Ok(false);}
        // Close only a launcher window. A game may appear between the deadline
        // and WM_CLOSE handling, even in the same PID; preserve that handoff.
        if let Some(target)=self.launcher(){unsafe{
            let hwnd=crate::bridge_win::hwnd(&target);
            if crate::bridge_win::check(&target).is_ok(){let _=PostMessageW(hwnd,WM_CLOSE,WPARAM(0),LPARAM(0));}
        }}
        let deadline=Instant::now()+Duration::from_secs(4);
        while self.alive()&&Instant::now()<deadline{
            self.refresh();if self.playing(){return Ok(false);}
            std::thread::sleep(Duration::from_millis(50));
        }
        for process in &self.processes{
            if self.playing(){return Ok(false);}
            process.terminate()?;
        }
        self.refresh();
        if self.playing(){return Ok(false);}
        if self.alive(){return Err("O launcher não respondeu ao fechamento. Tente novamente.".into());}
        Ok(true)
    }
    fn close(&mut self) -> Result<(), String> {
        self.refresh();
        if let Some(root) = self.root.as_ref() {
            for p in discover(root,true) { if !self.processes.iter().any(|known|known.pid == p.pid) { self.processes.push(p); } }
        }
        for p in &self.processes { crate::jogo_sem_foco::mandado_fechar(p.pid); }
        visit_windows(&self.processes, false,0);
        let deadline = Instant::now() + Duration::from_secs(4);
        while self.alive() && Instant::now() < deadline { std::thread::sleep(Duration::from_millis(50)); }
        for process in &self.processes { process.terminate()?; }
        self.refresh();
        if self.alive() { return Err("O jogo anterior ainda esta aberto; a troca foi cancelada".into()); }
        Ok(())
    }
}
/* JOGO RODANDO QUE A TUNGSTEN NÃO ABRIU (ou que ela perdeu de vista): sem sessão,
 * a cada 2 s ela procura uma janela de jogo — um processo com Direct3D, Vulkan ou
 * OpenGL carregado, com a janela cobrindo o monitor ou morando numa pasta de jogos —
 * e o adota. Daí em diante é uma sessão como as outras: "Retomar" e o tempo jogado. */

/// Programas que desenham com a placa e ocupam a tela, mas não são jogo.
const NAO_E_JOGO: &[&str] = &[
    "chrome.exe", "msedge.exe", "msedgewebview2.exe", "firefox.exe", "opera.exe", "opera_gx.exe", "brave.exe", "vivaldi.exe",
    "discord.exe", "steam.exe", "steamwebhelper.exe", "epicgameslauncher.exe", "eadesktop.exe", "galaxyclient.exe",
    "obs64.exe", "obs32.exe", "vlc.exe", "mpv.exe", "mpc-hc64.exe", "mpc-be64.exe", "potplayermini64.exe", "spotify.exe",
    "explorer.exe", "applicationframehost.exe", "textinputhost.exe", "searchhost.exe", "startmenuexperiencehost.exe",
    "shellexperiencehost.exe", "lockapp.exe", "dwm.exe", "code.exe", "ms-teams.exe", "whatsapp.exe", "windowsterminal.exe",
    "powershell.exe", "pwsh.exe", "cmd.exe", "conhost.exe", "taskmgr.exe", "parsecd.exe", "moonlight.exe",
    // Do Xbox no Windows: ficavam horas como "jogo aberto", e o de verdade não era visto.
    // Moram na pasta de jogos da Steam, desenham com a placa e não são jogo.
    "wallpaper32.exe", "wallpaper64.exe", "wallpaperservice32.exe", "losslessscaling.exe", "vrmonitor.exe", "vrcompositor.exe",
    "gamingservicesui.exe", "xboxgamebarwidgets.exe", "xboxpcapp.exe", "xboxapp.exe", "gamebar.exe", "gamebarftserver.exe",
];
const APIS_3D: &[&str] = &["d3d9.dll", "d3d10.dll", "d3d10_1.dll", "d3d11.dll", "d3d12.dll", "vulkan-1.dll", "opengl32.dll"];
/// As dos jogos antigos: só contam para o que já se sabe que mora com os jogos.
const APIS_ANTIGAS: &[&str] = &["ddraw.dll", "d3d8.dll"];

/// As pastas onde moram jogos (lidas uma vez por sessão do serviço).
///
/// As de outro PC vêm à parte (`.1`) e só servem para um executável de lá: desligado, ele prenderia por uns 20 s quem
/// só quer saber de um jogo daqui.
fn raizes_de_jogos() -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut fora = Vec::new();
    let mut r = crate::download::pastas_nos_discos();
    if let Some(l) = std::env::var_os("LOCALAPPDATA") { r.push(PathBuf::from(l).join("Vitrine").join("Jogos")); }
    if let Some(root) = crate::installed::steam_root() {
        let (daqui, de_la) = crate::installed::steam_pastas_de_jogos(&root);
        r.extend(daqui);
        fora = de_la;
    }
    r.extend(crate::lojas_pc::jogos().into_iter().map(|g| g.install_dir));
    for letra in ['C', 'D', 'E', 'F'] { r.push(PathBuf::from(format!("{letra}:\\XboxGames"))); }
    (r, fora)
}

/// O que se sabe para reconhecer um jogo aberto por fora: as pastas de jogos e a Biblioteca.
/// O que se sabe de um executável só pelo caminho dele.
#[derive(Clone, Debug, Default, PartialEq)]
struct Sabe {
    /// Qual jogo da Biblioteca é.
    na_biblioteca: Option<usize>,
    /// O pacote dele se declara jogo do Xbox.
    xbox: bool,
    /// O nome na lista de jogos conhecidos (vazio: é um jogo, e não se sabe qual).
    conhecido: Option<String> }
struct Onde { raizes: (Vec<PathBuf>, Vec<PathBuf>), jogos: Vec<(String, String)>, recebida: bool,
    /// O que já se respondeu de cada executável (ler as pastas a cada 2 s seria à toa).
    vistos: std::collections::HashMap<PathBuf, Sabe>,
    /// Os executáveis que já tiveram a lista de conquistas conferida.
    conferidos: std::collections::HashSet<String>,
    janelas: JanelasNovas }
/// QUEM ACABOU DE MOSTRAR UMA JANELA. O jogo que demora a aparecer já não é um processo novo, e só pela
/// idade dele ficava atrás da dashboard. Cada olhada diz quem tem janela; quem não tinha na anterior, é novo.
#[derive(Default)]
struct JanelasNovas { quando: Option<Instant>, desde: std::collections::HashMap<u32, Option<Instant>> }
impl JanelasNovas {
    fn olhar(&mut self, pids: impl Iterator<Item = u32>, agora: Instant) {
        // Depois de uma pausa (havia um jogo na sessão) não se sabe quando cada uma apareceu.
        let seguida = self.quando.is_some_and(|q| agora.duration_since(q) < Duration::from_secs(5));
        self.quando = Some(agora);
        let antes = std::mem::take(&mut self.desde);
        self.desde = pids.map(|p| (p, antes.get(&p).copied().unwrap_or(seguida.then_some(agora)))).collect();
    }
    fn nova(&self, pid: u32, agora: Instant) -> bool {
        self.desde.get(&pid).copied().flatten().is_some_and(|d| agora.duration_since(d) < Duration::from_secs(15))
    }
}
impl Onde {
    fn novo() -> Self { Self { raizes: raizes_de_jogos(), jogos: Vec::new(), recebida: false, vistos: Default::default(), conferidos: Default::default(), janelas: Default::default() } }
    fn receber(&mut self, jogos: Vec<(String, String)>) {
        // O que se instalou depois de o Matrix abrir também conta.
        if self.recebida { self.raizes = raizes_de_jogos(); }
        let primeira = !self.recebida;
        self.jogos = jogos; self.recebida = true; self.vistos.clear();
        /* REPACK ABERTO POR FORA: sem a lista ao lado, o emulador do crack ignora as conquistas, e ele
         * só a lê ao abrir. Pelo Jogar ela é escrita na hora; aqui, antes de a pessoa precisar. */
        let novos: Vec<PathBuf> = self.jogos.iter().map(|(a, _)| a).filter(|a| a.to_ascii_lowercase().ends_with(".exe") && Path::new(a).is_absolute())
            .filter(|a| self.conferidos.insert(a.to_lowercase())).map(PathBuf::from).collect();
        if crate::area_da_pessoa::copia_de_teste() { return; }
        if primeira { crate::exes_conhecidos::manter(); }
        if novos.is_empty() { return; }
        let _ = std::thread::Builder::new().name("vitrine-listas".into()).spawn(move || {
            unsafe { let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN); }
            for exe in novos.iter().filter(|e| e.is_file()) {
                if let Some(p) = crate::conquistas_extra::preparar_lista(exe) { eprintln!("conquistas: lista do repack escrita em {}", p.display()); }
            }
        });
    }
    fn conhece(&mut self, exe: &Path) -> Sabe {
        if crate::exes_conhecidos::chegou() { self.vistos.clear(); }
        if let Some(v) = self.vistos.get(exe) { return v.clone(); }
        let texto = exe.to_string_lossy();
        let na_biblioteca = self.jogos.iter().position(|(a, _)| caminho_do_alvo(a).eq_ignore_ascii_case(&texto))
            .or_else(|| crate::jogo_da_pasta_em(self.jogos.iter().map(|(a, _)| a.as_str()).enumerate(), exe));
        let v = Sabe { na_biblioteca, xbox: crate::xbox_loja::title_id(exe).is_some(), conhecido: crate::exes_conhecidos::de_quem(exe) };
        self.vistos.insert(exe.to_path_buf(), v.clone());
        v
    }
}
/// O executável de um alvo da Biblioteca, sem o prefixo de quem o abre.
fn caminho_do_alvo(alvo: &str) -> &str { alvo.strip_prefix(crate::xbox_loja::PREFIXO).unwrap_or(alvo) }

/// O alvo da Biblioteca de um aplicativo da Loja, pelo que o próprio processo diz ser.
fn alvo_do_pacote(p: &Process) -> Option<String> {
    let mut nome = [0u16; 256];
    let mut n = nome.len() as u32;
    unsafe { windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId(p.handle, &mut n, PWSTR(nome.as_mut_ptr())) }.is_ok()
        .then(|| format!("{}{}", crate::launch::PACKAGE_PREFIX, String::from_utf16_lossy(&nome[..(n as usize).saturating_sub(1)])))
}

/// Um jogo aberto atrás do da sessão, com o que o quick resume já tinha dele.
struct Atras { s: Session, pecas: crate::retomar::Pecas }
static ATRAS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
fn marcar_atras(v: &[Atras]) { *ATRAS.lock().unwrap_or_else(|e| e.into_inner()) = v.iter().map(|a| a.s.game.target.clone()).collect(); }
/// Este jogo está aberto atrás do da sessão?
pub fn atras(alvo: &str) -> bool { ATRAS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|a| a.eq_ignore_ascii_case(alvo)) }

/// Numa área de trabalho separada não há janela da frente: o teste diz qual é.
#[cfg(test)]
static FRENTE_DO_TESTE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
fn janela_da_frente() -> HWND {
    #[cfg(test)]
    return HWND(FRENTE_DO_TESTE.load(std::sync::atomic::Ordering::SeqCst) as *mut _);
    #[cfg(not(test))]
    unsafe { GetForegroundWindow() }
}
/// A janela da frente que não é do jogo da sessão, e quando ela foi olhada.
#[derive(Default)]
struct Frente { pid: u32, olhei: Option<Instant> }

/// O jogo que tomou a frente do da sessão: um dos de trás (`true`), ou um novo. SÓ O QUE É JOGO COM
/// CERTEZA (Biblioteca, loja, pasta de jogos) tira a sessão de outro: um programa qualquer em tela
/// cheia, não.
fn outro_na_frente(s: &mut Session, atras: &mut Vec<Atras>, frente: &mut Frente, onde: &mut Onde, emuladores: &mut Vec<crate::emulador_aberto::Vigia>) -> Option<(Atras, bool)> {
    let janela = janela_da_frente();
    let pid = if janela.0.is_null() { 0 } else { unsafe { crate::bridge_win::dono(janela) } };
    if pid == 0 || pid == std::process::id() || s.dono_de(pid) || crate::retomar::e_guardado(pid) { *frente = Frente::default(); return None; }
    // Na primeira vez só se anota: quem passa pela frente num Alt+Tab não troca nada.
    if frente.pid != pid { *frente = Frente { pid, olhei: None }; return None; }
    if frente.olhei.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) { return None; }
    frente.olhei = Some(Instant::now());
    if let Some(i) = atras.iter().position(|a| a.s.dono_de(pid)) { return Some((atras.remove(i), true)); }
    // Pode ser do próprio jogo: o launcher que acabou de chamar o de verdade.
    s.refresh();
    if s.dono_de(pid) { return None; }
    let (novo, certo) = avaliar(janela, pid, onde, emuladores, &std::env::current_exe().unwrap_or_default())?;
    if !certo { return None; }
    if novo.game.target.eq_ignore_ascii_case(&s.game.target) { s.processes.extend(novo.processes); return None; }
    if let Some(i) = atras.iter().position(|a| a.s.game.target.eq_ignore_ascii_case(&novo.game.target)) {
        let mut a = atras.remove(i);
        a.s.processes.extend(novo.processes);
        return Some((a, true));
    }
    Some((Atras { s: novo, pecas: Default::default() }, false))
}

/// A sessão passa a ser de outro jogo, e o de agora fica aberto atrás, com o tempo dele fechado.
fn trocar(active: &mut Option<Session>, atras: &mut Vec<Atras>, pecas: &mut crate::retomar::Pecas, novo: Atras, volta: bool, store: &mut Option<crate::session_store::Store>, events: &crate::wake::Sender<Event>) {
    let dele = std::mem::replace(pecas, novo.pecas);
    if let Some(mut s) = active.take() {
        s.last_alive = Instant::now();
        finish(store, &s, events);
        atras.push(Atras { s, pecas: dele });
    }
    marcar_atras(atras);
    let mut s = novo.s;
    s.counted = Instant::now();
    s.last_alive = Instant::now();
    if let Some(store) = store.as_mut() {
        let salvo = s.saved(crate::session_store::now());
        if let Err(e) = if volta { store.de_novo(salvo) } else { store.begin(salvo) } { let _ = events.send(Event::Notice(e.to_string())); }
        let _ = events.send(Event::History(store.history()));
    }
    *active = Some(s);
}

/// O executável carregou uma API 3D. `None`: o Windows não deixa olhar (é o que o anti-cheat faz).
fn usa_3d(pid: u32, antigas: bool) -> Option<bool> {
    unsafe {
        let mut foto = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
        // Com o jogo ainda carregando, a lista muda no meio e o Windows pede para tentar de novo.
        for _ in 0..4 {
            if !foto.as_ref().is_err_and(|e| e.code() == ERROR_BAD_LENGTH.to_hresult()) { break; }
            foto = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
        }
        let foto = match foto { Ok(f) => f, Err(e) => return if [ERROR_ACCESS_DENIED, ERROR_PARTIAL_COPY].iter().any(|c| e.code() == c.to_hresult()) { None } else { Some(false) } };
        let mut m = MODULEENTRY32W { dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
        let mut achou = false;
        let mut ok = Module32FirstW(foto, &mut m).is_ok();
        while ok && !achou {
            let fim = m.szModule.iter().position(|&c| c == 0).unwrap_or(m.szModule.len());
            let nome = String::from_utf16_lossy(&m.szModule[..fim]).to_ascii_lowercase();
            achou = APIS_3D.contains(&nome.as_str()) || antigas && APIS_ANTIGAS.contains(&nome.as_str());
            ok = Module32NextW(foto, &mut m).is_ok();
        }
        let _ = CloseHandle(foto);
        Some(achou)
    }
}

/// A janela cobre o monitor dela inteiro (tela cheia ou janela sem borda).
fn cobre_o_monitor(hwnd: HWND) -> bool {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() { return false; }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() { return false; }
        let m = info.rcMonitor;
        r.left <= m.left + 2 && r.top <= m.top + 2 && r.right >= m.right - 2 && r.bottom >= m.bottom - 2
    }
}

/// O que se sabe de uma janela candidata, para decidir sem Win32 (testável).
struct Candidata { exe: PathBuf, tela_cheia: bool, numa_pasta_de_jogos: bool, tres_d: bool }
fn e_jogo(c: &Candidata, eu: &Path) -> bool {
    let nome = c.exe.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let minusculo = c.exe.to_string_lossy().to_ascii_lowercase();
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_ascii_lowercase();
    if NAO_E_JOGO.contains(&nome.as_str()) || nome.starts_with("vitrine") || nome.ends_with("launcher.exe") || minusculo.starts_with(&windows) {
        return false;
    }
    if eu.parent().is_some_and(|d| minusculo.starts_with(&d.to_string_lossy().to_ascii_lowercase())) { return false; }
    c.tres_d && (c.tela_cheia || c.numa_pasta_de_jogos)
}

/// Só pelo executável: um navegador, o Windows e o próprio Matrix nunca são.
fn pode_ser_jogo(exe: &Path, eu: &Path) -> bool {
    e_jogo(&Candidata { exe: exe.to_path_buf(), tela_cheia: true, numa_pasta_de_jogos: true, tres_d: true }, eu)
}

/// Para quem só tem o número do processo (ver `janela_nova`).
pub(crate) fn pid_pode_ser_jogo(pid: u32) -> bool {
    pid != std::process::id() && Process::open(pid).is_some_and(|p| p.path().is_some_and(|e| pode_ser_jogo(e, &std::env::current_exe().unwrap_or_default())))
}

fn adotar(onde: &mut Onde, emuladores: &mut Vec<crate::emulador_aberto::Vigia>, atras: &[Atras]) -> Option<Session> {
    struct Visita { janelas: Vec<(HWND, u32)> }
    unsafe extern "system" fn visitar(hwnd: HWND, data: LPARAM) -> BOOL {
        let v = &mut *(data.0 as *mut Visita);
        if IsWindowVisible(hwnd).as_bool() && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
            && !IsIconic(hwnd).as_bool() {
            let pid = crate::bridge_win::dono(hwnd);
            if pid != 0 && pid != GetCurrentProcessId() && !crate::retomar::e_guardado(pid) { v.janelas.push((hwnd, pid)); }
        }
        BOOL(1)
    }
    let mut v = Visita { janelas: Vec::new() };
    unsafe { crate::bridge_win::cada_janela(visitar, LPARAM(&mut v as *mut _ as isize)); }
    onde.janelas.olhar(v.janelas.iter().map(|j| j.1), Instant::now());
    let eu = std::env::current_exe().unwrap_or_default();
    /* TODAS AS JANELAS DE CADA PROGRAMA, e não só a primeira: a de apoio (do Windows, de um mod) vem na
     * frente, e por ela o jogo inteiro era descartado. As sem tamanho ficam por último. */
    v.janelas.sort_by_key(|j| { let mut r = RECT::default(); unsafe { GetWindowRect(j.0, &mut r).is_err() || r.right <= r.left || r.bottom <= r.top } });
    // O executável de cada um só é olhado uma vez.
    let mut serve = std::collections::HashMap::<u32, bool>::new();
    emuladores.retain(|e| v.janelas.iter().any(|j| j.1 == e.pid));
    // O que é jogo com certeza passa na frente do que só parece um.
    let mut talvez = None;
    for (hwnd, pid) in v.janelas {
        // O de trás já é conhecido: ele volta por conta própria, e não como uma partida nova.
        if !*serve.entry(pid).or_insert_with(|| !atras.iter().any(|a| a.s.dono_de(pid)) && Process::open(pid).is_some_and(|p| p.path().is_some_and(|e| pode_ser_jogo(e, &eu)))) { continue; }
        match avaliar(hwnd, pid, onde, emuladores, &eu) {
            Some((s, true)) => { eprintln!("sessão: jogo adotado {} ({})", s.game.name, s.game.rodando.as_deref().unwrap_or(Path::new("")).display()); return Some(s); }
            Some((s, false)) => { talvez.get_or_insert(s); }
            None => {}
        }
    }
    if let Some(s) = &talvez { eprintln!("sessão: jogo adotado {} (tela cheia)", s.game.name); }
    talvez
}

/// Esta janela é de um jogo? A sessão dele, e se é certo (Biblioteca, loja, pasta ou lista de jogos, ROM) ou só
/// parece (um programa 3D em tela cheia).
fn avaliar(hwnd: HWND, pid: u32, onde: &mut Onde, emuladores: &mut Vec<crate::emulador_aberto::Vigia>, eu: &Path) -> Option<(Session, bool)> {
    {
        let p = Process::open(pid)?;
        let exe = p.path()?.to_path_buf();
        // Barato primeiro: a maioria das janelas para aqui.
        if !pode_ser_jogo(&exe, eu) { return None; }
        if !unsafe { game_window(&p, hwnd) } { return None; }
        let tela_cheia = cobre_o_monitor(hwnd);
        let pacote = alvo_do_pacote(&p);
        let Sabe { na_biblioteca: pelo_exe, xbox: titulo_xbox, conhecido } = onde.conhece(&exe);
        // Um emulador é um jogo pela ROM que abriu, e não por estar na lista.
        let conhecido = conhecido.filter(|_| crate::emulador_aberto::sistema(&exe).is_none());
        let na_biblioteca = pacote.as_ref().and_then(|a| onde.jogos.iter().position(|(b, _)| b.eq_ignore_ascii_case(a))).or(pelo_exe);
        // Aplicativo da Loja em tela cheia (um filme, um vídeo) desenha com a placa e não é jogo.
        if exe.to_string_lossy().to_ascii_lowercase().contains("\\windowsapps\\") && na_biblioteca.is_none() && !titulo_xbox { return None; }
        let numa_pasta_de_jogos = na_biblioteca.is_some() || titulo_xbox || conhecido.is_some() || onde.raizes.0.iter().any(|r| owned_path(r, &exe))
            || !onde.raizes.1.is_empty() && crate::jogos_no_disco::em_outro_pc(&exe) && onde.raizes.1.iter().any(|r| owned_path(r, &exe));
        /* UM EMULADOR: o jogo é a ROM dele. Com ela descoberta, vale até em janela, que é como a
         * maioria dos emuladores abre; só com o menu dele na tela, é como qualquer programa. */
        let e_emulador = crate::emulador_aberto::sistema(&exe).is_some();
        if e_emulador {
            use crate::emulador_aberto::{vigiar, Resposta};
            match vigiar(emuladores, pid, &exe).resposta() {
                // Na próxima volta (2 s) a resposta já está aí.
                Resposta::Procurando => return None,
                Resposta::Jogo(j) => {
                    let mut p = p; p.was_game = true;
                    eprintln!("sessão: jogo adotado {} no emulador {}", j.nome, exe.display());
                    return Some((Session { game: Game { target: j.alvo, name: j.nome, emulador: Some(exe), ..Default::default() }, root: None, processes: vec![p],
                        last_alive: Instant::now(), opened: Instant::now(), waiting: Instant::now(), started: true, counted: Instant::now(), nao_guarda: None }, true));
                }
                Resposta::Nenhum => {}
            }
        }
        // Só lê os módulos de quem já passou do resto (é a parte cara).
        let mut c = Candidata { exe: exe.clone(), tela_cheia, numa_pasta_de_jogos, tres_d: true };
        if !e_jogo(&c, eu) { return None; }
        // Sem poder olhar por dentro, vale onde ele mora.
        c.tres_d = usa_3d(pid, numa_pasta_de_jogos).unwrap_or(numa_pasta_de_jogos);
        if !e_jogo(&c, eu) { return None; }
        // Jogo da Steam ou da Epic: pela pasta de instalação, para o tempo e as conquistas irem ao jogo certo.
        let steam = crate::installed::steam_game_do_exe(&exe, owned_path).or_else(|| crate::lojas_pc::jogos().into_iter().find(|g| owned_path(&g.install_dir, &exe)));
        let mut titulo = [0u16; 256];
        let n = unsafe { GetWindowTextW(hwnd, &mut titulo) }.max(0) as usize;
        let titulo = String::from_utf16_lossy(&titulo[..n]).trim().to_string();
        let nome = if let Some(n) = conhecido.filter(|n| !n.is_empty()) { n } else if !titulo.is_empty() { titulo } else { exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() };
        let root = steam.as_ref().map(|g| g.install_dir.clone());
        let game = match steam {
            Some(g) => Game { target: g.target.clone(), name: g.name.clone(), steam_id: g.app_id, ..Default::default() },
            // Pela Biblioteca, o alvo é o dela: o tempo, as conquistas e o "aberto" vão para o cartão certo.
            None => match na_biblioteca.filter(|_| !e_emulador).map(|i| onde.jogos[i].clone()) {
                Some((target, name)) => Game { target, name, rodando: Some(exe), ..Default::default() },
                None => Game { target: exe.to_string_lossy().into_owned(), name: nome, emulador: e_emulador.then(|| exe.clone()), rodando: Some(exe), ..Default::default() },
            },
        };
        let mut p = p; p.was_game = true;
        Some((Session { game, root, processes: vec![p], last_alive: Instant::now(), opened: Instant::now(),
            waiting: Instant::now(), started: true, counted: Instant::now(), nao_guarda: None }, numa_pasta_de_jogos))
    }
}

#[cfg(test)]
mod adocao {
    use super::*;
    fn c(exe: &str, tela_cheia: bool, pasta: bool, tres_d: bool) -> Candidata {
        Candidata { exe: PathBuf::from(exe), tela_cheia, numa_pasta_de_jogos: pasta, tres_d }
    }
    /// Com um jogo de verdade aberto: mostra o que seria adotado.
    #[test]
    #[ignore]
    fn adota_o_que_esta_rodando() {
        let s = adotar(&mut Onde::novo(), &mut Vec::new(), &[]).expect("nenhum jogo adotado");
        println!("ADOTADO: nome='{}' alvo='{}' steam={}", s.game.name, s.game.target, s.game.steam_id);
    }

    #[test]
    fn so_jogo_3d_em_tela_cheia_ou_na_pasta_de_jogos() {
        let eu = Path::new(r"C:\Program Files\Vitrine\vitrine.exe");
        assert!(e_jogo(&c(r"C:\Vitrine\Phantom Blade Zero [06d508e5]\x\platform\steam\PBZ.exe", false, true, true), eu));
        assert!(e_jogo(&c(r"D:\Jogos\Qualquer\game.exe", true, false, true), eu), "tela cheia 3D fora das pastas conhecidas");
        assert!(!e_jogo(&c(r"D:\Jogos\Qualquer\game.exe", false, false, true), eu), "janela comum fora das pastas");
        assert!(!e_jogo(&c(r"C:\Vitrine\Jogo\launcher.exe", true, true, false), eu), "sem API 3D");
        assert!(!e_jogo(&c(r"C:\Program Files\Google\Chrome\Application\chrome.exe", true, false, true), eu), "navegador em tela cheia");
        assert!(!e_jogo(&c(r"C:\Program Files\Vitrine\vitrine_toast.exe", true, false, true), eu), "o próprio Matrix");
        assert!(!e_jogo(&c(r"C:\Windows\System32\dwm.exe", true, false, true), eu));
        assert!(!e_jogo(&c(r"C:\Program Files\WindowsApps\Microsoft.GamingServices_39\GamingServicesUI\gamingservicesui.exe", true, false, true), eu));
        assert!(!e_jogo(&c(r"C:\Jogos\X\vodka-launcher.exe", true, true, true), eu), "o launcher em tela cheia não é o jogo");
    }
}

/// O endereço sem o prefixo que o Windows usa por dentro.
fn endereco_comum(p: &str) -> String {
    let p = p.strip_prefix(r"\\?\").or_else(|| p.strip_prefix(r"\??\")).unwrap_or(p);
    match p.get(..4) { Some(u) if u.eq_ignore_ascii_case(r"UNC\") => format!(r"\\{}", &p[4..]), _ => p.to_string() }
}
/// Onde a unidade mora de verdade, se ela é de rede ou um apelido (`subst`).
fn unidade_de_verdade(letra: &str) -> Option<String> {
    let nome: Vec<u16> = letra.encode_utf16().chain([0]).collect();
    let mut b = [0u16; 1024];
    if unsafe { windows::Win32::Storage::FileSystem::QueryDosDeviceW(windows::core::PCWSTR(nome.as_ptr()), Some(&mut b)) } == 0 { return None; }
    alvo_da_unidade(&String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]), letra)
}
/// `\??\C:\Pasta` é um `subst`; `\Device\LanmanRedirector\;Z:000\servidor\pasta`, uma unidade de rede.
fn alvo_da_unidade(alvo: &str, letra: &str) -> Option<String> {
    if alvo.starts_with(r"\??\") { return Some(endereco_comum(alvo)); }
    let resto = alvo.split_once(&format!(";{letra}"))?.1;
    Some(format!(r"\\{}", resto.split_once('\\')?.1))
}
/// A PASTA POR TRÁS DO ATALHO. O Windows diz de onde um processo saiu pelo lugar de verdade, e a loja diz
/// a pasta como a pessoa a escreveu: com a biblioteca num atalho para outro disco ou outro PC, os dois não
/// batiam, e o Matrix não via o jogo que ele mesmo abriu (medido em 27/12/2026 com uma biblioteca da Steam
/// em rede: Coral Island e Devil May Cry 5 na tela e o Matrix esperando). Só lê o disco daqui: com o outro
/// PC desligado, perguntar pela rede pararia a sessão.
fn pasta_de_verdade(p: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let mut agora = p.to_path_buf();
    let mut mudou = false;
    'de_novo: for _ in 0..8 {
        let partes: Vec<Component> = agora.components().collect();
        let Some(Component::Prefix(raiz)) = partes.first() else { break };
        // Já é um endereço de rede: não há mais nada daqui para seguir.
        let letra = raiz.as_os_str().to_string_lossy().into_owned();
        if letra.len() != 2 || !letra.ends_with(':') { break; }
        if let Some(alvo) = unidade_de_verdade(&letra) {
            let resto: PathBuf = partes.iter().skip(2).collect();
            agora = PathBuf::from(alvo).join(resto);
            mudou = true;
            continue;
        }
        let mut ate = PathBuf::from(format!("{letra}\\"));
        for (i, parte) in partes.iter().enumerate().skip(2) {
            ate.push(parte);
            let Ok(alvo) = std::fs::read_link(&ate) else { continue };
            let alvo = PathBuf::from(endereco_comum(&alvo.to_string_lossy()));
            let alvo = if alvo.is_absolute() { alvo } else { ate.parent().unwrap_or(&ate).join(alvo) };
            agora = partes.iter().skip(i + 1).fold(alvo, |a, c| a.join(c));
            mudou = true;
            continue 'de_novo;
        }
        break;
    }
    mudou.then_some(agora)
}
/// Idem, lembrada por um minuto: a sessão pergunta muitas vezes por segundo.
fn pasta_de_verdade_lembrada(p: &Path) -> Option<PathBuf> {
    type Lembradas = std::collections::HashMap<PathBuf, (Instant, Option<PathBuf>)>;
    static LEMBRADAS: std::sync::Mutex<Option<Lembradas>> = std::sync::Mutex::new(None);
    let mut l = LEMBRADAS.lock().unwrap_or_else(|e| e.into_inner());
    let l = l.get_or_insert_with(Default::default);
    if let Some((quando, r)) = l.get(p) { if quando.elapsed() < Duration::from_secs(60) { return r.clone(); } }
    let r = pasta_de_verdade(p);
    l.insert(p.to_path_buf(), (Instant::now(), r.clone()));
    r
}
/// A janela fechou, foi escondida ou já é outra.
fn sumiu(t: &crate::bridge_model::Target) -> bool {
    unsafe {
        let h = crate::bridge_win::hwnd(t);
        !IsWindowVisible(h).as_bool() || crate::bridge_win::target(h).is_none_or(|a| !t.same_window(&a))
    }
}
fn owned_path(root: &Path, exe: &Path) -> bool {
    // Component-aware comparison excludes C:\Games\Foo2 from C:\Games\Foo.
    let minusculo = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let exe = minusculo(exe);
    if root.parent().is_none() || !(exe.starts_with(minusculo(root)) || pasta_de_verdade_lembrada(root).is_some_and(|r| r.parent().is_some() && exe.starts_with(minusculo(&r)))) { return false; }
    let name = exe.file_name().unwrap_or_default().to_string_lossy();
    !["steam.exe", "steamwebhelper.exe", "vitrine.exe", "explorer.exe", "unins000.exe", "setup.exe", "crashreporter.exe"]
        .contains(&name.as_ref())
}
fn process_times(process: &Process) -> Option<(u64,u64)> {
    unsafe {
        let (mut c,mut e,mut k,mut u) = (FILETIME::default(),FILETIME::default(),FILETIME::default(),FILETIME::default());
        GetProcessTimes(process.handle,&mut c,&mut e,&mut k,&mut u).ok()?;
        let ticks=|t:FILETIME|(t.dwHighDateTime as u64)<<32|t.dwLowDateTime as u64;
        Some((ticks(c),ticks(e)))
    }
}
/// Há quanto tempo o processo existe.
fn idade(process: &Process) -> Option<Duration> {
    let nasceu = process_times(process)?.0;
    let agora = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    let agora = (agora.dwHighDateTime as u64) << 32 | agora.dwLowDateTime as u64;
    Some(Duration::from_nanos(agora.saturating_sub(nasceu).saturating_mul(100)))
}
/// A frente trancada pela dashboard (ver `foco_trava`) também barra o jogo que a pessoa abre por fora, e
/// ele nascia atrás dela. Só o recém-nascido: com o jogo já aberto há tempo, a dashboard por cima dele é
/// a pessoa no menu, e nada na tela se mexe. A folga cobre um jogo que demora a mostrar a janela.
fn acabou_de_abrir(idade: Duration) -> bool { idade < Duration::from_secs(45) }
fn discover_children(parents: &[Process]) -> Vec<Process> {
    let mut found=Vec::new(); if parents.is_empty() { return found; }
    unsafe {
        let Ok(snapshot)=CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS,0) else { return found; };
        let mut e=PROCESSENTRY32W { dwSize:std::mem::size_of::<PROCESSENTRY32W>() as u32,..Default::default() };
        let mut more=Process32FirstW(snapshot,&mut e).is_ok();
        while more {
            if !parents.iter().any(|p|p.pid==e.th32ProcessID) {
                if let Some(parent)=parents.iter().find(|p|p.pid==e.th32ParentProcessID) {
                    if let Some(child)=Process::open(e.th32ProcessID) {
                        if let (Some((start,end)),Some((birth,_)),Some(parent_path),Some(child_path))=(process_times(parent),process_times(&child),parent.path(),child.path()) {
                            if birth>=start && (end==0 || birth<=end) && parent_path.parent().is_some_and(|root|owned_path(root,&child_path)) {
                                found.push(child);
                            }
                        }
                    }
                }
            }
            more=Process32NextW(snapshot,&mut e).is_ok();
        }
        let _=CloseHandle(snapshot);
    }
    found
}
/// Qual dos executáveis abertos é o jogo, antes de haver janela para dizer: o maior, fora os que
/// só acompanham (nome em minúsculas, tamanho).
fn o_do_jogo(abertos:&[(String,u64)])->Option<usize>{
    const FORA:[&str;13]=["launcher","crash","errorreport","unins","setup","install","redist","updater","helper","cefsub","webview","subprocess","config"];
    (0..abertos.len()).filter(|&i|abertos[i].1>0&&!FORA.iter().any(|f|abertos[i].0.contains(f))).max_by_key(|&i|abertos[i].1)
}
/// `com_janela`: só os que já têm uma à vista.
fn discover(root: &Path, com_janela: bool) -> Vec<Process> {
    let mut result = Vec::new();
    // Only window-owning processes can be the game. This also excludes crash
    // handlers that remain alive after the game exits.
    unsafe extern "system" fn window_pid(hwnd: HWND, data: LPARAM) -> BOOL {
        if IsWindowVisible(hwnd).as_bool() && GetWindowLongW(hwnd,GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0 {
            let pids = &mut *(data.0 as *mut std::collections::HashSet<u32>);
            pids.insert(crate::bridge_win::dono(hwnd));
        }
        BOOL(1)
    }
    let mut windows = std::collections::HashSet::<u32>::new();
    if com_janela { unsafe { crate::bridge_win::cada_janela(window_pid,LPARAM(&mut windows as *mut _ as isize)); } }
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return result; };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut next = Process32FirstW(snapshot, &mut entry).is_ok();
        while next {
            if entry.th32ProcessID != GetCurrentProcessId() && (!com_janela || windows.contains(&entry.th32ProcessID)) {
                if let Some(p) = Process::open(entry.th32ProcessID) {
                    if p.path().is_some_and(|path| owned_path(root, &path)) { result.push(p); }
                }
            }
            next = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    result
}
fn launcher_profile(p:&Process)->Option<&'static crate::bridge_model::Profile> {
    p.path().and_then(|path|crate::bridge_model::classify(crate::bridge_model::installed_profiles(),&path.to_string_lossy()))
}
/// A JANELA DE APOIO DO DIRECT3D 9. Em tela cheia exclusiva o Windows cria no processo do jogo
/// uma `D3DProxyWindow`, visível e do tamanho da tela: tomada pela janela do jogo, trazê-la
/// para a frente tirava o jogo da tela cheia, e ele se minimizava.
pub fn janela_auxiliar(classe:&str)->bool{classe=="D3DProxyWindow"}
/// Janela do processo do jogo que não é o jogo. O CONSOLE DE UM MOD (o Juiced do Saints Row 2) entra
/// aqui: outra janela tomava a frente, e quem voltava, esticado na tela toda, era o console. Na troca
/// de aplicativos os consoles continuam: por isso a regra não está em `janela_auxiliar`.
fn nao_e_o_jogo(classe:&str)->bool{janela_auxiliar(classe)||classe=="ConsoleWindowClass"}
unsafe fn game_window(p:&Process,hwnd:HWND)->bool {
    let mut class=[0u16;256];let n=GetClassNameW(hwnd,&mut class).max(0) as usize;
    if n==0{return false;}
    let class=String::from_utf16_lossy(&class[..n]);
    if nao_e_o_jogo(&class){return false;}
    // Mesma classe para launcher e jogo (Shadow of the Tomb Raider): o título decide.
    let mut title=[0u16;256];let t=GetWindowTextW(hwnd,&mut title).max(0) as usize;
    let title=String::from_utf16_lossy(&title[..t]);
    let profile=launcher_profile(p);
    // Com perfil, o perfil decide. Sem perfil, a forma da janela decide: um
    // launcher de qualquer jogo (WinForms, MFC, diálogo…) não é a tela do jogo.
    class!="#32770" && profile.is_none_or(|profile|!profile.matches_class(&class)||profile.is_game_title(&title))
        && (profile.is_some() || !p.path().is_some_and(|exe|crate::launcher_detect::looks_like_launcher(hwnd,&exe.to_string_lossy())))
}
fn is_game_process(p:&Process)->bool {
    if !p.alive()||p.path().is_none(){return false;}
    if launcher_profile(p).is_some_and(|profile|profile.window_classes.is_empty()){return false;}
    // SOTTR changes from an owner-drawn launcher to the game in the same PID.
    // Classify its visible windows; neither executable name nor process birth
    // can identify this transition. This runs in the session worker, not DX12.
    struct Visit<'a>{process:&'a Process,found:bool}
    unsafe extern "system" fn visit(hwnd:HWND,data:LPARAM)->BOOL {
        let v=&mut *(data.0 as *mut Visit);let pid=crate::bridge_win::dono(hwnd);
        if pid==v.process.pid&&IsWindowVisible(hwnd).as_bool()&&GetWindowLongW(hwnd,GWL_EXSTYLE) as u32&WS_EX_TOOLWINDOW.0==0&&game_window(v.process,hwnd){v.found=true;return BOOL(0);}
        BOOL(1)
    }
    let mut v=Visit{process:p,found:false};unsafe{crate::bridge_win::cada_janela(visit,LPARAM(&mut v as *mut _ as isize));}v.found
}
fn visit_windows(processes: &[Process], resume: bool,ticket:u64) {
    struct Visit<'a> { processes: &'a [Process], resume: bool, game_only:bool,ticket:u64 }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        let data = &*(data.0 as *const Visit);
        let pid = crate::bridge_win::dono(hwnd);
        if data.processes.iter().any(|p| p.pid == pid && p.alive() && (!data.game_only||game_window(p,hwnd))) && IsWindowVisible(hwnd).as_bool() {
            if data.resume { foreground_at(hwnd,data.ticket); return BOOL(0); }
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        BOOL(1)
    }
    let visit_data = Visit { processes, resume, ticket,game_only:resume&&processes.iter().any(is_game_process) };
    unsafe { crate::bridge_win::cada_janela(visit,LPARAM(&visit_data as *const _ as isize)); }
}
pub unsafe fn foreground(hwnd: HWND) {foreground_at(hwnd,next_focus());}
pub unsafe fn foreground_at(hwnd:HWND,ticket:u64) {
    if !current_focus(ticket){return;}
    let local=GetWindowThreadProcessId(hwnd,None)==GetCurrentThreadId();
    // Tela cheia exclusiva sem foco: não é "minimizada" para o Windows, mas o
    // retângulo vira um ponto fora da tela (32767,0,32767,0). Restaurar também.
    let mut rect=RECT::default();let _=GetWindowRect(hwnd,&mut rect);
    let collapsed=rect.right<=rect.left||rect.bottom<=rect.top;
    if IsIconic(hwnd).as_bool()||!IsWindowVisible(hwnd).as_bool()||collapsed{
        if local {let _=ShowWindow(hwnd,SW_RESTORE);}
        else {let _=ShowWindowAsync(hwnd,SW_RESTORE);}
    }
    if !current_focus(ticket){return;}
    // O jogo da Loja que saiu da frente para o menu.
    if !local&&crate::bridge_win::devolver_da_loja(hwnd){return;}
    let _=SetForegroundWindow(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn so_o_recem_aberto_por_fora_vem_para_a_frente() {
        let eu = Process::open(std::process::id()).unwrap();
        let a = idade(&eu).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        let b = idade(&eu).unwrap();
        assert!(b > a && b - a < Duration::from_secs(5) && b < Duration::from_secs(3600), "{a:?} {b:?}");
        assert!(acabou_de_abrir(Duration::from_secs(3)) && !acabou_de_abrir(Duration::from_secs(120)));
    }
    /// A TROCA DE VERDADE, pela sessão inteira: abre um jogo de mentira, abre outro (o primeiro vai
    /// para o SSD), volta para o primeiro (o segundo vai) e fecha um guardado. Usa a placa integrada:
    /// `JOGUINHO=<joguinho.exe> RETOMAR=<pasta das peças> cargo test o_quick_resume_troca -- --ignored`.
    #[test]
    #[ignore]
    fn o_quick_resume_troca_de_jogo_e_volta() {
        let casa = std::env::temp_dir().join(format!("matrix-quick-resume-{}", std::process::id()));
        let (jogos, pecas) = (casa.join("jogos"), std::env::current_exe().unwrap().parent().unwrap().join("media/retomar"));
        std::fs::create_dir_all(&jogos).unwrap();
        std::fs::create_dir_all(&pecas).unwrap();
        for f in ["matrix_retomar.dll", "matrix_retomar_host.exe"] { std::fs::copy(Path::new(&std::env::var("RETOMAR").unwrap()).join(f), pecas.join(f)).unwrap(); }
        // O histórico e os guardados de mentira ficam longe dos da pessoa.
        for (k, v) in [("LOCALAPPDATA", casa.as_os_str()), ("JOGUINHO_DIARIO", jogos.as_os_str()), ("MATRIX_RETOMAR_TESTE", "1".as_ref())] { unsafe { std::env::set_var(k, v); } }
        crate::tela_cheia::ligar(false);
        let jogo = |nome: &str| {
            let pasta = jogos.join(nome);
            std::fs::create_dir_all(&pasta).unwrap();
            let exe = pasta.join(format!("{nome}.exe"));
            std::fs::copy(std::env::var("JOGUINHO").unwrap(), &exe).unwrap();
            Game { name: nome.into(), target: exe.to_string_lossy().into_owned(), ..Default::default() }
        };
        let (a, b, c) = (jogo("alfa"), jogo("beta"), jogo("gama"));
        let s = Service::start();
        let ate = |oque: &str, quer: &dyn Fn(&Event) -> bool| {
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(120) {
                match s.poll() {
                    Some(e) => {
                        if !matches!(e, Event::History(_) | Event::Preparing(..) | Event::Metrics(_)) { eprintln!("  {:.1} s {e:?}", t.elapsed().as_secs_f32()); }
                        assert!(!matches!(e, Event::Error(_) | Event::TimedOut(_)), "{oque}: {e:?}");
                        if quer(&e) { return; }
                    }
                    None => std::thread::sleep(Duration::from_millis(10)),
                }
            }
            panic!("{oque}: não veio");
        };
        // As contas do jogo, feitas por ele a cada poucos quadros: a RAM e a memória da placa inteiras.
        let certo = |g: &Game| {
            let ver = || std::fs::read_to_string(jogos.join(&g.name).with_extension("txt")).unwrap();
            let (t, antes) = (Instant::now(), ver().lines().count());
            while ver().lines().count() < antes + 2 { assert!(t.elapsed() < Duration::from_secs(40), "{} parado:\n{}", g.name, ver()); std::thread::sleep(Duration::from_millis(50)); }
            assert!(!ver().contains("RUIM") && !ver().contains("QUEDA"), "{}", ver());
        };
        let abriu = |g: &Game| { let n = g.name.clone(); move |e: &Event| matches!(e, Event::Started(j) if j.name == n) };
        let foi = |g: &Game| { let n = g.name.clone(); move |e: &Event| matches!(e, Event::Guardado(j) if j.name == n) };
        s.send(Command::Launch(a.clone()));
        ate("abrir alfa", &abriu(&a));
        std::thread::sleep(Duration::from_secs(8));
        certo(&a);
        s.send(Command::Launch(b.clone()));
        ate("guardar alfa", &foi(&a));
        assert!(crate::retomar::guardado(&a.target));
        ate("abrir beta", &abriu(&b));
        std::thread::sleep(Duration::from_secs(8));
        certo(&b);
        for _ in 0..2 {
            for (vai, volta) in [(&b, &a), (&a, &b)] {
                s.send(Command::Launch(volta.clone()));
                ate("guardar o da frente", &foi(vai));
                ate("voltar", &abriu(volta));
                assert!(crate::retomar::guardado(&vai.target) && !crate::retomar::guardado(&volta.target));
                certo(volta);
            }
        }
        // TRÊS: o terceiro entra, e cada um volta inteiro, estivesse ele pausado ou no SSD.
        s.send(Command::Launch(c.clone()));
        ate("guardar beta para o terceiro", &foi(&b));
        ate("abrir gama", &abriu(&c));
        std::thread::sleep(Duration::from_secs(8));
        certo(&c);
        assert_eq!(crate::retomar::quantos(), 2);
        let mut na_frente = &c;
        for volta in [&a, &b, &c, &b, &a, &b] {
            let t = Instant::now();
            s.send(Command::Launch(volta.clone()));
            ate("guardar o da frente", &foi(na_frente));
            ate("voltar", &abriu(volta));
            eprintln!("TROCA {} -> {}: {:.2} s", na_frente.name, volta.name, t.elapsed().as_secs_f64());
            assert!(crate::retomar::quantos() == 2 && !crate::retomar::guardado(&volta.target));
            certo(volta);
            na_frente = volta;
        }
        // INTEIROS NO SSD: com outro na frente, os que só pausaram vão sozinhos, e o da frente segue andando certo.
        if std::env::var_os("MATRIX_RETOMAR_LEVE").is_none() {
            let quadros = |g: &Game| std::fs::read_to_string(jogos.join(&g.name).with_extension("txt")).unwrap().lines().rev().find_map(|l| l.strip_prefix("quadro=")?.split(' ').next()?.parse::<u64>().ok()).unwrap();
            let (t, q) = (Instant::now(), quadros(na_frente));
            while crate::retomar::lista().iter().any(|g| g.quente) { assert!(t.elapsed() < Duration::from_secs(90), "não foram para o SSD"); std::thread::sleep(Duration::from_millis(50)); }
            let durou = t.elapsed().as_secs_f64();
            let q2 = quadros(na_frente);
            std::thread::sleep(Duration::from_secs(8));
            eprintln!("INTEIROS NO SSD em {durou:.1} s; o da frente fez {:.0} quadros/s nisso e {:.0} depois", (q2 - q) as f64 / durou.max(0.05), (quadros(na_frente) - q2) as f64 / 8.0);
            certo(na_frente);
            for volta in [&c, &a, &b] {
                let (t, vai) = (Instant::now(), na_frente);
                s.send(Command::Launch(volta.clone()));
                ate("guardar o da frente", &foi(na_frente));
                ate("voltar do SSD", &abriu(volta));
                eprintln!("TROCA DO SSD {} -> {}: {:.2} s", na_frente.name, volta.name, t.elapsed().as_secs_f64());
                na_frente = volta;
                let (t2, q) = (Instant::now(), quadros(volta));
                while crate::retomar::lista().iter().any(|g| g.quente) { assert!(t.elapsed() < Duration::from_secs(120), "não foram para o SSD"); std::thread::sleep(Duration::from_millis(50)); }
                let (durou, q2) = (t2.elapsed().as_secs_f64(), quadros(volta));
                std::thread::sleep(Duration::from_secs(5));
                eprintln!("  {} foi atrás em {durou:.1} s; o da frente fez {:.0} quadros/s nisso e {:.0} depois", vai.name, (q2 - q) as f64 / durou, (quadros(volta) - q2) as f64 / 5.0);
                certo(volta);
            }
        }
        s.send(Command::Descartar(c.target.clone()));
        ate("fechar gama", &|e| matches!(e, Event::Guardados));
        // Pelo menu: guarda o que está aberto, e a sessão fica vazia.
        s.send(Command::Guardar);
        ate("guardar pelo menu", &foi(&b));
        assert_eq!(crate::retomar::quantos(), 2);
        s.send(Command::Descartar(b.target.clone()));
        ate("fechar o guardado", &|e| matches!(e, Event::Guardados));
        assert_eq!(crate::retomar::lista().iter().map(|g| g.jogo.name.as_str()).collect::<Vec<_>>(), ["alfa"]);
        // Um guardado que o Windows encerrou sai da lista sozinho.
        crate::retomar::lista()[0].jogo.processes.iter().for_each(|p| { let _ = std::process::Command::new("taskkill").args(["/F", "/PID", &p.pid.to_string()]).output(); });
        ate("perceber o fim dele", &|e| matches!(e, Event::Guardados));
        assert_eq!(crate::retomar::quantos(), 0);
        drop(s);
        std::thread::sleep(Duration::from_millis(500));
        let _ = std::fs::remove_dir_all(casa);
    }

    /// ABERTO POR FORA, pela sessão inteira, com janelas de verdade e jogos de mentira. Só numa área de
    /// trabalho separada: `JOGO=<J.exe> python -I scripts/area-separada.py saida.txt <este teste> --ignored
    /// --exact game_session::tests::o_que_se_abre_por_fora_vira_a_sessao --nocapture`.
    #[test]
    #[ignore]
    fn o_que_se_abre_por_fora_vira_a_sessao() {
        assert!(std::env::var_os("MATRIX_AREA_SEPARADA").is_some(), "abre janelas: só na área separada");
        let casa = std::env::temp_dir().join(format!("matrix-por-fora-{}", std::process::id()));
        unsafe { std::env::set_var("LOCALAPPDATA", &casa); }
        crate::tela_cheia::ligar(false);
        let por = |caminho: &str| {
            let exe = casa.join("coisas").join(caminho.replace('/', "\\"));
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::copy(std::env::var("JOGO").unwrap(), &exe).unwrap();
            exe
        };
        struct Aberto(std::process::Child, PathBuf);
        impl Drop for Aberto { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }
        let abrir = |exe: &Path, modo: &str| Aberto(std::process::Command::new(exe).args(modo.split(' ')).spawn().unwrap(), exe.to_path_buf());
        let frente = |a: &Aberto| {
            unsafe extern "system" fn ver(h: HWND, l: LPARAM) -> BOOL {
                let v = &mut *(l.0 as *mut (u32, isize));
                if IsWindowVisible(h).as_bool() && crate::bridge_win::dono(h) == v.0 { v.1 = h.0 as isize; return BOOL(0); }
                BOOL(1)
            }
            let (mut v, t) = ((a.0.id(), 0isize), Instant::now());
            while v.1 == 0 {
                assert!(t.elapsed() < Duration::from_secs(10), "sem janela");
                unsafe { let _ = EnumWindows(Some(ver), LPARAM(&mut v as *mut _ as isize)); }
                std::thread::sleep(Duration::from_millis(20));
            }
            FRENTE_DO_TESTE.store(v.1, std::sync::atomic::Ordering::SeqCst);
        };
        let (alfa, beta) = (por("Alfa/alfa.exe"), por("Beta/Beta/Binaries/Win64/Beta-Win64-Shipping.exe"));
        std::fs::create_dir_all(casa.join("coisas/Beta/Engine")).unwrap();
        let alvo_beta = casa.join(r"coisas\Beta\Beta.exe").to_string_lossy().into_owned();
        let alvo = |e: &Path| e.to_string_lossy().into_owned();
        let (prot, velho) = (por("Protegido/protegido.exe"), por("Velho/velho.exe"));
        let s = Service::start();
        let pega = |quanto: u64, quer: &dyn Fn(&Event) -> bool| -> Option<f32> {
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(quanto) {
                match s.poll() {
                    Some(e) => {
                        if !matches!(e, Event::History(_)) { eprintln!("  {:.1} s {e:?}", t.elapsed().as_secs_f32()); }
                        assert!(!matches!(e, Event::Error(_) | Event::Started(_)), "{e:?}");
                        if quer(&e) { return Some(t.elapsed().as_secs_f32()); }
                    }
                    None => std::thread::sleep(Duration::from_millis(10)),
                }
            }
            None
        };
        let veio = |oque: &str, alvo: &str| {
            let t = pega(20, &|e| matches!(e, Event::Adopted(g) if g.target.eq_ignore_ascii_case(alvo))).unwrap_or_else(|| panic!("{oque}: não veio"));
            eprintln!("{oque}: {t:.1} s");
        };
        let acabou = |oque: &str| { pega(10, &|e| matches!(e, Event::Ended)).unwrap_or_else(|| panic!("{oque}: não acabou")); };
        s.send(Command::Biblioteca([(alvo(&alfa), "Alfa"), (alvo_beta.clone(), "Beta"), (alvo(&prot), "Protegido"), (alvo(&velho), "Velho")].map(|(a, n)| (a, n.to_string())).to_vec()));

        // Janela comum, sem ser da Biblioteca nem de pasta de jogos: não é jogo.
        let solto = abrir(&por("Outro/programa.exe"), "janela");
        assert!(pega(6, &|e| matches!(e, Event::Adopted(_))).is_none(), "adotou um programa qualquer");
        drop(solto);
        // Em janela e fora de tudo, mas da lista de jogos conhecidos: com o nome de verdade.
        std::fs::write(casa.join("Vitrine/exes-conhecidos.txt"), "lista/famoso.exe\tJogo Famoso\n").unwrap();
        let famoso = por("Lista/famoso.exe");
        let f = abrir(&famoso, "janela");
        let t = pega(20, &|e| matches!(e, Event::Adopted(g) if g.target == alvo(&famoso) && g.name == "Jogo Famoso")).expect("o da lista não veio");
        eprintln!("da lista: {t:.1} s");
        drop(f);
        acabou("o da lista");
        // Fora da Biblioteca, em tela cheia: a janela de apoio do Windows vem na frente da do jogo.
        let cheio = por("Avulso/avulso.exe");
        let c = abrir(&cheio, "cheia");
        veio("em tela cheia, fora da Biblioteca", &alvo(&cheio));
        drop(c);
        acabou("o avulso");

        // Em janela, e da Biblioteca.
        let a = abrir(&alfa, "janela");
        veio("em janela", &alvo(&alfa));
        // Um segundo jogo, cujo executável não é o que a Biblioteca abre.
        let b = abrir(&beta, "janela");
        frente(&b);
        veio("o segundo jogo", &alvo_beta);
        assert!(atras(&alvo(&alfa)) && !atras(&alvo_beta));
        // Um programa 3D em tela cheia não toma a sessão de um jogo.
        let filme = abrir(&por("Filme/filme.exe"), "cheia");
        frente(&filme);
        assert!(pega(6, &|e| matches!(e, Event::Adopted(_))).is_none(), "um programa em tela cheia tomou a sessão");
        drop(filme);
        // Volta ao primeiro, sem contar outra partida.
        frente(&a);
        veio("de volta ao primeiro", &alvo(&alfa));
        // O de trás fecha: a tela é avisada, e a sessão segue.
        drop(b);
        pega(10, &|e| matches!(e, Event::FechouAtras(t) if *t == alvo_beta)).expect("o de trás fechou calado");
        assert!(!atras(&alvo_beta));
        // Volta o segundo, fecha o da sessão: o que sobrou aberto vira a sessão.
        let b = abrir(&beta, "janela");
        frente(&b);
        veio("o segundo de novo", &alvo_beta);
        drop(b);
        acabou("o segundo");
        let t = pega(30, &|e| matches!(e, Event::Adopted(g) if g.target == alvo(&alfa))).expect("o que sobrou não voltou");
        eprintln!("o que sobrou: {t:.1} s");
        // Pelo Jogar, com ele já aberto atrás: não abre outro.
        let b = abrir(&beta, "janela");
        frente(&b);
        veio("o segundo, na frente", &alvo_beta);
        s.send(Command::Launch(Game { target: alvo(&alfa), name: "Alfa".into(), ..Default::default() }));
        let t = Instant::now();
        loop {
            assert!(t.elapsed() < Duration::from_secs(10), "o Jogar não trouxe o que estava aberto");
            match s.poll() { Some(Event::Started(g)) if g.target == alvo(&alfa) => break, Some(Event::Error(e)) => panic!("{e}"), Some(_) => {}, None => std::thread::sleep(Duration::from_millis(10)) }
        }
        assert!(atras(&alvo_beta));
        drop(b);
        pega(10, &|e| matches!(e, Event::FechouAtras(_))).expect("beta");
        drop(a);
        acabou("o primeiro");
        // O Windows não deixa olhar por dentro dele, como com um anti-cheat; e um de DirectDraw. O
        // privilégio de depuração, de quem testa como administrador, passaria por cima da tranca.
        unsafe {
            use windows::Win32::Security::{AdjustTokenPrivileges, TOKEN_ADJUST_PRIVILEGES};
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut token).unwrap();
            AdjustTokenPrivileges(token, true, None, 0, None, None).unwrap();
            let _ = CloseHandle(token);
        }
        let p = abrir(&prot, "janela trancado");
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(usa_3d(p.0.id(), true), None, "o teste precisa de um processo trancado");
        veio("protegido", &alvo(&prot));
        drop(p);
        acabou("o protegido");
        let v = abrir(&velho, "janela antigo");
        veio("antigo", &alvo(&velho));
        drop(v);
        acabou("o antigo");
        let d: serde_json::Value = serde_json::from_slice(&std::fs::read(casa.join("Vitrine/session.json")).unwrap()).unwrap();
        eprintln!("{}", serde_json::to_string_pretty(&d["history"]).unwrap());
        assert_eq!(d["history"][alvo(&alfa)]["sessions"], 1, "voltar ao jogo não é outra partida");
        drop(s);
        std::thread::sleep(Duration::from_millis(500));
        let _ = std::fs::remove_dir_all(casa);
    }

    #[test]
    fn a_biblioteca_diz_de_quem_e_o_executavel() {
        let mut o = Onde { raizes: Default::default(), jogos: Vec::new(), recebida: false, vistos: Default::default(), conferidos: Default::default(), janelas: Default::default() };
        let exe = Path::new(r"D:\Coisas\Jogo\jogo.exe");
        assert_eq!(o.conhece(exe).na_biblioteca, None);
        o.receber(vec![("steam://rungameid/1".into(), "Outro".into()), (r"d:\coisas\jogo\JOGO.exe".into(), "Jogo".into()),
            (format!("{}{}", crate::xbox_loja::PREFIXO, r"D:\X\.vitrine-jogar\x.exe"), "X".into())]);
        assert_eq!(o.conhece(exe).na_biblioteca, Some(1), "a resposta de antes da Biblioteca não vale mais");
        assert_eq!(o.conhece(Path::new(r"D:\X\.vitrine-jogar\x.exe")).na_biblioteca, Some(2));
        assert_eq!(o.conhece(Path::new(r"D:\Coisas\Outro\outro.exe")).na_biblioteca, None);
    }
    #[test]
    fn a_loja_tem_o_prazo_da_loja() {
        let prazo = |alvo: &str, steam_id| launch_deadline(&Game { target: alvo.into(), steam_id, ..Default::default() }).as_secs();
        assert_eq!((prazo("steam://rungameid/1", 1), prazo("shell:appsFolder\\Estudio.Jogo_1!App", 0), prazo("C:\\Jogos\\a.exe", 0)), (90, 90, 15));
    }
    #[test]
    fn antes_da_janela_o_jogo_e_o_maior_que_nao_e_auxiliar() {
        let l=|v:&[(&str,u64)]|o_do_jogo(&v.iter().map(|(n,t)|(n.to_string(),*t)).collect::<Vec<_>>());
        // Unreal: o da raiz chama o de verdade.
        assert_eq!(l(&[("jogo.exe",300_000)]),Some(0));
        assert_eq!(l(&[("jogo.exe",300_000),("jogo-win64-shipping.exe",90_000_000),("crashreportclient.exe",120_000_000)]),Some(1));
        // Unity: o jogo é pequeno perto do launcher.
        assert_eq!(l(&[("launcher.exe",150_000_000),("jogo.exe",650_000),("unitycrashhandler64.exe",1_100_000)]),Some(1));
        assert_eq!(l(&[("gamelauncher.exe",9),("ilegivel.exe",0)]),None);
        assert_eq!(l(&[]),None);
    }
    #[test]
    fn a_janela_de_apoio_do_direct3d9_nao_e_o_jogo() {
        assert!(janela_auxiliar("D3DProxyWindow"));
        assert!(nao_e_o_jogo("D3DProxyWindow") && nao_e_o_jogo("ConsoleWindowClass") && !nao_e_o_jogo("SR2"));
        assert!(!janela_auxiliar("ConsoleWindowClass"), "a troca de aplicativos mostra os consoles");
        assert!(!janela_auxiliar("UnrealWindow") && !janela_auxiliar("LaunchUnrealUWindowsClient"));
    }
    /// Com o Batman: Arkham Asylum GOTY instalado pela Steam: o BmLauncher
    /// aberto é launcher (a sessão não começa) e a janela dele é encontrada.
    /// `cargo test -- --ignored launcher_do_batman`.
    #[test]
    #[ignore]
    fn launcher_do_batman_nao_conta_como_jogo() {
        let dir = PathBuf::from(r"C:\Program Files (x86)\Steam\steamapps\common\Batman Arkham Asylum GOTY\Binaries");
        let mut child = std::process::Command::new(dir.join("BmLauncher.exe")).current_dir(&dir).spawn().expect("BmLauncher");
        let process = Process::open(child.id()).expect("abrir o processo");
        let session = Session { game: Game { name: "Batman".into(), steam_id: 35140, ..Default::default() }, root: Some(dir.parent().unwrap().to_path_buf()),
            processes: vec![process], last_alive: Instant::now(), opened: Instant::now(), waiting: Instant::now(), started: false, counted: Instant::now(), nao_guarda: None };
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut found = None;
        while found.is_none() && Instant::now() < deadline { found = session.launcher(); std::thread::sleep(Duration::from_millis(200)); }
        let playing = session.playing();
        let window = session.window();
        // Sem perfil nenhum: só a forma da janela tem de bastar.
        let generic = found.as_ref().map(|t| unsafe { crate::launcher_detect::looks_like_launcher(crate::bridge_win::hwnd(t), &t.exe) });
        let _ = child.kill();
        assert_eq!(generic, Some(true), "o detector genérico tem de reconhecer o launcher sem o perfil");
        let target = found.expect("a janela do launcher não foi encontrada");
        eprintln!("launcher: {:?} classe={}", target.title, target.class);
        assert!(!playing, "o BmLauncher não pode contar como o jogo");
        assert!(window.is_none(), "nenhuma janela do launcher é janela de jogo");
    }
    #[test]
    fn process_exit_wakes_actor_without_polling_or_touching_foreground(){
        use std::os::windows::process::CommandExt;
        let mut timings=Vec::new();
        for _ in 0..8 {
            let mut child=std::process::Command::new("C:\\Windows\\System32\\ping.exe")
                .args(["-n","60","127.0.0.1"]).creation_flags(0x08000000)
                .stdout(std::process::Stdio::null()).spawn().unwrap();
            let process=Process::open(child.id()).unwrap();
            let (tx,rx)=mpsc::channel();
            let watch=crate::process_exit::Watch::new(process.handle,tx).unwrap();
            let at=Instant::now();child.kill().unwrap();
            assert!(matches!(rx.recv_timeout(Duration::from_secs(2)).unwrap().1,Command::ProcessExited));
            timings.push(at.elapsed().as_secs_f64()*1000.);child.wait().unwrap();drop(watch);
            assert!(rx.try_recv().is_err());
        }
        timings.sort_by(f64::total_cmp);
        eprintln!("process_exit_notification_ms median={:.3} max={:.3}",timings[4],timings[7]);
    }
    #[test]
    fn game_directory_is_component_aware_and_excludes_launchers() {
        let root = Path::new("C:\\Games\\Foo");
        assert!(owned_path(root, Path::new("c:\\games\\foo\\bin\\game.exe")));
        assert!(!owned_path(root, Path::new("C:\\Games\\Foo2\\game.exe")));
        assert!(!owned_path(root, Path::new("C:\\Games\\Foo\\steam.exe")));
        assert!(!owned_path(Path::new("C:\\"), Path::new("C:\\game.exe")));
    }
    #[test]
    fn a_unidade_de_rede_e_o_apelido_dizem_onde_moram() {
        assert_eq!(alvo_da_unidade(r"\Device\LanmanRedirector\;Z:0000000000012345\servidor\jogos", "Z:").as_deref(), Some(r"\\servidor\jogos"));
        assert_eq!(alvo_da_unidade(r"\??\D:\Jogos", "S:").as_deref(), Some(r"D:\Jogos"));
        assert_eq!(alvo_da_unidade(r"\??\UNC\servidor\jogos", "S:").as_deref(), Some(r"\\servidor\jogos"));
        assert_eq!(alvo_da_unidade(r"\Device\HarddiskVolume3", "C:"), None);
    }
    /// Os atalhos deste PC: `PASTAS=<pasta;pasta> cargo test diz_a_pasta_de_verdade -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn diz_a_pasta_de_verdade() {
        for p in std::env::var("PASTAS").unwrap().split(';') {
            let t = Instant::now();
            println!("{p} -> {:?} ({} us)", pasta_de_verdade(Path::new(p)), t.elapsed().as_micros());
        }
    }
    /// Uma biblioteca atrás de uma junção: o processo diz a pasta de verdade, e o jogo é reconhecido.
    #[test]
    fn o_jogo_atras_de_um_atalho_e_da_pasta_dele() {
        use std::os::windows::process::CommandExt;
        let casa = std::env::temp_dir().join(format!("matrix-atalho-{}", std::process::id()));
        let jogo = casa.join("real").join("Jogo");
        std::fs::create_dir_all(&jogo).unwrap();
        std::fs::copy("C:\\Windows\\System32\\cmd.exe", jogo.join("jogo.exe")).unwrap();
        let atalho = casa.join("atalho");
        let feito = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(&atalho).arg(casa.join("real")).creation_flags(0x08000000).output().unwrap();
        assert!(feito.status.success());
        let raiz = atalho.join("Jogo");
        let mut p = std::process::Command::new(raiz.join("jogo.exe")).args(["/k"]).stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null()).creation_flags(0x08000000).spawn().unwrap();
        let dito = Process::open(p.id()).unwrap().path().unwrap().to_path_buf();
        let (nosso, outro) = (owned_path(&raiz, &dito), owned_path(&atalho.join("Outro"), &dito));
        let _ = p.kill(); let _ = p.wait();
        let _ = std::fs::remove_dir(&atalho);
        let _ = std::fs::remove_dir_all(&casa);
        assert!(!dito.starts_with(&raiz), "o Windows devia dizer a pasta de verdade: {}", dito.display());
        assert!(nosso, "{}", dito.display());
        assert!(!outro);
    }
    #[test]
    fn quem_acabou_de_mostrar_a_janela_e_novo() {
        let (t, s) = (Instant::now(), Duration::from_secs);
        let mut j = JanelasNovas::default();
        // Na primeira olhada não se sabe desde quando ela está aí.
        j.olhar([1].into_iter(), t);
        assert!(!j.nova(1, t));
        j.olhar([1, 2].into_iter(), t + s(2));
        assert!(!j.nova(1, t + s(2)) && j.nova(2, t + s(2)) && j.nova(2, t + s(10)) && !j.nova(2, t + s(20)));
        // Uma pausa grande: o que apareceu no meio dela não conta.
        j.olhar([1, 2, 3].into_iter(), t + s(60));
        assert!(!j.nova(3, t + s(60)));
    }
    #[test]
    fn closing_one_tracked_process_does_not_kill_another() {
        use std::os::windows::process::CommandExt;
        let spawn = || std::process::Command::new("C:\\Windows\\System32\\ping.exe")
            .args(["-n","60","127.0.0.1"]).creation_flags(0x08000000)
            .stdout(std::process::Stdio::null()).spawn().unwrap();
        let mut first = spawn(); let mut second = spawn();
        let process = Process::open(first.id()).unwrap();
        let result = process.terminate();
        let unrelated_alive = second.try_wait().unwrap().is_none();
        let _ = first.kill(); let _ = first.wait(); let _ = second.kill(); let _ = second.wait();
        assert!(result.is_ok(), "{result:?}");
        assert!(!process.alive()); assert!(unrelated_alive);
        assert!(process.terminate().is_ok());
    }

}

#[derive(Clone,Debug,Default)]pub struct Metrics{pub cpu:String,pub memory:String,pub processes:String,
    /// Os processos do jogo, para o EasyFPS achar o FPS certo.
    pub pids:Vec<u32>}
#[derive(Default)]struct Meter{last:Option<Instant>,times:std::collections::HashMap<(u32,u64),u64>}
impl Meter{
    fn sample(&mut self,session:Option<&Session>)->Metrics{
        use windows::Win32::System::ProcessStatus::*;
        let mut ticks=0u64;let mut bytes=0usize;let mut count=0;
        let now=Instant::now();let elapsed=self.last.replace(now).map(|t|now.duration_since(t).as_secs_f64());
        let mut current=std::collections::HashMap::new();let mut pids=Vec::new();
        if let Some(session)=session{for p in &session.processes{if !is_game_process(p){continue;}
            let (mut c,mut e,mut k,mut u)=(FILETIME::default(),FILETIME::default(),FILETIME::default(),FILETIME::default());
            unsafe{if GetProcessTimes(p.handle,&mut c,&mut e,&mut k,&mut u).is_err(){continue;}}
            let value=|v:FILETIME|((v.dwHighDateTime as u64)<<32)|v.dwLowDateTime as u64;
            let key=(p.pid,value(c));let total=value(k).saturating_add(value(u));
            if let Some(old)=self.times.get(&key){ticks=ticks.saturating_add(total.saturating_sub(*old));}
            current.insert(key,total);count+=1;pids.push(p.pid);
            let mut memory=PROCESS_MEMORY_COUNTERS{cb:std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,..Default::default()};
            unsafe{if K32GetProcessMemoryInfo(p.handle,&mut memory,std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32).as_bool(){bytes=bytes.saturating_add(memory.WorkingSetSize);}}
        }}
        self.times=current;
        let cores=std::thread::available_parallelism().map_or(1,|v|v.get()) as f64;
        Metrics{cpu:elapsed.filter(|e|*e>0.).map(|e|format!("{:.1}%",(ticks as f64/10_000_000./e/cores*100.).clamp(0.,100.))).unwrap_or("Medindo…".into()),
            memory:format!("{:.0} MB",bytes as f64/1048576.),processes:if count==1{"1 processo do jogo".into()}else{format!("{count} processos do jogo")},pids}
    }
}

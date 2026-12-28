//! QUEM LÊ E QUEM MEXE no PC para o painel rápido (`rapido`): o som, o Wi-Fi, o Bluetooth e o brilho.
//!
//! UMA THREAD PARA CADA UM, e só com o painel aberto: um monitor travado ou um fone que demora a responder não
//! seguram o volume. Elas dormem até alguém pedir algo; só a página que está à vista é relida de tempos em
//! tempos. O painel fechou, a ponta dele some e elas acabam.
//!
//! OS PEDIDOS SE JUNTAM. Arrastar uma barra pede cem volumes por segundo, e só o último de cada um importa.
use crate::audio_outputs::Output;
use crate::bluetooth::{self, Aparelho};
use crate::brilho::{self, Tela, Telas};
use crate::system_network::{self, Network, Radio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub type Feito<T = ()> = Result<T, String>;

/// De quanto em quanto tempo a página à vista é relida, e quanto tempo depois de um pedido ainda vale olhar.
const PROGRAMAS: Duration = Duration::from_secs(1);
const REDES: Duration = Duration::from_secs(2);
const APARELHOS: Duration = Duration::from_secs(3);
const DEPOIS_DE_PEDIR: Duration = Duration::from_secs(12);
/// Procurar redes em volta gasta rádio: bem menos que olhar a lista.
const PROCURAR: Duration = Duration::from_secs(15);
/// Quanto uma rede leva, no pior caso, para dizer que não.
const CONECTANDO: Duration = Duration::from_secs(20);

/// Um programa com som.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Programa {
    pub exe: String,
    pub nome: String,
    pub volume: u8,
    pub mudo: bool,
    pub tocando: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rede {
    pub radio: Radio,
    pub redes: Vec<Network>,
    /// Por que não há lista.
    pub erro: String,
}

/// O que as threads contam ao painel.
#[derive(Clone, Debug)]
pub enum Volta {
    Saidas(Vec<Output>),
    Programas(Vec<Programa>),
    Rede(Rede),
    Bluetooth(bluetooth::Estado),
    Brilho(Vec<Tela>),
    Recado(Feito<String>),
}

pub enum DoSom {
    Olhar(bool),
    Saida(String),
    Volume(String, u8),
    Mudo(String, bool),
}
pub enum DaRede {
    Olhar(bool),
    Ligar(bool),
    Conectar(Network, Zeroizing<String>),
    Desconectar(Network),
}
pub enum DoBluetooth {
    Olhar(bool),
    Ligar(bool),
    Conectar(Aparelho, bool),
}
/// A tela e o brilho dela.
pub struct DoBrilho(pub String, pub u8);

/* ---------------- o PC, de verdade ou de mentira ---------------- */

pub trait Som: Send + 'static {
    fn saidas(&mut self) -> Vec<Output>;
    fn escolher(&mut self, id: &str) -> Feito<String>;
    fn programas(&mut self) -> Vec<Programa>;
    fn mudar(&mut self, exe: &str, volume: Option<u8>, mudo: Option<bool>) -> Feito;
}
pub trait SemFio: Send + 'static {
    fn ler(&mut self, procurar: bool) -> Rede;
    fn ligar(&mut self, quer: bool) -> Feito;
    fn conectar(&mut self, r: &Network, senha: &str) -> Feito;
    fn desconectar(&mut self, r: &Network) -> Feito;
}
pub trait Dente: Send + 'static {
    fn ler(&mut self) -> bluetooth::Estado;
    fn ligar(&mut self, quer: bool) -> Feito;
    fn conectar(&mut self, a: &Aparelho, quer: bool) -> Feito;
}

/// Este PC. No ensaio, lê de verdade e não muda nada.
#[derive(Clone, Copy)]
struct EstePc {
    ensaio: bool,
}

impl Som for EstePc {
    fn saidas(&mut self) -> Vec<Output> {
        crate::audio_outputs::list().map(|l| l.0).unwrap_or_default()
    }
    fn escolher(&mut self, id: &str) -> Feito<String> {
        if self.ensaio { Ok(String::new()) } else { crate::audio_outputs::select(id) }
    }
    fn programas(&mut self) -> Vec<Programa> {
        crate::celular_pc::mesa().unwrap_or_default().into_iter().map(|f| Programa { exe: f.exe, nome: f.nome, volume: f.volume, mudo: f.mudo, tocando: f.tocando }).collect()
    }
    fn mudar(&mut self, exe: &str, volume: Option<u8>, mudo: Option<bool>) -> Feito {
        if self.ensaio { Ok(()) } else { crate::celular_pc::mudar_programa(exe, volume.map(|v| v.min(100) as f32 / 100.), mudo) }
    }
}

impl SemFio for EstePc {
    fn ler(&mut self, procurar: bool) -> Rede {
        let radio = match system_network::radio() {
            Ok(r) => r,
            Err(erro) => return Rede { erro, ..Default::default() },
        };
        if !radio.ligado {
            return Rede { radio, ..Default::default() };
        }
        match system_network::listar(procurar) {
            Ok(v) => Rede { radio, redes: sem_repetir(v), erro: String::new() },
            Err(erro) => Rede { radio, erro, ..Default::default() },
        }
    }
    fn ligar(&mut self, quer: bool) -> Feito {
        if self.ensaio { Ok(()) } else { system_network::ligar(quer) }
    }
    fn conectar(&mut self, r: &Network, senha: &str) -> Feito {
        if self.ensaio { Ok(()) } else { system_network::connect(r, senha).map(|_| ()) }
    }
    fn desconectar(&mut self, r: &Network) -> Feito {
        if self.ensaio { Ok(()) } else { system_network::desconectar(&r.interface) }
    }
}

impl Dente for EstePc {
    fn ler(&mut self) -> bluetooth::Estado {
        bluetooth::ler()
    }
    fn ligar(&mut self, quer: bool) -> Feito {
        if self.ensaio { Ok(()) } else { bluetooth::ligar(quer) }
    }
    fn conectar(&mut self, a: &Aparelho, quer: bool) -> Feito {
        if self.ensaio { Ok(()) } else { bluetooth::conectar(a, quer) }
    }
}

/// O Windows conta a mesma rede uma vez por ponto de acesso e outra pelo perfil: fica a conectada, a que tem
/// perfil ou a mais forte, nesta ordem.
fn sem_repetir(mut v: Vec<Network>) -> Vec<Network> {
    v.sort_by_key(|n| (!n.connected, n.profile.is_empty(), std::cmp::Reverse(n.signal)));
    let mut saida: Vec<Network> = Vec::new();
    for n in v {
        if !saida.iter().any(|s| s.ssid == n.ssid) {
            saida.push(n);
        }
    }
    saida.sort_by_key(|n| (!n.connected, std::cmp::Reverse(n.signal)));
    saida
}

/// Com quem o painel fala.
pub struct Pc {
    pub som: Box<dyn Som>,
    pub rede: Box<dyn SemFio>,
    pub bluetooth: Box<dyn Dente>,
    pub telas: Box<dyn Telas>,
    pub ensaio: bool,
}

impl Pc {
    pub fn este(ensaio: bool) -> Pc {
        let pc = EstePc { ensaio };
        Pc { som: Box::new(pc), rede: Box::new(pc), bluetooth: Box::new(pc), telas: Box::new(brilho::DeVerdade::novo(ensaio)), ensaio }
    }
}

/* ---------------- as threads ---------------- */

type Contar<'a> = &'a dyn Fn(Volta);

trait Lida: Send + 'static {
    type Pedido: Send + 'static;
    fn ler(&mut self, contar: Contar);
    /// Os pedidos que se juntaram, na ordem. `true`: vale ler de novo agora.
    fn atender(&mut self, pedidos: Vec<Self::Pedido>, contar: Contar) -> bool;
    /// Quando ler de novo sem ninguém pedir. `None`: só dorme.
    fn espera(&self) -> Option<Duration>;
}

fn ligar<L: Lida>(nome: &str, mut l: L, contar: impl Fn(Volta) + Send + 'static) -> Option<Sender<L::Pedido>> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name(nome.into())
        .spawn(move || {
            crate::agendador::mta();
            l.ler(&contar);
            loop {
                let veio = match l.espera() {
                    Some(t) => rx.recv_timeout(t),
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match veio {
                    Ok(p) => {
                        let todos = std::iter::once(p).chain(rx.try_iter()).collect();
                        if l.atender(todos, &contar) {
                            l.ler(&contar);
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => l.ler(&contar),
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .ok()?;
    Some(tx)
}

/// As pontas das quatro threads. Largadas, elas acabam.
pub struct Threads {
    pub som: Option<Sender<DoSom>>,
    pub rede: Option<Sender<DaRede>>,
    pub bluetooth: Option<Sender<DoBluetooth>>,
    pub brilho: Option<Sender<DoBrilho>>,
}

impl Threads {
    pub fn ligar(pc: Pc, contar: impl Fn(Volta) + Clone + Send + 'static) -> Threads {
        Threads {
            som: ligar("matrix-rapido-som", LidaSom { pc: pc.som, olhando: false }, contar.clone()),
            rede: ligar("matrix-rapido-rede", LidaRede { pc: pc.rede, olhando: false, pediu: None, procurou: None, tentando: None }, contar.clone()),
            bluetooth: ligar("matrix-rapido-bluetooth", LidaBluetooth { pc: pc.bluetooth, olhando: false, pediu: None }, contar.clone()),
            brilho: ligar("matrix-rapido-brilho", LidaBrilho(pc.telas), contar),
        }
    }
}

struct LidaSom {
    pc: Box<dyn Som>,
    olhando: bool,
}

impl Lida for LidaSom {
    type Pedido = DoSom;
    fn ler(&mut self, contar: Contar) {
        contar(Volta::Saidas(self.pc.saidas()));
        contar(Volta::Programas(self.pc.programas()));
    }
    fn atender(&mut self, pedidos: Vec<DoSom>, contar: Contar) -> bool {
        // O último volume e o último mudo de cada programa.
        let mut mudancas: Vec<(String, Option<u8>, Option<bool>)> = Vec::new();
        let mut de = |exe: String| match mudancas.iter().position(|m| m.0 == exe) {
            Some(i) => i,
            None => {
                mudancas.push((exe, None, None));
                mudancas.len() - 1
            }
        };
        let (mut volumes, mut mudos, mut saida, mut reler) = (Vec::new(), Vec::new(), None, false);
        for p in pedidos {
            match p {
                DoSom::Olhar(sim) => {
                    self.olhando = sim;
                    reler |= sim;
                }
                DoSom::Saida(id) => saida = Some(id),
                DoSom::Volume(exe, v) => volumes.push((de(exe), v)),
                DoSom::Mudo(exe, m) => mudos.push((de(exe), m)),
            }
        }
        volumes.into_iter().for_each(|(i, v)| mudancas[i].1 = Some(v));
        mudos.into_iter().for_each(|(i, m)| mudancas[i].2 = Some(m));
        for (exe, volume, mudo) in mudancas {
            if let Err(e) = self.pc.mudar(&exe, volume, mudo) {
                contar(Volta::Recado(Err(e)));
                reler = true;
            }
        }
        if let Some(id) = saida {
            contar(Volta::Recado(self.pc.escolher(&id)));
            // Os programas são os da saída em uso.
            reler = true;
        }
        reler
    }
    fn espera(&self) -> Option<Duration> {
        self.olhando.then_some(PROGRAMAS)
    }
}

/// Ainda vale olhar, por causa de um pedido de há pouco?
fn recente(pediu: &Option<Instant>) -> bool {
    pediu.is_some_and(|t| t.elapsed() < DEPOIS_DE_PEDIR)
}

struct LidaRede {
    pc: Box<dyn SemFio>,
    olhando: bool,
    pediu: Option<Instant>,
    procurou: Option<Instant>,
    /// A rede pedida, e quando.
    tentando: Option<(Network, Instant)>,
}

impl Lida for LidaRede {
    type Pedido = DaRede;
    fn ler(&mut self, contar: Contar) {
        // Só com a lista à vista: o painel aberto por outro motivo não mexe no rádio.
        let procurar = self.olhando && self.procurou.is_none_or(|t| t.elapsed() > PROCURAR);
        if procurar {
            self.procurou = Some(Instant::now());
        }
        let r = self.pc.ler(procurar);
        if let Some((n, desde)) = &self.tentando {
            let fim = if r.redes.iter().any(|a| a.connected && a.ssid == n.ssid) {
                Some(Ok(format!("Conectado a {}", n.name)))
            } else if desde.elapsed() > CONECTANDO {
                Some(Err(format!("{} não respondeu. Confira a senha", n.name)))
            } else {
                None
            };
            if let Some(f) = fim {
                self.tentando = None;
                contar(Volta::Recado(f));
            }
        }
        contar(Volta::Rede(r));
    }
    fn atender(&mut self, pedidos: Vec<DaRede>, contar: Contar) -> bool {
        for p in pedidos {
            let feito = match p {
                DaRede::Olhar(sim) => {
                    self.olhando = sim;
                    continue;
                }
                DaRede::Ligar(quer) => self.pc.ligar(quer).map(|_| if quer { "Wi-Fi ligado" } else { "Wi-Fi desligado" }.to_string()),
                DaRede::Conectar(n, senha) => self.pc.conectar(&n, &senha).map(|_| {
                    let s = format!("Conectando a {}…", n.name);
                    self.tentando = Some((n, Instant::now()));
                    s
                }),
                DaRede::Desconectar(n) => {
                    self.tentando = None;
                    self.pc.desconectar(&n).map(|_| format!("Desconectado de {}", n.name))
                }
            };
            self.pediu = Some(Instant::now());
            contar(Volta::Recado(feito));
        }
        true
    }
    fn espera(&self) -> Option<Duration> {
        (self.olhando || self.tentando.is_some() || recente(&self.pediu)).then_some(REDES)
    }
}

struct LidaBluetooth {
    pc: Box<dyn Dente>,
    olhando: bool,
    pediu: Option<Instant>,
}

impl Lida for LidaBluetooth {
    type Pedido = DoBluetooth;
    fn ler(&mut self, contar: Contar) {
        contar(Volta::Bluetooth(self.pc.ler()));
    }
    fn atender(&mut self, pedidos: Vec<DoBluetooth>, contar: Contar) -> bool {
        for p in pedidos {
            let feito = match p {
                DoBluetooth::Olhar(sim) => {
                    self.olhando = sim;
                    continue;
                }
                DoBluetooth::Ligar(quer) => self.pc.ligar(quer).map(|_| if quer { "Bluetooth ligado" } else { "Bluetooth desligado" }.to_string()),
                DoBluetooth::Conectar(a, quer) => self.pc.conectar(&a, quer).map(|_| if quer { format!("Chamando {}…", a.nome) } else { format!("{} desconectado", a.nome) }),
            };
            self.pediu = Some(Instant::now());
            contar(Volta::Recado(feito));
        }
        true
    }
    fn espera(&self) -> Option<Duration> {
        (self.olhando || recente(&self.pediu)).then_some(APARELHOS)
    }
}

struct LidaBrilho(Box<dyn Telas>);

impl Lida for LidaBrilho {
    type Pedido = DoBrilho;
    fn ler(&mut self, contar: Contar) {
        contar(Volta::Brilho(self.0.ler()));
    }
    fn atender(&mut self, pedidos: Vec<DoBrilho>, contar: Contar) -> bool {
        let mut ultimos: Vec<DoBrilho> = Vec::new();
        for p in pedidos {
            ultimos.retain(|u| u.0 != p.0);
            ultimos.push(p);
        }
        let mut erro = false;
        for DoBrilho(id, v) in ultimos {
            if let Err(e) = self.0.mudar(&id, v) {
                contar(Volta::Recado(Err(e)));
                erro = true;
            }
        }
        // Ler custa tanto quanto escrever: só quando o que se vê pode estar errado.
        erro
    }
    fn espera(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn rede(nome: &str, signal: u32, profile: &str, connected: bool) -> Network {
        Network { interface: windows::core::GUID::zeroed(), ssid: nome.as_bytes().to_vec(), name: nome.into(), profile: profile.into(), signal, connected, auth: 7, cipher: 4, connectable: true }
    }

    #[test]
    fn a_mesma_rede_aparece_uma_vez() {
        let v = sem_repetir(vec![rede("Casa", 90, "", false), rede("Casa", 40, "Casa", true), rede("Rua", 70, "", false), rede("Rua", 60, "Rua", false)]);
        assert_eq!(v.iter().map(|n| (n.name.as_str(), n.profile.as_str(), n.connected)).collect::<Vec<_>>(), [("Casa", "Casa", true), ("Rua", "Rua", false)]);
    }

    type Diario = Arc<Mutex<Vec<String>>>;
    struct Mentira(Diario);
    impl Som for Mentira {
        fn saidas(&mut self) -> Vec<Output> { Vec::new() }
        fn escolher(&mut self, id: &str) -> Feito<String> { self.0.lock().unwrap().push(format!("saida {id}")); Ok(String::new()) }
        fn programas(&mut self) -> Vec<Programa> { Vec::new() }
        fn mudar(&mut self, exe: &str, v: Option<u8>, m: Option<bool>) -> Feito { self.0.lock().unwrap().push(format!("{exe} {v:?} {m:?}")); Ok(()) }
    }
    impl Telas for Mentira {
        fn ler(&mut self) -> Vec<Tela> { Vec::new() }
        fn mudar(&mut self, id: &str, b: u8) -> Feito { self.0.lock().unwrap().push(format!("{id} {b}")); if id == "surda" { Err("não respondeu".into()) } else { Ok(()) } }
    }

    #[test]
    fn so_o_ultimo_de_cada_um_chega_ao_pc() {
        let d = Diario::default();
        let mut s = LidaSom { pc: Box::new(Mentira(d.clone())), olhando: false };
        let v = |e: &str, n| DoSom::Volume(e.into(), n);
        assert!(!s.atender(vec![v("a", 1), v("a", 2), v("b", 9), DoSom::Mudo("a".into(), true), v("a", 3)], &|_| ()));
        assert_eq!(*d.lock().unwrap(), ["a Some(3) Some(true)", "b Some(9) None"]);
        assert_eq!(s.espera(), None, "sem a lista à vista, dorme");
        assert!(s.atender(vec![DoSom::Olhar(true)], &|_| ()) && s.espera() == Some(PROGRAMAS));
        d.lock().unwrap().clear();
        let mut b = LidaBrilho(Box::new(Mentira(d.clone())));
        assert!(!b.atender((0..50).map(|n| DoBrilho("tv".into(), n)).collect(), &|_| ()));
        assert_eq!(*d.lock().unwrap(), ["tv 49"]);
        assert!(b.atender(vec![DoBrilho("surda".into(), 1)], &|v| assert!(matches!(v, Volta::Recado(Err(_))))), "recusado, lê de novo");
        assert_eq!(b.espera(), None);
    }

    /// Largada a ponta, a thread acaba e leva o que era dela.
    #[test]
    fn as_threads_acabam_com_o_painel() {
        struct Vivo(Arc<()>);
        impl Telas for Vivo {
            fn ler(&mut self) -> Vec<Tela> { Vec::new() }
            fn mudar(&mut self, _: &str, _: u8) -> Feito { Ok(()) }
        }
        let vivo = Arc::new(());
        let (tx, rx) = mpsc::channel();
        let ponta = ligar("teste", LidaBrilho(Box::new(Vivo(vivo.clone()))), move |v| tx.send(v).unwrap()).unwrap();
        assert!(matches!(rx.recv_timeout(Duration::from_secs(5)), Ok(Volta::Brilho(_))));
        assert_eq!(Arc::strong_count(&vivo), 2);
        drop(ponta);
        let ate = Instant::now() + Duration::from_secs(5);
        while Arc::strong_count(&vivo) > 1 {
            assert!(Instant::now() < ate, "a thread ficou");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Só lê o som e as redes deste PC. Nenhum nome sai daqui.
    #[test]
    #[ignore = "lê o som e a rede deste PC"]
    fn as_leituras_deste_pc() {
        crate::agendador::mta();
        let mut pc = EstePc { ensaio: true };
        let mede = |nome: &str, f: &mut dyn FnMut() -> String| {
            let mut v = Vec::new();
            let mut s = String::new();
            for _ in 0..20 { let t = Instant::now(); s = f(); v.push(t.elapsed().as_secs_f64() * 1e3); }
            v.sort_by(f64::total_cmp);
            println!("{nome}: mediana {:.2} ms, pior {:.2} ({s})", v[10], v[19]);
        };
        mede("saídas", &mut || pc.saidas().len().to_string());
        mede("programas", &mut || pc.programas().len().to_string());
        mede("redes, sem procurar", &mut || { let r = SemFio::ler(&mut pc, false); format!("{:?}, {} redes, erro: {:?}", r.radio, r.redes.len(), r.erro) });
    }

    /// Grava em cada programa o volume e o mudo que ele já tem, e confere que nada mudou.
    #[test]
    #[ignore = "grava no som deste PC os mesmos valores que já estavam"]
    fn gravar_o_mesmo_volume_nao_muda_nada() {
        crate::agendador::mta();
        for f in crate::celular_pc::mesa().unwrap_or_default() {
            for v in &f.controles {
                unsafe {
                    let (n, m) = (v.GetMasterVolume().unwrap(), v.GetMute().unwrap());
                    v.SetMasterVolume(n, std::ptr::null()).unwrap();
                    v.SetMute(m, std::ptr::null()).unwrap();
                    assert_eq!((v.GetMasterVolume().unwrap(), v.GetMute().unwrap()), (n, m));
                }
            }
        }
    }
}

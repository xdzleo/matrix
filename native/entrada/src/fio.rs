//! A tela do Matrix, aberta por cima da do Windows, e a conversa com ela: uma linha por recado.
//!
//! Dela para cá: `vivo`, `pin 2580`, `livre`, `senha …`, `windows` (a pessoa quer a entrada do Windows).
//! Daqui para lá: `errada N`, `espere S`, `sempin`, `recusou N`, `abriu`.
use crate::cortina::Cortina;
use crate::{cofre, senha};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use zeroize::Zeroizing;

/// Quantos sinais de vida a tela pode perder. Contados, e não por relógio: o PC que dormiu com ela
/// aberta acordaria com horas de silêncio.
const SILENCIO: u32 = 10;
const OLHADA: Duration = Duration::from_millis(500);
const QUEDAS: u32 = 3;

pub struct Fio {
    para: Mutex<Option<ChildStdin>>,
    /// Esta tela ainda conta como queda: até alguém entrar, pedir a do Windows ou ele a dispensar.
    /// Uma que derrube o PC inteiro também para de ser tentada.
    conta: Arc<AtomicBool>,
    /// A pessoa está entrando depois de ligar o PC: o preto cobre também o "Bem-vindo".
    entrando: Arc<AtomicBool>,
}

/// O que a pessoa fez na tela.
pub enum Pedido {
    /// A senha guardada serve: o PIN bateu.
    Pin(Zeroizing<String>),
    /// A senha escrita na hora.
    Senha(Zeroizing<String>),
}

fn quedas() -> u32 {
    std::fs::read_to_string(cofre::arquivo_das_quedas()).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0)
}
fn mudar_quedas(f: impl FnOnce(u32) -> u32) {
    // Uma tela saindo e outra entrando mexem no mesmo número.
    static VEZ: Mutex<()> = Mutex::new(());
    let _vez = VEZ.lock().unwrap_or_else(|e| e.into_inner());
    let _ = std::fs::write(cofre::arquivo_das_quedas(), f(quedas()).to_string());
}

/// Esta DLL, que daqui em diante não sai mais da memória: o Windows pode soltá-la com as threads
/// desta tela ainda no meio do código dela.
pub fn prender() -> Option<windows::Win32::Foundation::HMODULE> {
    use windows::Win32::System::LibraryLoader::*;
    let mut m = Default::default();
    unsafe { GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN, windows::core::PCWSTR(prender as *const u16), &mut m) }.ok()?;
    Some(m)
}

/// `matrix_bloqueio.exe`, na mesma pasta desta DLL.
fn programa() -> Option<PathBuf> {
    let mut b = [0u16; 1024];
    let n = unsafe { windows::Win32::System::LibraryLoader::GetModuleFileNameW(prender()?, &mut b) } as usize;
    let ao_lado = PathBuf::from(String::from_utf16_lossy(&b[..n])).parent()?.join("matrix_bloqueio.exe");
    ao_lado.is_file().then_some(ao_lado)
}

/// A nossa tela vai tentar abrir, ou já caiu demais?
pub fn vale_tentar() -> bool {
    quedas() < QUEDAS
}

impl Fio {
    /// Abre a tela. `None`: é a vez da entrada do Windows.
    /// `cortina`: o preto que já cobre a do Windows, e que dura o mesmo que a nossa.
    pub fn abrir(cortina: Option<Cortina>, pediu: impl Fn(Pedido) + Send + 'static) -> Option<Arc<Fio>> {
        if !vale_tentar() {
            return None;
        }
        let mut filho = Command::new(programa()?).arg("--login").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).spawn().ok()?;
        mudar_quedas(|n| n + 1);
        let conta = Arc::new(AtomicBool::new(true));
        let de = BufReader::new(filho.stdout.take()?);
        let entrando = Arc::new(AtomicBool::new(false));
        let fio = Arc::new(Fio { para: Mutex::new(filho.stdin.take()), conta: conta.clone(), entrando: entrando.clone() });
        let (manda, recebe) = channel();
        std::thread::spawn(move || {
            for l in de.lines().map_while(Result::ok) {
                if manda.send(Zeroizing::new(l)).is_err() {
                    return;
                }
            }
        });
        let fraco = Arc::downgrade(&fio);
        if let Some(c) = &cortina {
            c.firmar();
        }
        std::thread::spawn(move || cuidar(cortina, filho, recebe, fraco, (&conta, &entrando), pediu));
        Some(fio)
    }

    pub fn dizer(&self, s: &str) {
        if let Some(p) = self.para.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            let _ = writeln!(p, "{s}").and_then(|()| p.flush());
        }
    }

    /// O Windows aceitou a conta e a senha.
    pub fn abriu(&self) {
        zerar(&self.conta);
        self.dizer("abriu");
    }

    pub fn entrando(&self, sim: bool) {
        self.entrando.store(sim, Ordering::SeqCst);
    }

    /// Sem o cano, a tela se despede sozinha.
    pub fn fechar(&self) {
        self.para.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

fn zerar(conta: &AtomicBool) {
    conta.store(false, Ordering::SeqCst);
    mudar_quedas(|_| 0);
}

fn cuidar(cortina: Option<Cortina>, mut filho: Child, recebe: std::sync::mpsc::Receiver<Zeroizing<String>>, fio: Weak<Fio>, (conta, entrando): (&AtomicBool, &AtomicBool), pediu: impl Fn(Pedido)) {
    let mut calada = 0;
    loop {
        match recebe.recv_timeout(OLHADA) {
            Ok(l) => {
                calada = 0;
                let Some(f) = fio.upgrade() else { continue };
                match l.split_once(' ').unwrap_or((&l, "")) {
                    ("pin", p) => match (senha::conferir_em(&cofre::arquivo_do_pin(), p, senha::agora()), cofre::senha()) {
                        (senha::Resposta::Certa, Some(s)) => pediu(Pedido::Pin(s)),
                        (senha::Resposta::Certa, None) | (senha::Resposta::SemPin, _) => f.dizer("sempin"),
                        (senha::Resposta::Errada(n), _) => f.dizer(&format!("errada {n}")),
                        (senha::Resposta::Espere(s), _) => f.dizer(&format!("espere {s}")),
                    },
                    // A tela pode pedir; quem decide é o arquivo que só um administrador escreve.
                    ("livre", _) if cofre::dono().is_some_and(|d| d.livre) => cofre::senha().map_or_else(|| f.dizer("sempin"), |s| pediu(Pedido::Pin(s))),
                    ("senha", s) => pediu(Pedido::Senha(Zeroizing::new(s.into()))),
                    ("windows", _) => zerar(conta),
                    _ => {}
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                calada += 1;
                if calada >= SILENCIO {
                    break;
                }
            }
            // Ela fechou o cano: já terminou, ou está terminando.
            Err(RecvTimeoutError::Disconnected) => {
                std::thread::sleep(OLHADA);
                break;
            }
        }
    }
    // Nada nosso por cima da entrada do Windows sem a nossa tela viva, a não ser que ela já tenha servido.
    match cortina {
        Some(c) if entrando.load(Ordering::SeqCst) => c.segurar(),
        c => drop(c),
    }
    // Foi o Windows que dispensou a tela (dormiu, trocou de usuário): não é queda.
    if fio.strong_count() == 0 && conta.swap(false, Ordering::SeqCst) {
        mudar_quedas(|n| n.saturating_sub(1));
    }
    let _ = filho.kill();
    let _ = filho.wait();
}

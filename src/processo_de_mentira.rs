//! PROCESSOS DE MENTIRA para os testes: uma cópia deste executável de teste, numa pasta à parte (o que mora na
//! pasta do Matrix é intocável), que só dorme ou só gasta processador. Presos num trabalho do Windows que os
//! encerra se o teste cair.
use crate::processos_nt::{criado_em, Aberto, Quem};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::{WaitForSingleObject, CREATE_NO_WINDOW};

pub const PAPEL: &str = "MATRIX_PROCESSO_DE_MENTIRA";
pub const PASTA: &str = "MATRIX_MENTIRA_PASTA";

const HOSPEDEIRO: &str = "processo_de_mentira::hospedeiro";

pub struct Filho {
    pub filho: Child,
    pub pasta: PathBuf,
    _trabalho: Aberto,
}

fn comando(exe: &Path, teste: &str, papel: &str, pasta: &Path) -> Command {
    let mut c = Command::new(exe);
    c.args(["--ignored", "--exact", teste]).env(PAPEL, papel).env(PASTA, pasta).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0);
    c
}

impl Filho {
    /// `nome` é o do executável dele, sem o ".exe". Papéis: "dorme", "gasta" e "mae" (abre outro quando mandam).
    pub fn novo(nome: &str, papel: &str) -> Filho {
        Self::no_teste(nome, HOSPEDEIRO, papel)
    }
    /// O filho roda outro teste deste executável.
    pub fn no_teste(nome: &str, teste: &str, papel: &str) -> Filho {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pasta = std::env::temp_dir().join(format!("matrix-mentira-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let exe = pasta.join(format!("{nome}.exe"));
        let eu = std::env::current_exe().unwrap();
        // Outro nome para o mesmo arquivo: o executável de teste é enorme.
        if std::fs::hard_link(&eu, &exe).is_err() {
            std::fs::copy(&eu, &exe).unwrap();
        }
        unsafe {
            let t = Aberto(CreateJobObjectW(None, None).unwrap());
            let mut l = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            l.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(t.0, JobObjectExtendedLimitInformation, &l as *const _ as *const _, std::mem::size_of_val(&l) as u32).unwrap();
            let filho = comando(&exe, teste, papel, &pasta).spawn().unwrap();
            AssignProcessToJobObject(t.0, HANDLE(filho.as_raw_handle())).unwrap();
            Filho { filho, pasta, _trabalho: t }
        }
    }
    pub fn alca(&self) -> HANDLE {
        HANDLE(self.filho.as_raw_handle())
    }
    pub fn quem(&self) -> Quem {
        Quem { pid: self.filho.id(), criado: unsafe { criado_em(self.alca()) }.unwrap() }
    }
    pub fn vivo(&self) -> bool {
        !self.morreu_em(0)
    }
    pub fn morreu_em(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.alca(), ms).0 == 0 }
    }
    /// Espera um arquivo que o filho cria na pasta dele, e devolve o que há nele.
    pub fn espera(&self, nome: &str) -> String {
        let ate = Instant::now() + Duration::from_secs(30);
        loop {
            match std::fs::read_to_string(self.pasta.join(nome)) {
                Ok(t) if !t.is_empty() => return t,
                _ => assert!(Instant::now() < ate && self.vivo(), "o processo de mentira não respondeu ({nome})"),
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Filho {
    fn drop(&mut self) {
        let _ = self.filho.kill();
        let _ = self.filho.wait();
        // O neto morre com o trabalho, um instante depois.
        self._trabalho = Aberto(HANDLE::default());
        for _ in 0..50 {
            if std::fs::remove_dir_all(&self.pasta).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// O que o filho roda. Fora dele, não faz nada.
#[test]
#[ignore = "é o processo de mentira dos outros testes"]
fn hospedeiro() {
    let Ok(papel) = std::env::var(PAPEL) else { return };
    let pasta = PathBuf::from(std::env::var_os(PASTA).unwrap());
    let ate = Instant::now() + Duration::from_secs(150);
    let _ = std::fs::write(pasta.join("pronto"), "1");
    let mut x = 1u64;
    let mut filho = None;
    while Instant::now() < ate {
        match papel.as_str() {
            "gasta" => (0..5_000_000u64).for_each(|i| x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(i))),
            "mae" if filho.is_none() && pasta.join("vai").exists() => {
                let f = comando(&std::env::current_exe().unwrap(), HOSPEDEIRO, "dorme", &pasta).spawn().unwrap();
                std::fs::write(pasta.join("filho"), f.id().to_string()).unwrap();
                filho = Some(f);
            }
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

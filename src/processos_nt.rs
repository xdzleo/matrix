//! TODOS OS PROCESSOS NUMA PERGUNTA SÓ ao núcleo do Windows (`NtQuerySystemInformation`): nome, pai, sessão,
//! hora de criação, processador, memória privada e disco, sem abrir nenhum deles. É a mesma pergunta do
//! Gerenciador de Tarefas.
//!
//! O caminho do executável não vem nela. Ele não muda enquanto o processo vive: é pedido uma vez, na primeira
//! leitura em que o processo aparece, e guardado pelo PID e pela hora de criação.
//!
//! O DISCO DE VERDADE só vem na versão completa da pergunta, que o Windows responde a quem é administrador (o
//! Matrix é). Sem isso, valem os bytes que o programa leu e escreveu, onde quer que fosse.
use std::collections::HashMap;
use std::sync::Arc;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Threading::*;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(classe: i32, buf: *mut core::ffi::c_void, tamanho: u32, usado: *mut u32) -> i32;
}

const PROCESSOS: i32 = 5;
const COMPLETA: i32 = 148;
/// `STATUS_INFO_LENGTH_MISMATCH` e `STATUS_BUFFER_TOO_SMALL`: o espaço não deu.
const CURTO: [i32; 2] = [0xC000_0004u32 as i32, 0xC000_0023u32 as i32];
/// O tamanho de cada linha de execução na resposta completa, e onde ela começa: é depois delas que vem o disco.
const THREAD: usize = 136;
const CABECA: usize = 256;

/// O começo de `SYSTEM_PROCESS_INFORMATION`, no Windows de 64 bits.
#[repr(C)]
struct Cru {
    proximo: u32,
    threads: u32,
    memoria_privada: i64,
    _faltas: [u32; 2],
    _ciclos: u64,
    criado: i64,
    usuario: i64,
    nucleo: i64,
    nome_bytes: u16,
    _nome_cabe: u16,
    nome: *const u16,
    _prioridade: i32,
    pid: usize,
    pai: usize,
    _alcas: u32,
    sessao: u32,
    _chave: usize,
    _memoria: [usize; 12],
    _operacoes: [i64; 3],
    leu: i64,
    escreveu: i64,
    _outros: i64,
}
const _: () = assert!(std::mem::size_of::<Cru>() == CABECA);

/// Quem é um processo: o PID volta a ser usado, o par com a hora de criação não.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Quem {
    pub pid: u32,
    pub criado: u64,
}

#[derive(Clone, Debug)]
pub struct Proc {
    pub quem: Quem,
    pub pai: u32,
    pub sessao: u32,
    /// Só o do arquivo ("chrome.exe").
    pub nome: Arc<str>,
    /// Vazio quando o Windows não deixa saber.
    pub caminho: Arc<str>,
    /// O que ele tem na RAM e não divide com ninguém.
    pub memoria: u64,
    /// Processador usado desde que nasceu, em 100 ns.
    pub cpu: u64,
    /// Bytes lidos e escritos desde que nasceu.
    pub disco: u64,
}

/// As respostas do Windows têm o tamanho da anterior; os nomes e caminhos, quem ainda está vivo.
#[derive(Default)]
pub struct Leitor {
    buf: Vec<u64>,
    nomes: HashMap<Quem, (Arc<str>, Arc<str>)>,
    /// Só a pergunta comum: o Windows recusou a completa, ou quem lê não quer o disco.
    so_o_comum: bool,
}

pub fn tempo(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}

/// O caminho do executável de um processo aberto.
pub unsafe fn caminho_de(h: HANDLE) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut n = buf.len() as u32;
    QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).ok()?;
    Some(String::from_utf16_lossy(&buf[..n as usize]))
}

/// Quando o processo aberto nasceu.
pub unsafe fn criado_em(h: HANDLE) -> Option<u64> {
    let mut t = [FILETIME::default(); 4];
    let [c, x, k, u] = &mut t;
    GetProcessTimes(h, c, x, k, u).ok()?;
    Some(tempo(t[0]))
}

/// Abre este processo, e só este: com o PID já de outro, `None`.
pub fn abrir(q: Quem, acesso: PROCESS_ACCESS_RIGHTS) -> Option<Aberto> {
    unsafe {
        let a = Aberto(OpenProcess(acesso | PROCESS_QUERY_LIMITED_INFORMATION, false, q.pid).ok()?);
        (criado_em(a.0) == Some(q.criado)).then_some(a)
    }
}

pub struct Aberto(pub HANDLE);
impl Drop for Aberto {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

impl Leitor {
    /// A pergunta crua. Devolve quantos bytes vieram.
    fn perguntar(&mut self, classe: i32) -> Option<usize> {
        if self.buf.is_empty() {
            self.buf.resize(64 * 1024, 0);
        }
        for _ in 0..8 {
            let mut usado = 0u32;
            let r = unsafe { NtQuerySystemInformation(classe, self.buf.as_mut_ptr().cast(), (self.buf.len() * 8) as u32, &mut usado) };
            if r >= 0 {
                return Some(usado as usize);
            }
            if !CURTO.contains(&r) {
                return None;
            }
            // Com folga: entre uma pergunta e outra nascem processos.
            let quer = (usado as usize).max(self.buf.len() * 8) + 64 * 1024;
            self.buf.resize(quer / 8, 0);
        }
        None
    }

    pub fn ler(&mut self) -> Vec<Proc> {
        let completa = if self.so_o_comum { None } else { self.perguntar(COMPLETA) };
        self.so_o_comum = completa.is_none();
        let Some(usado) = completa.or_else(|| self.perguntar(PROCESSOS)) else { return Vec::new() };
        let base = self.buf.as_ptr() as *const u8;
        let mut v = Vec::with_capacity(self.nomes.len() + 16);
        let mut antes = std::mem::take(&mut self.nomes);
        let mut em = 0usize;
        while em + CABECA <= usado {
            // O Windows alinha cada um em 8 bytes, e `buf` também.
            let p = unsafe { &*(base.add(em) as *const Cru) };
            if p.pid != 0 {
                let quem = Quem { pid: p.pid as u32, criado: p.criado as u64 };
                let (nome, caminho) = antes.remove(&quem).unwrap_or_else(|| {
                    let nome = if p.nome.is_null() { String::new() } else { String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p.nome, p.nome_bytes as usize / 2) }) };
                    // A versão completa traz o caminho inteiro, na forma do núcleo.
                    let nome = nome.rsplit('\\').next().unwrap_or_default().to_string();
                    let caminho = abrir(quem, PROCESS_QUERY_LIMITED_INFORMATION).and_then(|a| unsafe { caminho_de(a.0) }).unwrap_or_default();
                    (nome.into(), caminho.into())
                });
                self.nomes.insert(quem, (nome.clone(), caminho.clone()));
                let extra = em + CABECA + p.threads as usize * THREAD;
                let disco = if completa.is_some() && extra + 16 <= usado {
                    unsafe { (base.add(extra) as *const [u64; 2]).read_unaligned() }.iter().sum()
                } else {
                    (p.leu + p.escreveu) as u64
                };
                v.push(Proc { quem, pai: p.pai as u32, sessao: p.sessao, nome, caminho, memoria: p.memoria_privada.max(0) as u64, cpu: (p.usuario + p.nucleo) as u64, disco });
            }
            if p.proximo == 0 {
                break;
            }
            em += p.proximo as usize;
        }
        v
    }

    /// Sem o disco de verdade, que custa ao Windows montar a lista das threads: para quem não o mostra.
    pub fn simples() -> Leitor {
        Leitor { so_o_comum: true, ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_duas_perguntas_acham_este_processo() {
        let eu = std::process::id();
        // O Windows cobra o processador em fatias de uns 15 ms: um processo recém-nascido ainda pode ter zero.
        let gasto = || unsafe {
            let mut t = [FILETIME::default(); 4];
            let [c, x, k, u] = &mut t;
            GetProcessTimes(windows::Win32::System::Threading::GetCurrentProcess(), c, x, k, u).unwrap();
            tempo(t[2]) + tempo(t[3])
        };
        while gasto() == 0 {
            std::hint::spin_loop();
        }
        for mut l in [Leitor::default(), Leitor::simples()] {
            let v = l.ler();
            let p = v.iter().find(|p| p.quem.pid == eu).expect("este processo está na lista");
            let exe = std::env::current_exe().unwrap();
            assert_eq!(&*p.nome, exe.file_name().unwrap().to_str().unwrap());
            assert!(p.caminho.eq_ignore_ascii_case(exe.to_str().unwrap()), "{}", p.caminho);
            assert!(p.memoria > 1 << 20 && p.cpu > 0, "{p:?}");
            assert!(abrir(p.quem, PROCESS_QUERY_LIMITED_INFORMATION).is_some());
            assert!(v.iter().all(|p| !p.nome.contains('\\')));
        }
    }

    /// O mesmo PID com outra hora de nascer é outro processo, e não se abre.
    #[test]
    fn pid_reaproveitado_nao_abre() {
        let eu = Leitor::simples().ler().into_iter().find(|p| p.quem.pid == std::process::id()).unwrap().quem;
        assert!(abrir(eu, PROCESS_QUERY_LIMITED_INFORMATION).is_some());
        assert!(abrir(Quem { criado: eu.criado - 1, ..eu }, PROCESS_QUERY_LIMITED_INFORMATION).is_none());
    }
}

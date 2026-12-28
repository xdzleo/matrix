//! Arquivos que mudam, avisados pelo Windows em vez de olhados de tempos em tempos.
//!
//! CADA JEITO DE GRAVAR TEM O AVISO DELE. Medido em 28/12/2026 com um escritor em outro
//! processo, da gravação até o conteúdo lido (32 vezes cada, mediana e pior):
//!
//! | como grava                    | aviso da pasta | oplock no arquivo |
//! |-------------------------------|----------------|-------------------|
//! | abre, grava e fecha           | 0,3 / 0,4 ms   | 0,3 / 0,5 ms      |
//! | grava ao lado e renomeia      | 0,7 / 1,5 ms   | não vê            |
//! | mantém aberto e grava no fim  | só ao fechar   | 0,2 / 2,3 ms      |
//! | mantém aberto e grava no lugar| só ao fechar   | 0,2 / 0,7 ms      |
//! | mapeado na memória            | nunca          | recusado          |
//!
//! A PASTA (`ReadDirectoryChangesW`) vale para quase tudo. Quem mantém o arquivo aberto só faz o
//! Windows avisar quando o fecha: para esse, o OPLOCK DE LEITURA, um pedido de "me avise quando
//! alguém for escrever aqui", que o próprio NTFS desfaz na hora da escrita, sem segurar quem escreve.
//!
//! O OPLOCK PEDE UMA ALÇA ABERTA, E ELA PODE ESTORVAR: com só os atributos (sem leitura) ela não
//! entra na conta do compartilhamento, mas ainda impede um `MoveFileEx` por cima do arquivo. Por isso
//! só se segura o registro de um emulador e o arquivo que o jogo mesmo já mantém aberto (o relógio o
//! viu mudar sem a pasta avisar); assim que ele o fecha, a alça vai embora.
//!
//! UMA ESPERA SÓ, no kernel, por tudo isto e pelo pedido de parar: uma porta de conclusão.
use std::collections::{HashMap, HashSet};
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{BOOLEAN, CloseHandle, GetLastError, ERROR_IO_PENDING, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::IO::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, RegisterWaitForSingleObject, UnregisterWaitEx, WT_EXECUTEDEFAULT};

/// A olhada de garantia, a mesma de antes: só para o arquivo que alguém mantém aberto e para a
/// pasta que o Windows não vigia (rede). Agora é uma pergunta por arquivo, não uma busca.
const RELOGIO: Duration = Duration::from_millis(1500);
/// O registro que não aceitou o oplock.
const RELOGIO_DO_LOG: Duration = Duration::from_millis(700);
/// Com o oplock valendo, só por garantia.
const FOLGA_DO_LOG: Duration = Duration::from_secs(5);

fn largo(p: &Path) -> Vec<u16> { p.as_os_str().encode_wide().chain(Some(0)).collect() }
fn chave(p: &Path) -> String { p.to_string_lossy().replace('/', "\\").to_lowercase() }

/// Data e tamanho. Só a data não basta: duas gravações podem cair no mesmo instante do relógio.
pub type Marca = (SystemTime, u64);
pub fn marca(p: &Path) -> Option<Marca> {
    let m = p.metadata().ok().filter(|m| m.is_file())?;
    Some((m.modified().ok()?, m.len()))
}

/// O pedido de parar, que acorda a espera na hora.
pub struct Parar { porta: HANDLE, sim: AtomicBool }
// Uma porta de conclusão é usada de qualquer thread; fecha quando o último dono some.
unsafe impl Send for Parar {}
unsafe impl Sync for Parar {}
impl Parar {
    pub fn novo() -> Arc<Self> {
        let porta = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, None, 0, 1) }.unwrap_or_default();
        Arc::new(Self { porta, sim: AtomicBool::new(false) })
    }
    pub fn parar(&self) {
        self.sim.store(true, Ordering::Release);
        if !self.porta.is_invalid() { unsafe { let _ = PostQueuedCompletionStatus(self.porta, 0, 0, None); } }
    }
    pub fn parou(&self) -> bool { self.sim.load(Ordering::Acquire) }
}
impl Drop for Parar { fn drop(&mut self) { if !self.porta.is_invalid() { unsafe { let _ = CloseHandle(self.porta); } } } }

/// Uma chave do registro da pessoa que acorda a mesma espera quando algum valor dela muda.
pub struct Chave { parar: Arc<Parar>, chave: HKEY, evento: HANDLE, espera: HANDLE }
impl Chave {
    pub fn nova(parar: Arc<Parar>, nome: PCWSTR) -> Option<Self> {
        if parar.porta.is_invalid() { return None; }
        unsafe {
            let mut chave = HKEY::default();
            RegOpenKeyExW(HKEY_CURRENT_USER, nome, 0, KEY_NOTIFY, &mut chave).ok().ok()?;
            let Ok(evento) = CreateEventW(None, false, false, None) else { let _ = RegCloseKey(chave); return None };
            let mut s = Self { parar, chave, evento, espera: HANDLE::default() };
            RegisterWaitForSingleObject(&mut s.espera, evento, Some(chave_mudou), Some(s.parar.porta.0), u32::MAX, WT_EXECUTEDEFAULT).ok()?;
            Some(s)
        }
    }
    /// Chamar antes de ler os valores, a cada volta: um pedido vale por uma mudança só.
    pub fn armar(&mut self) -> bool {
        // Sem `REG_NOTIFY_THREAD_AGNOSTIC` o pedido acaba com a thread que o fez; a de quem espera não acaba antes.
        unsafe { RegNotifyChangeKeyValue(self.chave, false, REG_NOTIFY_CHANGE_LAST_SET, self.evento, true) }.is_ok()
    }
}
unsafe extern "system" fn chave_mudou(porta: *mut std::ffi::c_void, _: BOOLEAN) { let _ = PostQueuedCompletionStatus(HANDLE(porta), 0, 0, None); }
impl Drop for Chave {
    fn drop(&mut self) {
        unsafe {
            // Espera o aviso em andamento acabar: ele usa a porta.
            if !self.espera.is_invalid() { let _ = UnregisterWaitEx(self.espera, INVALID_HANDLE_VALUE); }
            let _ = RegCloseKey(self.chave);
            let _ = CloseHandle(self.evento);
        }
    }
}

/// Um lugar a vigiar. A pasta pode ainda não existir: até nascer, vigia-se a mais próxima acima.
#[derive(Clone, Debug)]
pub struct Lugar {
    pub pasta: PathBuf,
    /// Também o que está nas pastas de dentro.
    pub fundo: bool,
    /// Também o que se grava num arquivo que já existe. Sem isto, só o que nasce, some ou troca de nome.
    pub grava: bool,
    /// Os nomes que interessam, em minúsculas; começando com `*`, o fim do nome (`*` só: todos).
    pub nomes: &'static [&'static str],
}

#[derive(Clone, Debug, PartialEq)]
struct Vigiada { fundo: bool, grava: bool, arquivos: bool, nomes: Vec<&'static str> }

enum Tipo { Pasta(PathBuf, Vigiada), Arquivo(PathBuf) }
/// O que o Windows preenche enquanto a espera corre: não pode mudar de lugar nem sumir antes dela acabar.
struct Pedido { ov: OVERLAPPED, buf: [u32; 2048], alca: HANDLE, tipo: Tipo, vivo: bool }

pub struct Vigia {
    parar: Arc<Parar>,
    pedidos: HashMap<usize, *mut Pedido>,
    proximo: usize,
    alvos: Vec<String>,
    completo: bool,
    erros: u8,
    /// O último aviso que não interessava, e quantos vieram colados.
    ruido: (Option<Instant>, u32),
    /// Mudou o conteúdo destes (caminho em minúsculas).
    sujos: HashSet<String>,
    /// Dos sujos, os que a pasta avisou: quem os gravava os fechou.
    fechados: HashSet<String>,
    /// Nasceu, sumiu ou trocou de nome alguma coisa que interessa: vale listar de novo.
    arvore: bool,
    /// O Windows não coube com os avisos: qualquer um pode ter mudado.
    tudo: bool,
}

impl Vigia {
    pub fn novo(parar: Arc<Parar>) -> Self {
        let completo = !parar.porta.is_invalid();
        Self { parar, pedidos: HashMap::new(), proximo: 0, alvos: Vec::new(), completo, erros: 0, ruido: (None, 0), sujos: HashSet::new(), fechados: HashSet::new(), arvore: false, tudo: false }
    }

    /// O Windows avisa de todos os lugares pedidos. `false`: algum fica por conta do relógio.
    pub fn completo(&self) -> bool { self.completo }
    pub fn sujo(&self, p: &Path) -> bool { self.tudo || self.sujos.contains(&chave(p)) }
    pub fn listar(&self) -> bool { self.arvore }
    /// O que já foi visto deixa de contar.
    pub fn esquecer(&mut self) { self.sujos.clear(); self.fechados.clear(); self.arvore = false; self.tudo = false; }

    /// Troca os lugares vigiados. DEPOIS disto se lê os arquivos: o que mudar entre uma coisa e
    /// outra já vira aviso.
    pub fn pastas(&mut self, lugares: &[Lugar]) {
        self.alvos = lugares.iter().map(|l| chave(&l.pasta)).collect();
        self.completo = !self.parar.porta.is_invalid() && self.erros < 5;
        if !self.completo { return; }
        let mut antes = None;
        // Uma pasta pode nascer enquanto se arma a de cima: confere até não mudar mais.
        for _ in 0..4 {
            let Some(quero) = resolver(lugares) else { self.completo = false; break };
            if antes.as_ref() == Some(&quero) { return; }
            let velhos: Vec<usize> = self.pedidos.iter().filter(|(_, p)| unsafe { (***p).vivo && matches!(&(***p).tipo, Tipo::Pasta(d, v) if quero.get(&chave(d)).map(|q| &q.1) != Some(v)) }).map(|(k, _)| *k).collect();
            let tem: HashSet<String> = self.pedidos.iter().filter(|(k, p)| unsafe { (***p).vivo && !velhos.contains(k) }).filter_map(|(_, p)| match unsafe { &(**p).tipo } { Tipo::Pasta(d, _) => Some(chave(d)), _ => None }).collect();
            for (_, (dir, v)) in quero.iter().filter(|(k, _)| !tem.contains(*k)) {
                self.completo &= self.abrir(Tipo::Pasta(dir.clone(), v.clone()));
            }
            // A nova já vale quando a velha sai.
            for k in velhos { self.largar(k); }
            antes = Some(quero);
        }
    }

    /// Pede ao NTFS que avise a próxima escrita neste arquivo. `false`: ele não deu.
    pub fn segurar(&mut self, p: &Path) -> bool {
        self.seguro(p) || (!self.parar.porta.is_invalid() && !na_rede(p) && self.abrir(Tipo::Arquivo(p.to_path_buf())))
    }
    pub fn seguro(&self, p: &Path) -> bool { self.do_arquivo(&chave(p)).is_some() }
    pub fn soltar(&mut self, p: &str) { if let Some(k) = self.do_arquivo(p) { self.largar(k); } }
    /// Alguém mais está com este arquivo aberto? A alça do oplock, só de atributos, não conta. O Windows
    /// percorre as alças de todos os processos (uns 14 ms, medido): não é para toda hora.
    fn aberto_por_alguem(&self, c: &str) -> bool {
        #[link(name = "ntdll")]
        extern "system" { fn NtQueryInformationFile(h: HANDLE, estado: *mut [usize; 2], em: *mut usize, tam: u32, classe: u32) -> i32; }
        const QUEM_USA: u32 = 47; // FileProcessIdsUsingFileInformation
        let Some(p) = self.do_arquivo(c).and_then(|k| self.pedidos.get(&k)) else { return false };
        let (mut estado, mut quem) = ([0usize; 2], [0usize; 64]);
        let r = unsafe { NtQueryInformationFile((**p).alca, &mut estado, quem.as_mut_ptr(), std::mem::size_of_val(&quem) as u32, QUEM_USA) };
        // Mais gente do que cabe também é alguém. Não deu para saber: solta, que é o que nunca estorva.
        r as u32 == 0xC000_0004 || r as u32 == 0x8000_0005 || (r >= 0 && quem[0] as u32 > 0)
    }
    fn do_arquivo(&self, c: &str) -> Option<usize> {
        self.pedidos.iter().find(|(_, p)| unsafe { (***p).vivo && matches!(&(***p).tipo, Tipo::Arquivo(a) if chave(a) == c) }).map(|(k, _)| *k)
    }

    fn abrir(&mut self, tipo: Tipo) -> bool {
        let (caminho, acesso, jeito) = match &tipo {
            Tipo::Pasta(d, _) => (largo(d), FILE_LIST_DIRECTORY.0, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED),
            Tipo::Arquivo(a) => (largo(a), FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0, FILE_FLAG_OVERLAPPED),
        };
        unsafe {
            let Ok(alca) = CreateFileW(PCWSTR(caminho.as_ptr()), acesso, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, jeito, None) else { return false };
            self.proximo += 1;
            let k = self.proximo;
            if CreateIoCompletionPort(alca, self.parar.porta, k, 1).is_err() { let _ = CloseHandle(alca); return false; }
            let p = Box::into_raw(Box::new(Pedido { ov: OVERLAPPED::default(), buf: [0; 2048], alca, tipo, vivo: true }));
            if !armar(p) { let _ = CloseHandle(alca); drop(Box::from_raw(p)); return false; }
            self.pedidos.insert(k, p);
        }
        true
    }

    /// Fecha a alça; a memória só vai quando o Windows disser que largou dela.
    fn largar(&mut self, k: usize) {
        let Some(&p) = self.pedidos.get(&k) else { return };
        unsafe {
            if !(*p).vivo { return; }
            (*p).vivo = false;
            let _ = CancelIoEx((*p).alca, None);
            let _ = CloseHandle((*p).alca);
        }
    }
    fn apagar(&mut self, k: usize) { if let Some(p) = self.pedidos.remove(&k) { unsafe { drop(Box::from_raw(p)); } } }

    /// Dorme até mudar algo que interessa ou até o prazo. `true`: mudou, ou pediram para parar.
    pub fn esperar(&mut self, prazo: Option<Duration>) -> bool {
        let ate = prazo.map(|p| Instant::now() + p);
        loop {
            // Para cima: acordar antes da hora daria uma volta à toa.
            let falta = ate.map_or(u32::MAX, |a| a.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000).min(u32::MAX as u128 - 1) as u32);
            match self.proximo_aviso(falta) {
                None => return false,
                Some(false) => {
                    /* A pasta do jogo gravando sem parar coisa que não interessa: junta os avisos. SÓ DEPOIS DE
                     * VÁRIOS: gravar ao lado e renomear já dá três ou quatro antes do que interessa. */
                    let colado = self.ruido.0.replace(Instant::now()).is_some_and(|r| r.elapsed() < Duration::from_millis(20));
                    self.ruido.1 = if colado { self.ruido.1 + 1 } else { 0 };
                    if self.ruido.1 > 8 { std::thread::sleep(Duration::from_millis(15)); }
                }
                Some(true) => {
                    while self.proximo_aviso(0).is_some() {}
                    return true;
                }
            }
        }
    }

    /// Junta o que chegar neste tempo. `false`: pediram para parar.
    pub fn juntar(&mut self, quanto: Duration) -> bool {
        let ate = Instant::now() + quanto;
        while let Some(falta) = ate.checked_duration_since(Instant::now()).filter(|f| !f.is_zero()) {
            if self.parar.parou() { return false; }
            if self.proximo_aviso(falta.as_micros().div_ceil(1000) as u32).is_none() { break; }
        }
        !self.parar.parou()
    }

    fn proximo_aviso(&mut self, ms: u32) -> Option<bool> {
        if self.parar.porta.is_invalid() { std::thread::sleep(Duration::from_millis(ms.min(RELOGIO.as_millis() as u32) as u64)); return None; }
        let (mut bytes, mut k, mut ov) = (0u32, 0usize, std::ptr::null_mut::<OVERLAPPED>());
        let deu = unsafe { GetQueuedCompletionStatus(self.parar.porta, &mut bytes, &mut k, &mut ov, ms) }.is_ok();
        if ov.is_null() { return deu.then_some(true); }
        Some(self.tratar(k, bytes, deu))
    }

    fn tratar(&mut self, k: usize, bytes: u32, deu: bool) -> bool {
        let Some(&p) = self.pedidos.get(&k) else { return false };
        unsafe {
            if !(*p).vivo { self.apagar(k); return false; }
            let (dir, v) = match &(*p).tipo {
                Tipo::Arquivo(a) => {
                    self.sujos.insert(chave(a));
                    if !deu || !armar(p) { self.largar(k); self.apagar(k); }
                    return true;
                }
                Tipo::Pasta(d, v) => (d.clone(), v.clone()),
            };
            // A pasta sumiu (ou o disco): quem chama resolve de novo, e aí vale a de cima.
            if !deu {
                self.erros = self.erros.saturating_add(1);
                self.largar(k); self.apagar(k);
                self.arvore = true;
                return true;
            }
            let lido = if bytes == 0 { Vec::new() } else { mudancas(&(*p).buf, bytes as usize) };
            if !armar(p) { self.erros = self.erros.saturating_add(1); self.largar(k); self.apagar(k); self.arvore = true; return true; }
            if bytes == 0 { self.tudo = true; self.arvore = true; return true; }
            let mut serve = false;
            for (acao, nome) in lido { serve |= self.uma(&dir, &v, acao, &nome); }
            serve
        }
    }

    fn uma(&mut self, dir: &Path, v: &Vigiada, acao: FILE_ACTION, nome: &str) -> bool {
        let inteiro = chave(&dir.join(nome));
        let so = inteiro.rsplit('\\').next().unwrap_or_default();
        // Um nome curto (`ACHIEV~1.INI`) não diz qual é.
        let curto = so.contains('~');
        if v.arquivos && (curto || v.nomes.iter().any(|n| n.strip_prefix('*').map_or(*n == so, |fim| so.ends_with(fim)))) {
            self.tudo |= curto;
            self.arvore |= acao != FILE_ACTION_MODIFIED;
            // Com `*`, quem pede só quer saber que mexeu.
            if !v.nomes.contains(&"*") { self.sujos.insert(inteiro.clone()); self.fechados.insert(inteiro); }
            return true;
        }
        if acao == FILE_ACTION_MODIFIED { return false; }
        // Uma pasta no caminho de um lugar, ou uma que já pode ter nascido cheia (renomeada para cá).
        let caminho = self.alvos.iter().any(|a| a.strip_prefix(&inteiro).is_some_and(|r| r.is_empty() || r.starts_with('\\')));
        let cheia = v.fundo && matches!(acao, FILE_ACTION_ADDED | FILE_ACTION_RENAMED_NEW_NAME) && !so.contains('.');
        self.arvore |= caminho || cheia;
        caminho || cheia
    }
}

impl Drop for Vigia {
    fn drop(&mut self) {
        let todos: Vec<usize> = self.pedidos.keys().copied().collect();
        for k in todos { self.largar(k); }
        // O Windows ainda escreve na memória destes até dizer que largou.
        let ate = Instant::now() + Duration::from_secs(2);
        while !self.pedidos.is_empty() && Instant::now() < ate { let _ = self.proximo_aviso(50); }
        // O que não respondeu fica: perder 8 KB é melhor do que o Windows escrever em memória alheia.
        self.pedidos.clear();
    }
}

unsafe fn armar(p: *mut Pedido) -> bool {
    (*p).ov = OVERLAPPED::default();
    let r = match &(*p).tipo {
        Tipo::Pasta(_, v) => {
            let mut o_que = FILE_NOTIFY_CHANGE_DIR_NAME;
            if v.arquivos { o_que |= FILE_NOTIFY_CHANGE_FILE_NAME; }
            if v.grava { o_que |= FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE; }
            ReadDirectoryChangesW((*p).alca, (&raw mut (*p).buf).cast(), std::mem::size_of_val(&(*p).buf) as u32, v.fundo, o_que, None, Some(&raw mut (*p).ov), None)
        }
        Tipo::Arquivo(_) => {
            let pedido = REQUEST_OPLOCK_INPUT_BUFFER { StructureVersion: 1, StructureLength: std::mem::size_of::<REQUEST_OPLOCK_INPUT_BUFFER>() as u16, RequestedOplockLevel: OPLOCK_LEVEL_CACHE_READ, Flags: REQUEST_OPLOCK_INPUT_FLAG_REQUEST };
            DeviceIoControl((*p).alca, FSCTL_REQUEST_OPLOCK, Some((&raw const pedido).cast()), std::mem::size_of_val(&pedido) as u32, Some((&raw mut (*p).buf).cast()), std::mem::size_of::<REQUEST_OPLOCK_OUTPUT_BUFFER>() as u32, None, Some(&raw mut (*p).ov))
        }
    };
    r.is_ok() || GetLastError() == ERROR_IO_PENDING
}

/// (o que houve, nome) de cada aviso no pacote do Windows.
fn mudancas(buf: &[u32], bytes: usize) -> Vec<(FILE_ACTION, String)> {
    let b = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), bytes.min(buf.len() * 4)) };
    let n = |i: usize| b.get(i..i + 4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
    let (mut out, mut em) = (Vec::new(), 0usize);
    while let (Some(salto), Some(acao), Some(tam)) = (n(em), n(em + 4), n(em + 8)) {
        let Some(nome) = b.get(em + 12..em + 12 + tam as usize) else { break };
        out.push((FILE_ACTION(acao), String::from_utf16_lossy(&nome.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())));
        if salto == 0 { break; }
        em += salto as usize;
    }
    out
}

/// O Windows aceita vigiar pasta de rede, mas o aviso depende do outro lado: ali, o relógio.
fn na_rede(p: &Path) -> bool {
    match p.components().next() {
        Some(Component::Prefix(x)) => {
            let raiz = format!("{}\\", x.as_os_str().to_string_lossy());
            unsafe { GetDriveTypeW(PCWSTR(largo(Path::new(&raiz)).as_ptr())) == 4 }
        }
        _ => true,
    }
}

/// Que pastas de verdade vigiar para estes lugares. `None`: algum não dá.
fn resolver(lugares: &[Lugar]) -> Option<HashMap<String, (PathBuf, Vigiada)>> {
    let mut out: HashMap<String, (PathBuf, Vigiada)> = HashMap::new();
    for l in lugares {
        let existe = l.pasta.is_dir();
        let dir = if existe { l.pasta.as_path() } else { l.pasta.ancestors().skip(1).find(|d| d.is_dir())? };
        if na_rede(dir) { return None; }
        let (_, v) = out.entry(chave(dir)).or_insert_with(|| (dir.to_path_buf(), Vigiada { fundo: false, grava: false, arquivos: false, nomes: Vec::new() }));
        if existe {
            v.fundo |= l.fundo;
            v.grava |= l.grava;
            v.arquivos = true;
            for n in l.nomes { if !v.nomes.contains(n) { v.nomes.push(n); } }
        }
    }
    Some(out)
}

/* ------------------------------------------------------------------ */
/* O passo de quem vigia arquivos                                     */
/* ------------------------------------------------------------------ */

#[derive(Debug, PartialEq, Eq)]
pub enum Volta {
    Parou,
    /// Algo mudou; `listar`: pode haver arquivo novo.
    Mudou { listar: bool },
    /// Venceu o prazo pedido, ou é hora de tentar de novo o que não deu para ler.
    Prazo,
}

pub struct Ritmo {
    pub vigia: Vigia,
    parar: Arc<Parar>,
    marcas: HashMap<PathBuf, Option<Marca>>,
    relogio: Instant,
    /// Quantas vezes seguidas se tentou de novo, e quando é a próxima.
    tentou: u32,
    de_novo: Option<Instant>,
    ultima: Option<Instant>,
    respiro: Duration,
    /// A pasta avisou destes, que estão com o oplock: talvez quem os gravava os tenha fechado.
    duvida: HashSet<String>,
    perguntei: Option<Instant>,
}

impl Ritmo {
    pub fn novo(parar: Arc<Parar>) -> Self {
        Self { vigia: Vigia::novo(parar.clone()), parar, marcas: HashMap::new(), relogio: Instant::now() + RELOGIO, tentou: 0, de_novo: None, ultima: None, respiro: Duration::ZERO, duvida: HashSet::new(), perguntei: None }
    }

    /// Dorme até haver o que ler. `falta`: algum arquivo não pôde ser lido, e tenta-se de novo
    /// cada vez mais espaçado (2 ms até 1,5 s). `maximo`: volta neste tempo de qualquer jeito.
    pub fn esperar(&mut self, arquivos: &[PathBuf], falta: bool, maximo: Option<Duration>) -> Volta {
        self.vigia.esquecer();
        let agora = Instant::now();
        if !falta { self.tentou = 0; self.de_novo = None; }
        else if self.de_novo.is_none() { self.de_novo = Some(agora + Duration::from_millis(2 << self.tentou.min(10)).min(RELOGIO)); }
        let de_novo = self.de_novo;
        let maximo = maximo.map(|m| agora + m);
        loop {
            if self.parar.parou() { return Volta::Parou; }
            let relogio = (!arquivos.is_empty() || !self.vigia.completo()).then_some(self.relogio);
            let ate = [relogio, de_novo, maximo].into_iter().flatten().min();
            if self.vigia.esperar(ate.map(|a| a.saturating_duration_since(Instant::now()))) {
                if self.parar.parou() { return Volta::Parou; }
                (self.tentou, self.de_novo) = (0, None);
                self.respirar();
                self.conferir_escrita(arquivos);
                return Volta::Mudou { listar: self.vigia.arvore };
            }
            let agora = Instant::now();
            if relogio.is_some_and(|r| agora >= r) {
                self.relogio = agora + RELOGIO;
                if self.pelo_relogio(arquivos) || !self.vigia.completo() { return Volta::Mudou { listar: !self.vigia.completo() }; }
            }
            if de_novo.is_some_and(|d| agora >= d) { self.tentou += 1; self.de_novo = None; return Volta::Prazo; }
            if maximo.is_some_and(|m| agora >= m) { return Volta::Prazo; }
        }
    }

    /// Quem grava sem parar (as estatísticas do jogo no mesmo arquivo) não pode virar uma leitura
    /// por gravação: seguidas, elas se juntam, até duas por segundo. A primeira passa na hora.
    fn respirar(&mut self) {
        let perto;
        (perto, self.respiro) = respiro(self.ultima, self.respiro, Duration::from_millis(500));
        if perto { self.vigia.juntar(self.respiro); }
        self.ultima = Some(Instant::now());
    }

    /// Quem foi fechado volta a ser avisado pela pasta. A PASTA AVISAR NÃO PROVA QUE FECHOU: a nossa
    /// própria leitura, ao terminar, já faz o Windows acertar a data e o tamanho dele e avisar.
    fn tirar_duvida(&mut self) {
        if self.duvida.is_empty() || self.perguntei.is_some_and(|q| q.elapsed() < RELOGIO) { return; }
        for c in std::mem::take(&mut self.duvida) {
            if !self.vigia.aberto_por_alguem(&c) { self.vigia.soltar(&c); }
        }
        self.perguntei = Some(Instant::now());
    }

    /// O oplock avisa ANTES de a escrita entrar: espera ela aparecer.
    fn conferir_escrita(&mut self, arquivos: &[PathBuf]) {
        for p in arquivos {
            if !self.vigia.sujo(p) { continue; }
            let c = chave(p);
            if self.vigia.fechados.contains(&c) && self.vigia.seguro(p) { self.duvida.insert(c); }
            let antes = self.marcas.get(p).copied().flatten();
            let mut agora = marca(p);
            for ms in [0, 1, 2, 4, 8, 15, 30, 60] {
                if agora != antes || !self.vigia.seguro(p) { break; }
                std::thread::sleep(Duration::from_millis(ms));
                agora = marca(p);
            }
            self.marcas.insert(p.clone(), agora);
        }
        self.tirar_duvida();
    }

    /// O que mudou sem a pasta avisar: alguém o mantém aberto, e daqui em diante o NTFS avisa.
    fn pelo_relogio(&mut self, arquivos: &[PathBuf]) -> bool {
        self.tirar_duvida();
        let mut mudou = false;
        for p in arquivos {
            let agora = marca(p);
            match self.marcas.insert(p.clone(), agora) {
                // A primeira vez dele aqui: pode ter mudado entre a leitura e agora.
                None => { self.vigia.sujos.insert(chave(p)); mudou = true; }
                Some(antes) if antes != agora => {
                    self.vigia.sujos.insert(chave(p));
                    if agora.is_some() && self.vigia.completo() { self.vigia.segurar(p); }
                    mudou = true;
                }
                _ => {}
            }
        }
        mudou
    }
}

/// Quanto juntar antes de ler, vindo logo depois da leitura `ultima`: dobra a cada uma, até `teto`.
fn respiro(ultima: Option<Instant>, antes: Duration, teto: Duration) -> (bool, Duration) {
    let perto = ultima.is_some_and(|u| u.elapsed() < (antes * 2).max(Duration::from_millis(150)));
    (perto, if perto { (antes * 2).clamp(Duration::from_millis(4), teto) } else { Duration::ZERO })
}

/// O registro que um emulador mantém aberto e só faz crescer.
pub struct Log { vigia: Vigia, parar: Arc<Parar>, caminho: PathBuf, ultima: Option<Instant>, respiro: Duration }

impl Log {
    /// `nomes`: só o nome dele, em minúsculas (`*.log`, por exemplo).
    pub fn novo(parar: Arc<Parar>, caminho: PathBuf) -> Self {
        let mut vigia = Vigia::novo(parar.clone());
        vigia.pastas(&[Self::lugar(&caminho)]);
        Self { vigia, parar, caminho, ultima: None, respiro: Duration::ZERO }
    }
    fn lugar(caminho: &Path) -> Lugar {
        Lugar { pasta: caminho.parent().unwrap_or(caminho).to_path_buf(), fundo: false, grava: false, nomes: &["duckstation.log", "emulog.txt", "retroarch.log"] }
    }

    /// Dorme até o tamanho não ser mais `lido`. `None`: pediram para parar.
    pub fn esperar(&mut self, lido: u64) -> Option<u64> {
        let mut passo = 0u32;
        loop {
            if self.parar.parou() { return None; }
            if self.vigia.arvore {
                // Trocado por outro: a alça ficou no velho.
                self.vigia.soltar(&chave(&self.caminho));
                self.vigia.pastas(&[Self::lugar(&self.caminho)]);
            }
            self.vigia.esquecer();
            // Primeiro o pedido, depois o tamanho: o que entrar no meio já desfaz o oplock.
            let segura = self.vigia.segurar(&self.caminho);
            let tamanho = marca(&self.caminho).map(|m| m.1);
            if let Some(n) = tamanho.filter(|n| *n != lido) {
                // O emulador que escreve sem parar: as linhas se juntam, até quatro leituras por segundo.
                let (perto, quanto) = respiro(self.ultima, self.respiro, Duration::from_millis(250));
                self.respiro = quanto;
                if perto && !self.vigia.juntar(quanto) { return None; }
                self.ultima = Some(Instant::now());
                return Some(if perto { marca(&self.caminho).map_or(n, |m| m.1) } else { n });
            }
            let prazo = match (segura, passo) {
                // Avisado antes de a escrita entrar: olha de perto por um instante.
                (true, 1..=9) => Duration::from_millis(1 << passo),
                (true, _) => FOLGA_DO_LOG,
                (false, _) if tamanho.is_none() && self.vigia.completo() => FOLGA_DO_LOG,
                _ => RELOGIO_DO_LOG,
            };
            passo = if self.vigia.esperar(Some(prazo)) { 1 } else if (1..=9).contains(&passo) { passo + 1 } else { 0 };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, SeekFrom, Write};

    fn temp(nome: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("matrix-vigia-{}-{nome}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
    fn lugar(pasta: PathBuf) -> Lugar { Lugar { pasta, fundo: true, grava: true, nomes: &["conquistas.ini"] } }
    const JA: Option<Duration> = Some(Duration::from_millis(1000));
    const NADA: Option<Duration> = Some(Duration::from_millis(250));

    #[test]
    fn a_pasta_que_so_nasce_depois_avisa() {
        let d = temp("nasce");
        let f = d.join("a/b/700/conquistas.ini");
        let onde = [lugar(d.join("a/b"))];
        let mut v = Vigia::novo(Parar::novo());
        v.pastas(&onde);
        assert!(v.completo());
        // Uma pasta que não leva a lugar nenhum não acorda ninguém.
        std::fs::create_dir(d.join("outra")).unwrap();
        assert!(!v.esperar(NADA));
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "1").unwrap();
        let ate = Instant::now() + Duration::from_secs(3);
        // Cada nível que nasce é um aviso; a cada um, vigia-se mais perto e lista-se de novo.
        while !f.is_file() || !v.pedidos.values().any(|p| unsafe { matches!(&(**p).tipo, Tipo::Pasta(d, _) if chave(d).ends_with("a\\b")) }) {
            assert!(Instant::now() < ate, "não chegou à pasta");
            if v.esperar(JA) { assert!(v.listar()); v.pastas(&onde); v.esquecer(); }
        }
        while v.esperar(NADA) { v.esquecer(); }
        std::fs::write(&f, "22").unwrap();
        assert!(v.esperar(JA) && v.sujo(&f));
        // Apagada e nascida de novo.
        v.esquecer();
        std::fs::remove_dir_all(d.join("a")).unwrap();
        assert!(v.esperar(JA) && v.listar());
        v.pastas(&onde);
        while v.esperar(NADA) { v.pastas(&onde); v.esquecer(); }
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        assert!(v.esperar(JA) && v.listar());
        drop(v);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Vigiar não pode atrapalhar o jogo: nenhum jeito de trocar o arquivo falha.
    #[test]
    fn quem_grava_nao_e_estorvado() {
        #[link(name = "kernel32")]
        extern "system" { fn MoveFileExW(de: *const u16, para: *const u16, jeito: u32) -> i32; }
        let d = temp("estorvo");
        let (f, t) = (d.join("conquistas.ini"), d.join("novo.tmp"));
        std::fs::write(&f, "1").unwrap();
        let mut r = Ritmo::novo(Parar::novo());
        r.vigia.pastas(&[lugar(d.clone())]);
        for n in 0..3 {
            std::fs::write(&t, format!("troca {n}")).unwrap();
            assert_ne!(unsafe { MoveFileExW(largo(&t).as_ptr(), largo(&f).as_ptr(), 1) }, 0, "MoveFileEx por cima");
            assert_eq!(r.esperar(&[f.clone()], false, JA), Volta::Mudou { listar: true });
            assert!(r.vigia.sujo(&f) && !r.vigia.seguro(&f), "fechado: não se segura");
        }
        // Só para ele, nem leitura: o oplock não entra no compartilhamento.
        use std::os::windows::fs::OpenOptionsExt;
        assert!(r.vigia.segurar(&f));
        std::fs::OpenOptions::new().write(true).share_mode(0).open(&f).unwrap().write_all(b"so meu").unwrap();
        assert!(r.vigia.esperar(JA));
        std::fs::remove_file(&f).unwrap();
        assert!(!f.exists());
        drop(r);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Quem mantém o arquivo aberto não faz a pasta avisar: o relógio acha uma vez, e daí em diante
    /// é o NTFS. Ao fechar, a alça vai embora.
    #[test]
    fn o_arquivo_mantido_aberto_passa_para_o_oplock() {
        let d = temp("aberto");
        let f = d.join("conquistas.ini");
        std::fs::write(&f, "0").unwrap();
        let arquivos = [f.clone()];
        let mut r = Ritmo::novo(Parar::novo());
        r.vigia.pastas(&[lugar(d.clone())]);
        // A primeira olhada do relógio só anota.
        assert_eq!(r.esperar(&arquivos, false, Some(Duration::from_secs(3))), Volta::Mudou { listar: false });
        let mut a = std::fs::OpenOptions::new().append(true).open(&f).unwrap();
        a.write_all(b"1").unwrap();
        assert_eq!(r.esperar(&arquivos, false, Some(Duration::from_secs(3))), Volta::Mudou { listar: false });
        assert!(r.vigia.sujo(&f) && r.vigia.seguro(&f));
        let mut piores = Duration::ZERO;
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(150));
            let t = Instant::now();
            a.write_all(b"2").unwrap();
            assert_eq!(r.esperar(&arquivos, false, Some(Duration::from_secs(3))), Volta::Mudou { listar: false });
            assert!(r.vigia.sujo(&f));
            piores = piores.max(t.elapsed());
            // Ler também faz a pasta avisar, e isso não é o jogo fechando o arquivo.
            assert!(std::fs::read(&f).unwrap().ends_with(b"2"));
            while r.esperar(&arquivos, false, Some(Duration::from_millis(60))) != Volta::Prazo {}
            assert!(r.vigia.seguro(&f));
        }
        assert!(piores < Duration::from_millis(400), "{piores:?}: veio do relógio, não do NTFS");
        drop(a);
        // Fechar nem sempre faz a pasta avisar: o que se exige é a alça ir embora, com aviso ou sem.
        let fechou = Instant::now();
        while r.vigia.seguro(&f) {
            assert!(fechou.elapsed() < Duration::from_secs(8), "fechou e não soltou");
            r.esperar(&arquivos, false, Some(Duration::from_millis(100)));
        }
        drop(r);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn o_registro_cresce_encolhe_e_e_trocado() {
        let d = temp("log");
        let f = d.join("logs/emulog.txt");
        let parar = Parar::novo();
        let mut l = Log::novo(parar.clone(), f.clone());
        let escritor = {
            let f = f.clone();
            std::thread::spawn(move || {
                let pausa = || std::thread::sleep(Duration::from_millis(120));
                pausa();
                std::fs::create_dir_all(f.parent().unwrap()).unwrap();
                let mut a = std::fs::File::create(&f).unwrap();
                for _ in 0..3 { pausa(); a.write_all(b"0123456789").unwrap(); }
                pausa();
                // O emulador reabriu: esvazia o mesmo arquivo.
                a.set_len(0).unwrap(); a.seek(SeekFrom::Start(0)).unwrap();
                pausa();
                a.write_all(b"abc").unwrap();
                drop(a);
                pausa();
                std::fs::remove_file(&f).unwrap();
                pausa();
                let mut b = std::fs::File::create(&f).unwrap();
                pausa();
                b.write_all(b"outro arquivo").unwrap();
                pausa();
            })
        };
        let t = Instant::now();
        let (mut lido, mut vistos) = (0, Vec::new());
        while lido != 13 { lido = l.esperar(lido).unwrap(); vistos.push(lido); assert!(t.elapsed() < Duration::from_secs(8), "{vistos:?}"); }
        assert!([10, 20, 30, 0, 3].iter().all(|n| vistos.contains(n)), "{vistos:?}");
        assert!(t.elapsed() < Duration::from_millis(2500), "{:?}", t.elapsed());
        escritor.join().unwrap();
        let outro = parar.clone();
        std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(80)); outro.parar(); });
        let t = Instant::now();
        assert_eq!(l.esperar(13), None);
        assert!(t.elapsed() < Duration::from_millis(400), "parar acorda na hora");
        drop(l);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn o_que_nao_interessa_nao_acorda_e_quem_grava_sem_parar_nao_toma_o_processador() {
        let d = temp("ruido");
        let f = d.join("conquistas.ini");
        std::fs::write(&f, "0").unwrap();
        let mut r = Ritmo::novo(Parar::novo());
        r.vigia.pastas(&[lugar(d.clone())]);
        for i in 0..50 { std::fs::write(d.join(format!("cache{i}.bin")), "x").unwrap(); }
        assert!(!r.vigia.esperar(NADA));
        let (para, g) = (Arc::new(AtomicBool::new(false)), f.clone());
        let p = para.clone();
        let jogo = std::thread::spawn(move || while !p.load(Ordering::Relaxed) { std::fs::write(&g, "estatística").unwrap(); std::thread::sleep(Duration::from_millis(5)); });
        let t = Instant::now();
        let mut voltas = 0;
        while t.elapsed() < Duration::from_secs(3) { assert!(matches!(r.esperar(&[f.clone()], false, JA), Volta::Mudou { .. })); voltas += 1; }
        para.store(true, Ordering::Relaxed);
        jogo.join().unwrap();
        assert!((5..20).contains(&voltas), "{voltas} leituras em 3 s");
        drop(r);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_chave_do_registro_acorda_a_mesma_espera() {
        let nome: Vec<u16> = format!("Software\\matrix-teste-vigia-{}", std::process::id()).encode_utf16().chain([0]).collect();
        let nome = PCWSTR(nome.as_ptr());
        unsafe {
            let mut k = HKEY::default();
            RegCreateKeyW(HKEY_CURRENT_USER, nome, &mut k).ok().unwrap();
            let parar = Parar::novo();
            let mut v = Vigia::novo(parar.clone());
            let mut c = Chave::nova(parar.clone(), nome).unwrap();
            for n in 0..3u32 {
                assert!(c.armar());
                assert!(!v.esperar(Some(Duration::from_millis(60))));
                RegSetValueExW(k, windows::core::w!("pid"), 0, REG_DWORD, Some(&n.to_le_bytes())).ok().unwrap();
                assert!(v.esperar(JA) && !parar.parou());
            }
            drop(c);
            let _ = RegCloseKey(k);
            RegDeleteKeyW(HKEY_CURRENT_USER, nome).ok().unwrap();
            assert!(Chave::nova(parar, nome).is_none());
        }
    }

    #[test]
    fn fechar_acorda_a_espera_e_larga_a_pasta() {
        let d = temp("fechar");
        let parar = Parar::novo();
        let (p, e) = (parar.clone(), d.clone());
        let vigia = std::thread::spawn(move || {
            let mut r = Ritmo::novo(p);
            r.vigia.pastas(&[lugar(e.clone()), lugar(e.join("falta"))]);
            r.esperar(&[], false, None)
        });
        std::thread::sleep(Duration::from_millis(100));
        let t = Instant::now();
        parar.parar();
        assert_eq!(vigia.join().unwrap(), Volta::Parou);
        assert!(t.elapsed() < Duration::from_millis(400));
        let outro = d.with_extension("outro");
        std::fs::rename(&d, &outro).unwrap();
        std::fs::remove_dir_all(&outro).unwrap();
    }

    #[test]
    fn o_que_nao_deu_para_ler_e_tentado_cada_vez_mais_espacado() {
        let mut r = Ritmo::novo(Parar::novo());
        for n in 0..6 {
            let t = Instant::now();
            assert_eq!(r.esperar(&[], true, None), Volta::Prazo);
            assert!(t.elapsed() >= Duration::from_millis(2 << n), "{:?} na tentativa {n}", t.elapsed());
        }
        assert_eq!(r.tentou, 6);
        r.esperar(&[], false, Some(Duration::from_millis(1)));
        assert_eq!(r.tentou, 0);
    }
}

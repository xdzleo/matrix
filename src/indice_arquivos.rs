//! ACHAR QUALQUER ARQUIVO DO PC ENQUANTO SE DIGITA, sem o indexador do Windows: a MFT de cada
//! volume NTFS, lida uma vez, e o diário de mudanças que o próprio NTFS já escreve.
//!
//! SÓ LEITURA. O diário não é criado, apagado nem redimensionado; um volume sem ele é percorrido
//! pasta por pasta, em prioridade de fundo. Abrir o volume pede administrador, que o Matrix já é
//! (ver `elevacao`); sem isso, só a pasta da pessoa é percorrida. Nunca há aviso do Windows.
//!
//! FECHADA A BUSCA, NADA FICA NA MEMÓRIA. O índice mora num arquivo (`indice_base`), que se abre na
//! primeira letra e se solta quando o menu fecha. Entre uma busca e outra, uma thread dorme no
//! kernel e acorda só quando o diário já andou um bom pedaço (ele tem fim, e o que passa se perde):
//! anota o que mudou num registro ao lado do índice, e volta a dormir.
//!
//! COM JOGO ABERTO nada é montado, e a thread espera mais antes de acordar. Uma montagem que estava no
//! meio é largada, com a memória dela, e recomeça depois do jogo.
//!
//! OS NOMES DOS ARQUIVOS SÃO DA PESSOA: o índice só abre para administradores, sai do disco quando
//! ela desliga a opção, e nenhum nome vai para registro nenhum.
//!
//! PARA AS OUTRAS PARTES: `buscar(texto, limite)` e `tamanho_da_pasta(caminho)`, que esperam a
//! resposta; quem desenha usa `abrir`, `procurar` e `fechar`, que não esperam.
pub use crate::indice_base::Achado;
use crate::indice_base::{self as base, Cabeca, Consulta, Evento, Mapa, Obra, Volume};
use std::collections::HashMap;
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::*;

/// Quantos resultados o menu mostra.
pub const NO_MENU: usize = 60;
/// O registro ao lado do índice passou disto: hora de juntar os dois.
const REGISTRO_CHEIO: u64 = 8 << 20;
/// Um volume sem diário é percorrido de novo depois disto, e só se alguém for buscar.
const VELHO: u64 = 3600;
/// O Matrix acabou de abrir: a primeira leitura espera ele e o login se acalmarem.
const CALMA: Duration = Duration::from_secs(90);

/* ---------------- o que as threads dividem ---------------- */

static LIGADO: AtomicBool = AtomicBool::new(false);
static JOGO: AtomicBool = AtomicBool::new(false);
/// Quantos estão com a busca aberta.
static ABERTAS: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
struct Quadro {
    /// Os volumes à mão, com a busca aberta.
    volumes: Vec<Arc<RwLock<Volume>>>,
    /// Todos os que existem já foram abertos (ou não têm índice ainda).
    pronto: bool,
    /// Muda a cada vez que o que se acha pode ser outro.
    geracao: u64,
    /// Quantos volumes ainda estão na primeira leitura.
    montando: usize,
    pedido: Option<(String, fn())>,
    resposta: Option<(String, Vec<Achado>)>,
    /// A thread da busca existe?
    buscando: bool,
}
static QUADRO: Mutex<Quadro> = Mutex::new(Quadro { volumes: Vec::new(), pronto: false, geracao: 0, montando: 0, pedido: None, resposta: None, buscando: false });
static MUDOU: Condvar = Condvar::new();
/// O pedido de agora já não é o que está sendo procurado.
static PARAR: AtomicBool = AtomicBool::new(false);
/// A thread dona, enquanto existe.
static DONA: Mutex<Option<std::thread::JoinHandle<()>>> = Mutex::new(None);

fn quadro() -> MutexGuard<'static, Quadro> {
    QUADRO.lock().unwrap_or_else(|e| e.into_inner())
}

/// Acorda a thread dona: algo do que ela olha mudou.
fn chamar() {
    unsafe {
        let _ = SetEvent(sino());
    }
}
fn sino() -> HANDLE {
    static SINO: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    HANDLE(*SINO.get_or_init(|| unsafe { CreateEventW(None, false, false, None) }.map_or(0, |h| h.0 as usize)) as *mut _)
}

fn agora() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/* ---------------- para o resto do Matrix ---------------- */

/// A opção das Configurações. Pode ser chamada a cada volta: só a mudança custa algo. Desligada, os
/// índices saem do disco.
pub fn ligar(sim: bool) {
    static PRIMEIRA: AtomicBool = AtomicBool::new(true);
    let primeira = PRIMEIRA.swap(false, AcqRel);
    if LIGADO.swap(sim, AcqRel) == sim {
        if primeira && !sim {
            // Fechado (ou caído) antes de a thread apagar tudo, da vez em que se desligou.
            apagar();
        }
        return;
    }
    let mut dona = DONA.lock().unwrap_or_else(|e| e.into_inner());
    if sim {
        // Ligou logo depois de desligar: a de antes ainda pode estar saindo.
        let antes = dona.take();
        *dona = std::thread::Builder::new().name("matrix-indice".into()).spawn(move || {
            antes.map(std::thread::JoinHandle::join);
            unsafe { cuidar() }
        }).ok();
    } else {
        chamar();
        MUDOU.notify_all();
    }
}

pub fn ligado() -> bool {
    LIGADO.load(Acquire)
}

/// Há um jogo aberto? Pode ser chamada a cada volta.
pub fn com_jogo(sim: bool) {
    if JOGO.swap(sim, AcqRel) != sim && ligado() {
        let _q = quadro();
        MUDOU.notify_all();
        chamar();
    }
}

/// Vem busca por aí: o índice é aberto. Cada `abrir` pede um `fechar`.
pub fn abrir() {
    if ABERTAS.fetch_add(1, AcqRel) == 0 {
        chamar();
    }
}

/// Ninguém mais busca: o índice sai da memória.
pub fn fechar() {
    if ABERTAS.fetch_sub(1, AcqRel) == 1 {
        PARAR.store(true, Release);
        let mut q = quadro();
        (q.pedido, q.resposta) = (None, None);
        MUDOU.notify_all();
        drop(q);
        chamar();
    }
}

/// Procura noutra thread. `aviso` é chamado dela quando há resposta nova, e de novo se um arquivo
/// que combina aparecer ou sumir enquanto a busca está aberta.
pub fn procurar(texto: &str, aviso: fn()) {
    let mut q = quadro();
    q.pedido = Some((texto.to_string(), aviso));
    q.geracao += 1;
    PARAR.store(true, Release);
    if !q.buscando {
        q.buscando = std::thread::Builder::new().name("matrix-busca".into()).spawn(responder).is_ok();
    }
    MUDOU.notify_all();
}

/// A última resposta e o texto a que ela responde.
pub fn resposta() -> Option<(String, Vec<Achado>)> {
    quadro().resposta.clone()
}

/// A primeira leitura dos discos ainda não acabou?
pub fn montando() -> bool {
    quadro().montando > 0
}

/// O resultado ainda combina com o que se digitou agora?
pub fn combina(texto: &str, nome: &str) -> bool {
    Consulta::nova(texto).is_some_and(|q| q.nota(nome.as_bytes()).is_some())
}

/// Os arquivos e as pastas com estes pedaços no nome, o mais provável primeiro. Espera a resposta;
/// fora do menu aberto, isso inclui abrir o índice.
#[allow(dead_code)]
pub fn buscar(texto: &str, limite: usize) -> Vec<Achado> {
    let Some(c) = Consulta::nova(texto).filter(|_| ligado()) else { return Vec::new() };
    abrir();
    let ate = Instant::now() + Duration::from_secs(10);
    let mut q = quadro();
    while !q.pronto && Instant::now() < ate && ligado() {
        q = MUDOU.wait_timeout(q, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
    }
    let volumes = q.volumes.clone();
    drop(q);
    let r = nos_volumes(&volumes, &c, limite, &AtomicBool::new(false));
    drop(volumes);
    fechar();
    r
}

fn nos_volumes(volumes: &[Arc<RwLock<Volume>>], c: &Consulta, limite: usize, parar: &AtomicBool) -> Vec<Achado> {
    let presos: Vec<_> = volumes.iter().map(|v| v.read().unwrap_or_else(|e| e.into_inner())).collect();
    base::buscar(&presos.iter().map(|v| &**v).collect::<Vec<_>>(), c, limite, maos(), parar)
}

/// Metade do processador, no máximo: a outra é do jogo e do desenho.
fn maos() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8)
}

/// A thread da busca, enquanto ela está aberta.
fn responder() {
    base::devagar();
    let (mut feita, mut lendo) = (0, false);
    let mut q = quadro();
    loop {
        if ABERTAS.load(Acquire) == 0 {
            q.buscando = false;
            return;
        }
        let Some((texto, aviso)) = q.pedido.clone().filter(|_| q.geracao != feita && q.pronto) else {
            q = MUDOU.wait(q).unwrap_or_else(|e| e.into_inner());
            continue;
        };
        feita = q.geracao;
        PARAR.store(false, Release);
        let volumes = q.volumes.clone();
        drop(q);
        let achados = Consulta::nova(&texto).map_or(Vec::new(), |c| nos_volumes(&volumes, &c, NO_MENU, &PARAR));
        drop(volumes);
        q = quadro();
        if !PARAR.load(Acquire) && q.pedido.as_ref().is_some_and(|p| p.0 == texto) {
            let nova = (texto, achados);
            // O fim da primeira leitura também é notícia: o menu diz que ela está acontecendo.
            if std::mem::replace(&mut lendo, q.montando > 0) != (q.montando > 0) || q.resposta.as_ref() != Some(&nova) {
                q.resposta = Some(nova);
                drop(q);
                aviso();
                q = quadro();
            }
        }
    }
}

/* ---------------- o tamanho de uma pasta ---------------- */

/// O que há dentro de uma pasta, contando as de dentro.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(dead_code)]
pub struct Tamanho {
    pub bytes: u64,
    /// O que ela toma do disco: menos, num arquivo comprimido ou esparso.
    pub no_disco: u64,
    pub arquivos: u64,
    pub pastas: u64,
    /// Pastas que não se deixaram ler: o total é o que se viu.
    pub fechadas: u64,
}

/// Soma a pasta inteira, na hora. A MFT lida pelo diário não traz tamanho, e guardá-lo custaria um
/// arquivo aberto por mudança: quem responde é o próprio NTFS, que lista cada pasta já com o tamanho
/// de tudo. Um atalho de pasta (junção) não é seguido; um arquivo com dois nomes conta em cada um.
/// `None`: não é uma pasta, ou não se deixa ler.
#[allow(dead_code)]
pub fn tamanho_da_pasta(caminho: &Path) -> Option<Tamanho> { somar(caminho, false) }

/// Quanto a pasta ocupa de verdade, com a conta de `download::ocupado_em`: um arquivo comum vale o tamanho
/// dele, que já vem na listagem, e só do esparso, do comprimido e do que está na nuvem se pergunta quanto toma.
/// A listagem pode atrasar num arquivo que outro programa está gravando: para um download, use a outra.
pub fn ocupado_na_pasta(caminho: &Path) -> Option<u64> { somar(caminho, true).map(|t| t.no_disco) }

/// Um dos que a listagem não conta direito. `None`: é um atalho.
fn quanto_toma(pasta: &[u16], e: &Item) -> Option<u64> {
    use std::os::windows::ffi::OsStringExt;
    let mut v = [pasta, &[b'\\' as u16], e.nome].concat();
    if e.atalho {
        let tipo = std::fs::symlink_metadata(std::ffi::OsString::from_wide(&v)).ok()?.file_type();
        if !tipo.is_dir() && !tipo.is_file() { return None; }
        if tipo.is_dir() { return Some(0); }
    }
    v.push(0);
    let mut alto = 0u32;
    let baixo = unsafe { GetCompressedFileSizeW(PCWSTR(v.as_ptr()), Some(&mut alto)) };
    Some(if baixo == u32::MAX { e.bytes } else { u64::from(alto) << 32 | u64::from(baixo) })
}

fn somar(caminho: &Path, ocupado: bool) -> Option<Tamanho> {
    let raiz: Vec<u16> = longo(caminho);
    let fila = Mutex::new((vec![raiz.clone()], 0usize));
    let chegou = Condvar::new();
    let trabalho = || {
        let (mut t, mut buf) = (Tamanho::default(), vec![0u64; 8192]);
        let mut f = fila.lock().unwrap();
        loop {
            let Some(p) = f.0.pop() else {
                if f.1 == 0 {
                    chegou.notify_all();
                    return t;
                }
                f = chegou.wait(f).unwrap();
                continue;
            };
            f.1 += 1;
            drop(f);
            let mut filhas = Vec::new();
            let leu = listar(&p, &mut buf, |e| {
                if !e.pasta {
                    let toma = if !ocupado { e.no_disco }
                        // O arquivo que cabe no registro dele não toma espaço, e vale o tamanho como os outros.
                        else if e.atalho || e.menor || e.bytes >= 4096 && e.no_disco < e.bytes { quanto_toma(&p, &e).unwrap_or(0) }
                        else { e.bytes };
                    (t.bytes, t.no_disco, t.arquivos) = (t.bytes + e.bytes, t.no_disco + toma, t.arquivos + 1);
                } else {
                    t.pastas += 1;
                    if !e.atalho || ocupado && quanto_toma(&p, &e).is_some() {
                        filhas.push([&p[..], &[b'\\' as u16], e.nome].concat());
                    }
                }
            });
            t.fechadas += !leu as u64;
            f = fila.lock().unwrap();
            f.1 -= 1;
            f.0.append(&mut filhas);
            chegou.notify_all();
        }
    };
    if !listar(&raiz, &mut vec![0u64; 8192], |_| {}) {
        return None;
    }
    let partes: Vec<Tamanho> = std::thread::scope(|s| {
        let v: Vec<_> = (0..maos()).map(|_| s.spawn(|| { base::devagar(); trabalho() })).collect();
        v.into_iter().filter_map(|t| t.join().ok()).collect()
    });
    Some(partes.iter().fold(Tamanho::default(), |a, b| Tamanho { bytes: a.bytes + b.bytes, no_disco: a.no_disco + b.no_disco, arquivos: a.arquivos + b.arquivos, pastas: a.pastas + b.pastas, fechadas: a.fechadas + b.fechadas }))
}

struct Item<'a> {
    nome: &'a [u16],
    pasta: bool,
    atalho: bool,
    /// Esparso ou comprimido.
    menor: bool,
    bytes: u64,
    no_disco: u64,
}

fn longo(p: &Path) -> Vec<u16> {
    // Com o prefixo, o Windows não troca a barra comum pela dele.
    let p: Vec<u16> = p.as_os_str().encode_wide().map(|c| if c == b'/' as u16 { b'\\' as u16 } else { c }).collect();
    let sem_barra = p.len() - p.iter().rev().take_while(|c| **c == b'\\' as u16).count();
    let prefixo = if p.starts_with(&[b'\\' as u16; 2]) { "" } else { r"\\?\" };
    prefixo.encode_utf16().chain(p[..sem_barra].iter().copied()).collect()
}

/// O que há numa pasta, sem abrir arquivo nenhum: centenas por pergunta ao Windows.
fn listar(pasta: &[u16], buf: &mut [u64], mut f: impl FnMut(Item)) -> bool {
    let v: Vec<u16> = pasta.iter().copied().chain([b'\\' as u16, 0]).collect();
    unsafe {
        let Ok(h) = CreateFileW(PCWSTR(v.as_ptr()), FILE_LIST_DIRECTORY.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, None) else { return false };
        let h = Punho(h);
        let cabem = std::mem::size_of_val(buf);
        let mut leu = false;
        while GetFileInformationByHandleEx(h.0, FileFullDirectoryInfo, buf.as_mut_ptr().cast(), cabem as u32).is_ok() {
            leu = true;
            let mut em = 0usize;
            loop {
                const CABECA: usize = std::mem::offset_of!(FILE_FULL_DIR_INFO, FileName);
                if em + CABECA > cabem {
                    break;
                }
                let e = &*buf.as_ptr().cast::<u8>().add(em).cast::<FILE_FULL_DIR_INFO>();
                let n = (e.FileNameLength as usize).min(cabem - em - CABECA) / 2;
                let nome = std::slice::from_raw_parts(e.FileName.as_ptr(), n);
                if nome != [b'.' as u16] && nome != [b'.' as u16; 2] {
                    let tem = |a: FILE_FLAGS_AND_ATTRIBUTES| e.FileAttributes & a.0 != 0;
                    f(Item { nome, pasta: tem(FILE_ATTRIBUTE_DIRECTORY), atalho: tem(FILE_ATTRIBUTE_REPARSE_POINT), menor: tem(FILE_ATTRIBUTE_SPARSE_FILE) || tem(FILE_ATTRIBUTE_COMPRESSED), bytes: e.EndOfFile as u64, no_disco: e.AllocationSize as u64 });
                }
                if e.NextEntryOffset == 0 {
                    break;
                }
                em += e.NextEntryOffset as usize;
            }
        }
        // A pasta vazia de uma raiz não tem nem o ponto.
        leu || GetLastError() == ERROR_NO_MORE_FILES
    }
}

struct Punho(HANDLE);
unsafe impl Send for Punho {}
impl Drop for Punho {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/* ---------------- os volumes ---------------- */

#[derive(Clone, Debug, PartialEq)]
struct Disco {
    /// `C:`, ou a pasta da pessoa quando não há administrador.
    raiz: String,
    serie: u64,
    ntfs: bool,
    /// De dentro do PC. Num de fora, um punho aberto impediria tirá-lo com segurança, e olhar
    /// poderia acordá-lo.
    de_dentro: bool,
}

/// Os discos do PC, sem os de rede, os leitores de CD e os pendrives.
fn discos() -> Vec<Disco> {
    #[cfg(test)]
    if let Some(d) = tests::DISCOS.lock().unwrap().clone() {
        return d;
    }
    let mut v = Vec::new();
    let letras = unsafe { GetLogicalDrives() };
    for l in (0..26).filter(|i| letras >> i & 1 == 1).map(|i| (b'A' + i as u8) as char) {
        let raiz = format!("{l}:");
        let com_barra = HSTRING::from(format!("{raiz}\\"));
        unsafe {
            if GetDriveTypeW(&com_barra) != 3 {
                continue;
            }
            let (mut serie, mut tipo) = (0u32, [0u16; 16]);
            if GetVolumeInformationW(&com_barra, None, Some(&mut serie), None, None, Some(&mut tipo)).is_err() {
                continue;
            }
            v.push(Disco { serie: serie as u64 | (l as u64) << 32, ntfs: tipo.starts_with(&[78, 84, 70, 83, 0]), de_dentro: de_dentro(&raiz), raiz });
        }
    }
    if !v.is_empty() && v.iter().filter(|d| d.ntfs).all(|d| abrir_volume(&d.raiz).is_none()) {
        // Sem administrador, a MFT não se lê: fica o que é da pessoa, percorrido.
        v.retain(|d| !d.ntfs);
        if let Ok(p) = std::env::var("USERPROFILE") {
            v.insert(0, Disco { serie: 1 << 40, ntfs: false, de_dentro: true, raiz: p.trim_end_matches('\\').to_string() });
        }
    }
    v
}

fn de_dentro(raiz: &str) -> bool {
    unsafe {
        // Sem pedir leitura, qualquer um pode perguntar.
        let Ok(h) = CreateFileW(&HSTRING::from(format!(r"\\.\{raiz}")), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) else { return true };
        let h = Punho(h);
        let q = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceProperty, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
        let (mut r, mut n) = ([0u64; 128], 0);
        if DeviceIoControl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, Some((&q as *const STORAGE_PROPERTY_QUERY).cast()), std::mem::size_of_val(&q) as u32, Some(r.as_mut_ptr().cast()), 1024, Some(&mut n), None).is_err() {
            return true;
        }
        let bus = (*r.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>()).BusType;
        bus != BusTypeUsb && bus != BusType1394
    }
}

fn abrir_volume(raiz: &str) -> Option<Punho> {
    unsafe {
        CreateFileW(&HSTRING::from(format!(r"\\.\{raiz}")), GENERIC_READ.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None).ok().map(Punho)
    }
}

/// Uma pergunta ao volume, esperada até o fim.
unsafe fn perguntar<E, S: ?Sized>(h: HANDLE, o_que: u32, entra: Option<&E>, sai: &mut S) -> windows::core::Result<usize> {
    let ev = Punho(CreateEventW(None, true, false, None)?);
    let (mut ov, mut n) = (OVERLAPPED { hEvent: ev.0, ..Default::default() }, 0);
    let r = DeviceIoControl(h, o_que, entra.map(|e| (e as *const E).cast()), entra.map_or(0, |_| std::mem::size_of::<E>()) as u32, Some((sai as *mut S).cast()), std::mem::size_of_val(sai) as u32, None, Some(&mut ov));
    if let Err(e) = r {
        if e.code() != ERROR_IO_PENDING.to_hresult() {
            return Err(e);
        }
    }
    GetOverlappedResult(h, &ov, &mut n, true)?;
    Ok(n as usize)
}

fn diario(h: HANDLE) -> windows::core::Result<USN_JOURNAL_DATA_V0> {
    let mut d = USN_JOURNAL_DATA_V0::default();
    unsafe { perguntar(h, FSCTL_QUERY_USN_JOURNAL, None::<&u8>, &mut d) }.map(|_| d)
}

/// Os registros do NTFS num pedaço lido: `f(número, mãe, marcas, razão, nome)`.
fn registros(b: &[u64], n: usize, mut f: impl FnMut(u64, u64, u32, u32, &[u16])) {
    const CABECA: usize = std::mem::offset_of!(USN_RECORD_V2, FileName);
    let (base, n) = (b.as_ptr().cast::<u8>(), n.min(std::mem::size_of_val(b)));
    let mut em = 8;
    while em + CABECA <= n {
        // SAFETY: a cabeça cabe no que foi lido, e o NTFS alinha cada registro em 8.
        let r = unsafe { &*base.add(em).cast::<USN_RECORD_V2>() };
        let (tam, de, bytes) = (r.RecordLength as usize, r.FileNameOffset as usize, r.FileNameLength as usize);
        if tam < CABECA || em + tam > n || de + bytes > tam || de % 2 != 0 {
            return;
        }
        if r.MajorVersion == 2 {
            f(r.FileReferenceNumber, r.ParentFileReferenceNumber, r.FileAttributes, r.Reason, unsafe { std::slice::from_raw_parts(base.add(em + de).cast(), bytes / 2) });
        }
        em += tam.next_multiple_of(8);
    }
}

/* ---------------- a montagem ---------------- */

/// O número da raiz, igual em todo NTFS.
const RAIZ: u64 = 5 | 5 << 48;

/// Prioridade de fundo: o disco e a memória dos outros vêm antes. Com alguém esperando a busca, a de
/// sempre. Desfaz quando sai.
struct Fundo(bool);
impl Fundo {
    fn novo() -> Fundo {
        let mut f = Fundo(false);
        f.acertar(ABERTAS.load(Acquire) == 0);
        f
    }
    fn acertar(&mut self, no_fundo: bool) {
        if self.0 != no_fundo {
            self.0 = no_fundo;
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), if no_fundo { THREAD_MODE_BACKGROUND_BEGIN } else { THREAD_MODE_BACKGROUND_END });
            }
        }
    }
    /// `false`: um jogo abriu ou a opção foi desligada. Esperar o jogo aqui seguraria centenas de MB.
    fn deixam(&mut self) -> bool {
        self.acertar(ABERTAS.load(Acquire) == 0);
        ligado() && !JOGO.load(Acquire)
    }
}
impl Drop for Fundo {
    fn drop(&mut self) {
        self.acertar(false);
    }
}

/// Lê a MFT inteira.
fn ler_mft(h: HANDLE, fundo: &mut Fundo) -> windows::core::Result<(Obra, Cabeca)> {
    // O diário é lido a partir de antes: o que mudar no meio do caminho vem por ele.
    let d = diario(h)?;
    let mut v = NTFS_VOLUME_DATA_BUFFER::default();
    let cabem = unsafe { perguntar(h, FSCTL_GET_NTFS_VOLUME_DATA, None::<&u8>, &mut v) }.map_or(0, |_| v.MftValidDataLength / v.BytesPerFileRecordSegment.max(1) as i64);
    let mut obra = Obra::nova(RAIZ, cabem.clamp(0, 1 << 27) as usize);
    let feita = Cabeca { serie: 0, diario: d.UsnJournalID, usn: d.NextUsn, quando: agora() };
    if ler_nomes(h, &mut obra, fundo)? {
        return Ok((obra, feita));
    }
    let mut p = MFT_ENUM_DATA_V0 { StartFileReferenceNumber: 0, LowUsn: 0, HighUsn: i64::MAX };
    let mut buf = vec![0u64; 1 << 15];
    loop {
        if !fundo.deixam() {
            return Err(ERROR_CANCELLED.into());
        }
        let n = match unsafe { perguntar(h, FSCTL_ENUM_USN_DATA, Some(&p), &mut buf[..]) } {
            Ok(n) if n > 8 => n,
            Err(e) if e.code() != ERROR_HANDLE_EOF.to_hresult() => return Err(e),
            _ => break,
        };
        registros(&buf, n, |frn, mae, marcas, _, nome| obra.por(frn, mae, &base::em_bytes(nome), marcas & FILE_ATTRIBUTE_DIRECTORY.0 != 0));
        p.StartFileReferenceNumber = buf[0];
    }
    Ok((obra, feita))
}

/// A MFT com TODOS os nomes de cada arquivo. O `FSCTL_ENUM_USN_DATA` dá um só, e neste PC quase um
/// nome em cada dez é outro nome de um arquivo que já apareceu (hard link). Leva perto de um quinto a
/// mais, uma vez. `false`: este volume não sabe responder, e nada foi posto na obra.
fn ler_nomes(h: HANDLE, obra: &mut Obra, fundo: &mut Fundo) -> windows::core::Result<bool> {
    let mut q = QUERY_FILE_LAYOUT_INPUT { Flags: QUERY_FILE_LAYOUT_RESTART | QUERY_FILE_LAYOUT_INCLUDE_NAMES, FilterType: QUERY_FILE_LAYOUT_FILTER_TYPE_NONE, ..Default::default() };
    let mut buf = vec![0u64; 1 << 17];
    loop {
        if !fundo.deixam() {
            return Err(ERROR_CANCELLED.into());
        }
        match unsafe { perguntar(h, FSCTL_QUERY_FILE_LAYOUT, Some(&q), &mut buf[..]) } {
            Ok(n) => nomes(&buf, n, |frn, mae, marcas, nome| {
                // Os primeiros são do próprio NTFS ($MFT, $LogFile...), que ninguém abre.
                if frn & 0xffff_ffff_ffff >= 16 {
                    obra.por(frn, mae, &base::em_bytes(nome), marcas & FILE_ATTRIBUTE_DIRECTORY.0 != 0);
                }
            }),
            Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() => return Ok(true),
            Err(e) if obra.quantos() > 0 => return Err(e),
            Err(_) => return Ok(false),
        }
        q.Flags = QUERY_FILE_LAYOUT_INCLUDE_NAMES;
    }
}

/// Os nomes num pedaço lido: `f(número, mãe, marcas, nome)`. O nome curto do MS-DOS fica de fora.
fn nomes(b: &[u64], n: usize, mut f: impl FnMut(u64, u64, u32, &[u16])) {
    const NOME: usize = std::mem::offset_of!(FILE_LAYOUT_NAME_ENTRY, FileName);
    let (base, n) = (b.as_ptr().cast::<u8>(), n.min(std::mem::size_of_val(b)));
    let cabe = |em: usize, tam: usize| em % 8 == 0 && em + tam <= n;
    if !cabe(0, std::mem::size_of::<QUERY_FILE_LAYOUT_OUTPUT>()) {
        return;
    }
    // SAFETY: aqui e abaixo, só se lê o que `cabe` no que foi lido, alinhado em 8.
    let topo = unsafe { &*base.cast::<QUERY_FILE_LAYOUT_OUTPUT>() };
    let mut em = topo.FirstFileOffset as usize;
    for _ in 0..topo.FileEntryCount {
        if !cabe(em, std::mem::size_of::<FILE_LAYOUT_ENTRY>()) {
            return;
        }
        let e = unsafe { &*base.add(em).cast::<FILE_LAYOUT_ENTRY>() };
        let (mut p, mut passo) = (em, e.FirstNameOffset as usize);
        while passo != 0 {
            p += passo;
            if !cabe(p, NOME) {
                return;
            }
            let x = unsafe { &*base.add(p).cast::<FILE_LAYOUT_NAME_ENTRY>() };
            let bytes = x.FileNameLength as usize;
            if p + NOME + bytes > n {
                return;
            }
            if x.Flags & (FILE_LAYOUT_NAME_ENTRY_PRIMARY | FILE_LAYOUT_NAME_ENTRY_DOS) != FILE_LAYOUT_NAME_ENTRY_DOS {
                f(e.FileReferenceNumber, x.ParentFileReferenceNumber, e.FileAttributes, unsafe { std::slice::from_raw_parts(base.add(p + NOME).cast(), bytes / 2) });
            }
            passo = x.NextNameOffset as usize;
        }
        if e.NextFileOffset == 0 {
            return;
        }
        em += e.NextFileOffset as usize;
    }
}

/// Percorre um volume que não tem MFT nem diário, ou que não se deixa abrir.
fn percorrer(raiz: &str, fundo: &mut Fundo) -> Option<(Obra, Cabeca)> {
    let mut obra = Obra::nova(RAIZ, 0);
    let mut fila = vec![(RAIZ, longo(Path::new(raiz)))];
    let (mut n, mut buf) = (RAIZ, vec![0u64; 8192]);
    while let Some((mae, p)) = fila.pop() {
        if !fundo.deixam() {
            return None;
        }
        listar(&p, &mut buf, |e| {
            n += 1;
            obra.por(n, mae, &base::em_bytes(e.nome), e.pasta);
            if e.pasta && !e.atalho {
                fila.push((n, [&p[..], &[b'\\' as u16], e.nome].concat()));
            }
        });
    }
    Some((obra, Cabeca { quando: agora(), ..Default::default() }))
}

/* ---------------- no disco: o índice e o registro do que mudou ---------------- */

/// A pasta dos índices. Só administradores a leem: ali estão os nomes de todos os arquivos do PC.
fn pasta() -> PathBuf {
    #[cfg(test)]
    return std::env::temp_dir().join(format!("matrix-indice-pasta-{}", std::process::id()));
    #[cfg(not(test))]
    crate::emulators::directory().join("indice")
}

fn criar_pasta() -> std::io::Result<()> {
    use windows::Win32::Security::{Authorization::*, *};
    let p = pasta();
    if p.is_dir() {
        return Ok(());
    }
    p.parent().map_or(Ok(()), std::fs::create_dir_all)?;
    if !crate::elevacao::elevado() {
        return std::fs::create_dir(&p);
    }
    unsafe {
        let mut d = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(windows::core::w!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"), SDDL_REVISION_1, &mut d, None)?;
        let a = SECURITY_ATTRIBUTES { nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: d.0, bInheritHandle: false.into() };
        let r = CreateDirectoryW(&HSTRING::from(p.as_path()), Some(&a));
        let _ = LocalFree(HLOCAL(d.0));
        Ok(r?)
    }
}

fn arquivo(d: &Disco, fim: &str) -> PathBuf {
    pasta().join(format!("{:x}.{fim}", d.serie))
}

/// O registro é uma fila de levas: tamanho, conta de conferir, ponto do diário e os eventos. Uma
/// leva pela metade (a energia caiu) vale como se não existisse: o diário ainda a tem.
fn leva(usn: i64, eventos: &[Evento]) -> Vec<u8> {
    let mut v = vec![0; 16];
    v.extend(usn.to_le_bytes());
    for e in eventos {
        v.push(e.poe as u8 | (e.pasta as u8) << 1);
        v.extend(e.frn.to_le_bytes());
        v.extend(e.mae.to_le_bytes());
        v.extend((e.nome.len() as u16).to_le_bytes());
        v.extend(&e.nome);
    }
    let conta = conferir(&v[16..]);
    let n = v.len() as u64 - 16;
    v[..8].copy_from_slice(&n.to_le_bytes());
    v[8..16].copy_from_slice(&conta.to_le_bytes());
    v
}
fn conferir(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, c| (h ^ *c as u64).wrapping_mul(0x0100_0000_01b3))
}

/// Lê o registro. Devolve até onde do diário ele vai e quantos bytes dele valem.
fn ler_registro(b: &[u8], mut f: impl FnMut(&Evento)) -> (Option<i64>, usize) {
    let (mut usn, mut em) = (None, 0);
    let oito = |i: usize| b.get(i..i + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap()));
    while let (Some(n), Some(conta)) = (oito(em), oito(em + 8)) {
        let Some(corpo) = (n >= 8).then(|| b.get(em + 16..(em + 16).checked_add(n as usize)?)).flatten().filter(|c| conferir(c) == conta) else { break };
        usn = Some(i64::from_le_bytes(corpo[..8].try_into().unwrap()));
        let mut c = &corpo[8..];
        while c.len() >= 19 {
            let n = u16::from_le_bytes([c[17], c[18]]) as usize;
            let Some(nome) = c.get(19..19 + n) else { break };
            f(&Evento { poe: c[0] & 1 != 0, pasta: c[0] & 2 != 0, frn: u64::from_le_bytes(c[1..9].try_into().unwrap()), mae: u64::from_le_bytes(c[9..17].try_into().unwrap()), nome: nome.to_vec() });
            c = &c[19 + n..];
        }
        em += 16 + n as usize;
    }
    (usn, em)
}

/// Do diário para o que interessa: em cada lugar, só o último acontecimento, e nada do que nasceu e
/// morreu no meio (os temporários são quase tudo o que há num diário).
#[derive(Default)]
struct Juntos {
    /// Por lugar: já nasceu aqui dentro, e a posição na lista.
    lugar: HashMap<(u64, Vec<u8>), (bool, usize)>,
    v: Vec<Option<Evento>>,
}
impl Juntos {
    /// `nasceu`: o lugar estava vazio, com certeza. As razões do NTFS se somam enquanto o arquivo não
    /// fecha, e "criado" pode ser notícia de uma leva passada.
    fn por(&mut self, e: Evento, nasceu: bool) {
        let k = (e.mae, e.nome.clone());
        let nasceu = match self.lugar.get(&k) {
            Some(&(nasceu, i)) => {
                self.v[i] = None;
                nasceu
            }
            None => nasceu,
        };
        self.lugar.insert(k, (nasceu, self.v.len()));
        let some = nasceu && !e.poe;
        self.v.push((!some).then_some(e));
    }
    fn tirar(self) -> Vec<Evento> {
        self.v.into_iter().flatten().collect()
    }
}

/* ---------------- quem cuida ---------------- */

/// Um volume, na mão da thread dona.
struct Cuidado {
    disco: Disco,
    /// O diário aberto; sem ele, o volume é percorrido.
    h: Option<Punho>,
    diario: u64,
    usn: i64,
    /// Quanto o diário guarda antes de esquecer.
    cabe: u64,
    /// A espera em andamento: o punho do aviso, a pergunta e para onde a resposta vem.
    espera: Option<Box<Espera>>,
    vivo: Option<Arc<RwLock<Volume>>>,
    /// Lido com a busca aberta, e ainda não no registro.
    a_gravar: Vec<Evento>,
    /// A montagem em andamento, e o que ela diz ao acabar.
    obra: Option<Arc<Mutex<Option<Fim>>>>,
    /// Não dá para usar o que há no disco: precisa montar.
    falta: bool,
    /// Já tentou e não deu: só na próxima vez que o Matrix abrir.
    desistiu: bool,
}

/// Como uma montagem acabou.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fim {
    Pronta,
    /// Um jogo abriu no meio, ou a opção foi desligada: recomeça quando der.
    Largada,
    NaoDeu,
}

struct Espera {
    ev: Punho,
    ov: OVERLAPPED,
    p: READ_USN_JOURNAL_DATA_V0,
    buf: Vec<u64>,
}

const RAZOES: u32 = USN_REASON_FILE_CREATE | USN_REASON_FILE_DELETE | USN_REASON_RENAME_OLD_NAME | USN_REASON_RENAME_NEW_NAME | USN_REASON_HARD_LINK_CHANGE;

fn evento(frn: u64, mae: u64, marcas: u32, razao: u32, nome: &[u16]) -> Evento {
    // As razões de um arquivo se somam até ele fechar: apagar vence, e o nome velho sai. Um hard link
    // criado e um tirado vêm com a mesma razão: entram os dois, e a busca confere quem existe.
    Evento { poe: razao & (USN_REASON_FILE_DELETE | USN_REASON_RENAME_OLD_NAME) == 0, pasta: marcas & FILE_ATTRIBUTE_DIRECTORY.0 != 0, frn, mae, nome: base::em_bytes(nome) }
}

/// O índice é deste volume e do diário que ele tem agora?
fn serve(c: &Cabeca, serie: u64, diario: Option<u64>) -> bool {
    c.serie == serie && diario.is_none_or(|d| d == c.diario)
}

/// O diário ainda tem tudo o que veio depois deste ponto? Com o Matrix fechado, ele pode ter dado a volta.
fn lembra(d: &USN_JOURNAL_DATA_V0, usn: i64) -> bool {
    (d.FirstUsn..=d.NextUsn).contains(&usn)
}

/// O índice com o registro por cima.
fn do_disco(d: &Disco, tem_diario: bool) -> Option<Volume> {
    let mut v = Volume::novo(d.raiz.clone(), d.de_dentro, Mapa::abrir(&arquivo(d, "idx")).ok()?);
    if tem_diario {
        ler_registro(&std::fs::read(arquivo(d, "mud")).unwrap_or_default(), |e| v.aplicar(e));
    }
    Some(v)
}

/// Espera a busca que já estava com o volume largá-lo: com o mapa aberto, o arquivo não se troca.
fn largarem(v: Option<Arc<RwLock<Volume>>>) {
    let Some(fraco) = v.map(|v| Arc::downgrade(&v)) else { return };
    quadro().volumes.clear();
    while fraco.strong_count() > 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
}

impl Cuidado {
    fn novo(disco: Disco) -> Cuidado {
        let h = if disco.ntfs { abrir_volume(&disco.raiz) } else { None };
        let d = h.as_ref().and_then(|h| diario(h.0).ok());
        let mut c = Cuidado { h: h.filter(|_| d.is_some()), diario: 0, usn: 0, cabe: 0, espera: None, vivo: None, a_gravar: Vec::new(), obra: None, falta: false, desistiu: false, disco };
        if let Some(d) = d {
            (c.diario, c.cabe) = (d.UsnJournalID, d.MaximumSize);
        }
        c.situar();
        c
    }

    /// Onde o que está no disco parou. `falta`: não serve mais.
    fn situar(&mut self) {
        let Ok(m) = Mapa::abrir(&arquivo(&self.disco, "idx")) else {
            self.falta = true;
            return;
        };
        self.falta = !serve(&m.cabeca, self.disco.serie, self.h.as_ref().map(|_| self.diario));
        self.usn = m.cabeca.usn;
        if self.h.is_some() && !self.falta {
            let r = std::fs::read(arquivo(&self.disco, "mud")).unwrap_or_default();
            let (usn, vale) = ler_registro(&r, |_| {});
            self.usn = usn.unwrap_or(self.usn);
            if vale < r.len() {
                // O fim pela metade sai, para o que vier depois dele poder ser lido.
                let _ = std::fs::OpenOptions::new().write(true).open(arquivo(&self.disco, "mud")).and_then(|f| f.set_len(vale as u64));
            }
            self.falta = !self.h.as_ref().and_then(|h| diario(h.0).ok()).is_some_and(|d| lembra(&d, self.usn));
        }
    }

    /// Traz o que o diário tem de novo. `false`: ele já esqueceu, ou é outro.
    fn alcancar(&mut self, buf: &mut [u64]) -> Option<Vec<Evento>> {
        let h = self.h.as_ref()?.0;
        let mut juntos = Juntos::default();
        loop {
            let p = READ_USN_JOURNAL_DATA_V0 { StartUsn: self.usn, ReasonMask: RAZOES, UsnJournalID: self.diario, ..Default::default() };
            let n = unsafe { perguntar(h, FSCTL_READ_USN_JOURNAL, Some(&p), buf) }.ok()?;
            registros(buf, n, |f, m, a, r, nome| juntos.por(evento(f, m, a, r, nome), r == USN_REASON_FILE_CREATE));
            if n < 8 || buf[0] as i64 == self.usn {
                return Some(juntos.tirar());
            }
            self.usn = buf[0] as i64;
        }
    }

    /// Dorme no kernel até o diário andar `bytes`.
    fn esperar(&mut self, bytes: u64) {
        let (Some(h), None, false) = (&self.h, &self.espera, self.falta) else { return };
        unsafe {
            let Ok(ev) = CreateEventW(None, true, false, None) else { return };
            let mut e = Box::new(Espera {
                ov: OVERLAPPED { hEvent: ev, ..Default::default() },
                ev: Punho(ev),
                p: READ_USN_JOURNAL_DATA_V0 { StartUsn: self.usn, ReasonMask: RAZOES, UsnJournalID: self.diario, BytesToWaitFor: bytes, ..Default::default() },
                // Só para acordar: quem lê de verdade é o `alcancar`.
                buf: vec![0; 512],
            });
            let r = DeviceIoControl(h.0, FSCTL_READ_USN_JOURNAL, Some((&e.p as *const READ_USN_JOURNAL_DATA_V0).cast()), std::mem::size_of_val(&e.p) as u32, Some(e.buf.as_mut_ptr().cast()), 4096, None, Some(&mut e.ov));
            match r {
                Err(x) if x.code() != ERROR_IO_PENDING.to_hresult() => self.falta = true,
                _ => self.espera = Some(e),
            }
        }
    }

    fn desistir_da_espera(&mut self) {
        if let (Some(e), Some(h)) = (self.espera.take(), &self.h) {
            unsafe {
                let _ = CancelIoEx(h.0, Some(&e.ov));
                // O kernel ainda pode escrever nela até dizer que acabou.
                let _ = GetOverlappedResult(h.0, &e.ov, &mut 0, true);
            }
        }
    }

    /// Anota no disco. Sem conseguir, nada se perde: o ponto do diário também não anda lá.
    fn gravar(&mut self, eventos: Vec<Evento>) {
        let r = std::fs::OpenOptions::new().create(true).append(true).open(arquivo(&self.disco, "mud")).and_then(|mut f| f.write_all(&leva(self.usn, &eventos)));
        if let Err(e) = r {
            eprintln!("índice: o registro não foi gravado ({})", e.kind());
        }
    }

    fn registro_cheio(&self) -> bool {
        std::fs::metadata(arquivo(&self.disco, "mud")).is_ok_and(|m| m.len() > REGISTRO_CHEIO)
    }

    /// Abre o índice para a busca, em dia.
    fn acordar(&mut self, buf: &mut [u64]) {
        self.desistir_da_espera();
        if self.vivo.is_some() {
            return;
        }
        if self.falta {
            // O velho ainda acha quase tudo, e a busca confere quem existe: serve até o novo chegar.
            let deste = Mapa::abrir(&arquivo(&self.disco, "idx")).is_ok_and(|m| m.cabeca.serie == self.disco.serie);
            self.vivo = deste.then(|| do_disco(&self.disco, self.h.is_some())).flatten().map(|v| Arc::new(RwLock::new(v)));
            return;
        }
        let Some(mut v) = do_disco(&self.disco, self.h.is_some()) else {
            self.falta = true;
            return;
        };
        if self.h.is_some() {
            match self.alcancar(buf) {
                Some(novos) => {
                    novos.iter().for_each(|e| v.aplicar(e));
                    self.a_gravar = novos;
                }
                None => {
                    // O diário deu a volta: o que há serve até a montagem nova ficar pronta.
                    self.falta = true;
                }
            }
        }
        self.vivo = Some(Arc::new(RwLock::new(v)));
    }

    /// Solta tudo o que a busca usava.
    fn dormir(&mut self) {
        if self.vivo.take().is_some() && self.h.is_some() && !self.falta {
            let v = std::mem::take(&mut self.a_gravar);
            self.gravar(v);
        }
        self.a_gravar = Vec::new();
    }

    /// Monta noutra thread; o fim dela toca o sino.
    fn montar(&mut self) {
        if self.obra.is_some() || self.desistiu {
            return;
        }
        self.desistir_da_espera();
        // Só juntar o registro ao índice, se é só isso que falta.
        let juntar = (!self.falta).then(|| (self.usn, self.diario));
        let (d, tem_diario) = (self.disco.clone(), self.h.is_some());
        let fim = Arc::new(Mutex::new(None));
        self.obra = Some(fim.clone());
        let nasceu = std::thread::Builder::new().name("matrix-indice-obra".into()).spawn(move || {
            let mut fundo = Fundo::novo();
            let deu = match montar(&d, tem_diario, juntar, &mut fundo) {
                Some(()) => Fim::Pronta,
                None if !fundo.deixam() => Fim::Largada,
                None => Fim::NaoDeu,
            };
            drop(fundo);
            *fim.lock().unwrap_or_else(|e| e.into_inner()) = Some(deu);
            chamar();
        });
        if nasceu.is_err() {
            (self.obra, self.desistiu) = (None, true);
        }
    }

    /// A montagem acabou? Troca o índice velho pelo novo.
    fn receber(&mut self) -> bool {
        let Some(deu) = self.obra.as_ref().and_then(|o| *o.lock().unwrap_or_else(|e| e.into_inner())) else { return false };
        self.obra = None;
        self.desistiu = deu == Fim::NaoDeu;
        if deu == Fim::Pronta {
            largarem(self.vivo.take());
            self.a_gravar.clear();
            let _ = std::fs::remove_file(arquivo(&self.disco, "mud"));
            if let Err(e) = std::fs::rename(arquivo(&self.disco, "novo"), arquivo(&self.disco, "idx")) {
                eprintln!("índice: não trocou de lugar ({})", e.kind());
                self.desistiu = true;
            }
            self.situar();
            // O diário deu a volta durante a própria montagem: outra em seguida daria no mesmo.
            self.desistiu |= self.falta;
        }
        true
    }
}

/// Monta um volume, ou só junta ao índice dele o que está no registro (`juntar`: o ponto do diário e
/// qual é ele).
fn montar(d: &Disco, tem_diario: bool, juntar: Option<(i64, u64)>, fundo: &mut Fundo) -> Option<()> {
    fundo.deixam().then_some(())?;
    let (obra, cabeca) = if let Some((usn, diario)) = juntar.filter(|_| tem_diario) {
        (do_disco(d, true)?.refazer(), Cabeca { serie: 0, diario, usn, quando: agora() })
    } else if tem_diario {
        ler_mft(abrir_volume(&d.raiz)?.0, fundo).map_err(|e| eprintln!("índice: a MFT não veio ({:#x})", e.code().0)).ok()?
    } else {
        percorrer(&d.raiz, fundo)?
    };
    fundo.deixam().then_some(())?;
    criar_pasta().ok()?;
    obra.gravar(&arquivo(d, "novo"), Cabeca { serie: d.serie, ..cabeca }).map_err(|e| eprintln!("índice: não foi gravado ({})", e.kind())).ok()
}

/// Põe na mão de quem busca os volumes que estão abertos.
fn publicar(v: &[Cuidado], aberta: bool) {
    let mut q = quadro();
    q.volumes = v.iter().filter_map(|c| c.vivo.clone()).collect();
    q.pronto = aberta;
    q.montando = v.iter().filter(|c| c.falta && !c.desistiu).count();
    q.geracao += 1;
    MUDOU.notify_all();
}

/// A thread dona: abre, fecha, monta e acompanha. Entre uma coisa e outra, dorme no kernel.
unsafe fn cuidar() {
    base::devagar();
    let nasceu = Instant::now();
    let mut v: Vec<Cuidado> = discos().into_iter().map(Cuidado::novo).collect();
    let mut aberta = false;
    publicar(&v, false);
    let faltam = |v: &[Cuidado]| v.iter().filter(|c| c.falta && !c.desistiu).count();
    let mut faltavam = faltam(&v);
    while ligado() {
        let querem = ABERTAS.load(Acquire) > 0;
        let mut mudou = false;
        for c in &mut v {
            mudou |= c.receber();
        }
        // Fechada, o fim de uma montagem também se conta: `montando` é o que o menu diz à pessoa.
        if querem != aberta || mudou {
            let mut buf = vec![0u64; 1 << 13];
            if querem {
                if !aberta {
                    // Um disco ligado ou tirado desde a última busca.
                    let agora = discos();
                    v.retain_mut(|c| agora.contains(&c.disco) || c.obra.is_some() || { c.desistir_da_espera(); false });
                    for d in agora {
                        if !v.iter().any(|c| c.disco == d) {
                            v.push(Cuidado::novo(d));
                        }
                    }
                }
                v.iter_mut().for_each(|c| c.acordar(&mut buf));
                for c in v.iter_mut().filter(|c| c.h.is_none() && !c.falta && c.obra.is_none()) {
                    // Sem diário, só percorrendo de novo se sabe do que mudou.
                    let quando = c.vivo.as_ref().map_or(0, |v| v.read().unwrap_or_else(|e| e.into_inner()).mapa.cabeca.quando);
                    if agora().abs_diff(quando) > VELHO {
                        c.montar();
                    }
                }
            } else {
                quadro().volumes.clear();
                v.iter_mut().for_each(Cuidado::dormir);
            }
            aberta = querem;
            publicar(&v, aberta);
        }
        // Uma montagem de cada vez: cada uma é um disco inteiro e a memória dos nomes dele.
        let calmo = querem || nasceu.elapsed() >= calma();
        let cheio = |c: &Cuidado| c.h.is_some() && !querem && c.registro_cheio();
        if calmo && !JOGO.load(Acquire) && v.iter().all(|c| c.obra.is_none()) {
            if let Some(c) = v.iter_mut().find(|c| (c.falta || cheio(c)) && !c.desistiu) {
                c.montar();
            }
        }
        for c in v.iter_mut().filter(|c| c.obra.is_none() && (aberta || c.disco.de_dentro)) {
            // Aberta, a cada mudança. Fechada, bem antes de o diário esquecer; com jogo, mais tarde.
            let espera = if aberta { 1 } else if JOGO.load(Acquire) { c.cabe / 2 } else { c.cabe / 4 };
            c.esperar(espera.max(1));
        }
        let agora_faltam = faltam(&v);
        if agora_faltam != faltavam {
            // O diário recusou a espera, ou uma montagem não deu: quem mostra tem de saber, e o que
            // passou a faltar começa já, em vez de esperar o próximo toque.
            let mais = agora_faltam > faltavam;
            faltavam = agora_faltam;
            publicar(&v, aberta);
            if mais {
                continue;
            }
        }
        let mut punhos = vec![sino()];
        punhos.extend(v.iter().filter_map(|c| c.espera.as_ref()).map(|e| e.ev.0));
        let falta_calma = if calmo || !v.iter().any(|c| c.falta && !c.desistiu) { INFINITE } else { calma().saturating_sub(nasceu.elapsed()).as_millis() as u32 + 1 };
        let r = WaitForMultipleObjects(&punhos, false, falta_calma);
        if r.0 == WAIT_OBJECT_0.0 || r == WAIT_TIMEOUT {
            continue;
        }
        let mut buf = vec![0u64; 1 << 13];
        let mut mudou = false;
        for c in v.iter_mut().filter(|c| c.espera.as_ref().is_some_and(|e| WaitForSingleObject(e.ev.0, 0) == WAIT_OBJECT_0)) {
            c.desistir_da_espera();
            let Some(novos) = c.alcancar(&mut buf) else {
                // O diário foi trocado ou já esqueceu o que faltava.
                if let Some(d) = c.h.as_ref().and_then(|h| diario(h.0).ok()) {
                    c.diario = d.UsnJournalID;
                } else {
                    c.h = None;
                }
                c.falta = true;
                continue;
            };
            if let Some(vol) = c.vivo.as_ref().filter(|_| !novos.is_empty()) {
                let mut vol = vol.write().unwrap_or_else(|e| e.into_inner());
                novos.iter().for_each(|e| vol.aplicar(e));
                drop(vol);
                c.a_gravar.extend(novos);
                mudou = true;
            } else if c.vivo.is_none() {
                c.gravar(novos);
            }
        }
        if mudou {
            let mut q = quadro();
            q.geracao += 1;
            MUDOU.notify_all();
        }
        if aberta {
            // Um disco ocupado escreve milhares de vezes por segundo: dez olhadas bastam. O sino passa na frente.
            if WaitForSingleObject(sino(), 100) == WAIT_OBJECT_0 {
                let _ = SetEvent(sino());
            }
        }
    }
    // Desligada: nada fica, nem na memória nem no disco.
    for c in &mut v {
        c.desistir_da_espera();
        while c.obra.as_ref().is_some_and(|o| o.lock().unwrap_or_else(|e| e.into_inner()).is_none()) {
            WaitForSingleObject(sino(), 1000);
        }
        largarem(c.vivo.take());
    }
    let mut q = quadro();
    q.volumes.clear();
    (q.pronto, q.montando, q.resposta) = (false, 0, None);
    MUDOU.notify_all();
    drop(q);
    apagar();
}

/// Tira os índices do disco.
fn apagar() {
    for d in std::fs::read_dir(pasta()).into_iter().flatten().flatten() {
        if d.path().extension().is_some_and(|e| ["idx", "mud", "novo"].iter().any(|x| e == *x)) {
            let _ = std::fs::remove_file(d.path());
        }
    }
    let _ = std::fs::remove_dir(pasta());
}

fn calma() -> Duration {
    if cfg!(test) || std::env::var_os("MATRIX_INDICE_JA").is_some() { Duration::ZERO } else { CALMA }
}

/// A pasta dos índices, a opção e a busca são uma só no processo: um teste de cada vez nelas.
#[cfg(test)]
pub fn sozinho() -> MutexGuard<'static, ()> {
    static VEZ: Mutex<()> = Mutex::new(());
    VEZ.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Os discos do teste, no lugar dos do PC.
    pub(super) static DISCOS: Mutex<Option<Vec<Disco>>> = Mutex::new(None);

    fn ev(poe: bool, frn: u64, mae: u64, nome: &str) -> Evento {
        Evento { poe, pasta: false, frn, mae, nome: nome.as_bytes().to_vec() }
    }

    #[test]
    fn do_diario_fica_so_o_que_importa() {
        let mut j = Juntos::default();
        j.por(ev(true, 1, 9, "temporario"), true);
        j.por(ev(true, 1, 9, "temporario"), false);
        j.por(ev(false, 1, 9, "temporario"), false);
        // Criado numa leva passada e apagado nesta: a saída tem de ficar.
        j.por(ev(true, 2, 9, "antigo"), false);
        j.por(ev(false, 2, 9, "antigo"), false);
        // O programa grava por cima: apaga o velho e põe outro no lugar.
        j.por(ev(false, 3, 9, "salvo"), false);
        j.por(ev(true, 4, 9, "salvo"), true);
        assert_eq!(j.tirar(), [ev(false, 2, 9, "antigo"), ev(true, 4, 9, "salvo")]);
    }

    #[test]
    fn as_razoes_do_ntfs_viram_por_ou_tirar() {
        let n = [97u16];
        for (r, poe) in [(USN_REASON_FILE_CREATE, true), (USN_REASON_RENAME_NEW_NAME | USN_REASON_CLOSE, true), (USN_REASON_FILE_CREATE | USN_REASON_RENAME_OLD_NAME, false), (USN_REASON_FILE_CREATE | USN_REASON_FILE_DELETE | USN_REASON_CLOSE, false)] {
            assert_eq!(evento(1, 2, 16, r, &n), Evento { poe, pasta: true, frn: 1, mae: 2, nome: b"a".to_vec() });
        }
    }

    #[test]
    fn o_registro_volta_igual_e_para_na_leva_quebrada() {
        let (a, b) = (vec![ev(true, 1, 2, "um"), ev(false, 3, 4, "dois ção")], vec![ev(true, 5, 6, "três")]);
        let mut r = [leva(100, &a), leva(200, &[]), leva(300, &b)].concat();
        let ler = |r: &[u8]| {
            let mut v = Vec::new();
            let (usn, vale) = ler_registro(r, |e| v.push(e.clone()));
            (usn, vale, v)
        };
        assert_eq!(ler(&r), (Some(300), r.len(), [a.clone(), b].concat()));
        let inteiras = r.len() - leva(300, &[ev(true, 5, 6, "três")]).len();
        for corte in inteiras..r.len() {
            assert_eq!(ler(&r[..corte]), (Some(200), inteiras, a.clone()));
        }
        *r.last_mut().unwrap() ^= 1;
        assert_eq!(ler(&r).0, Some(200));
        assert_eq!(ler(&[]), (None, 0, vec![]));
        assert_eq!(ler(&[0xff; 64]).0, None);
    }

    #[test]
    fn o_diario_trocado_pede_montagem_nova() {
        let c = Cabeca { serie: 1, diario: 7, usn: 50, quando: 0 };
        assert!(serve(&c, 1, Some(7)) && serve(&c, 1, None));
        assert!(!serve(&c, 1, Some(8)), "o diário foi apagado e criado outra vez");
        assert!(!serve(&c, 2, Some(7)), "outro disco com a mesma letra");
        let d = USN_JOURNAL_DATA_V0 { FirstUsn: 40, NextUsn: 60, ..Default::default() };
        assert!(lembra(&d, 40) && lembra(&d, 60));
        assert!(!lembra(&d, 39), "deu a volta com o Matrix fechado");
        assert!(!lembra(&d, 61), "um ponto que ainda não existe");
    }

    /// O diário de verdade do disco dos temporários: criar, renomear, mover, outro nome (hard link) e
    /// apagar viram os eventos certos. Sem administrador ou sem NTFS, não há o que conferir.
    #[test]
    fn o_diario_de_verdade_conta_o_que_se_fez() {
        let raiz = std::env::temp_dir().join(format!("matrix-indice-diario-{}", std::process::id()));
        std::fs::create_dir_all(raiz.join("Ação")).unwrap();
        let letra = raiz.to_string_lossy()[..2].to_string();
        let Some(h) = abrir_volume(&letra) else { return };
        let Ok(d) = diario(h.0) else { return };
        let mut c = Cuidado { disco: Disco { raiz: letra, serie: 0xd1a, ntfs: true, de_dentro: true }, h: Some(h), diario: d.UsnJournalID, usn: d.NextUsn, cabe: d.MaximumSize, espera: None, vivo: None, a_gravar: Vec::new(), obra: None, falta: false, desistiu: false };
        let marca = format!("mtx{}", std::process::id());
        let n = |s: &str| format!("{marca}{s}");
        std::fs::write(raiz.join(n("velho.txt")), b"x").unwrap();
        let mut buf = vec![0u64; 1 << 13];
        let mut ler = |c: &mut Cuidado| -> Vec<(bool, String)> {
            let mut v: Vec<_> = c.alcancar(&mut buf).unwrap().into_iter().map(|e| (e.poe, String::from_utf8(e.nome).unwrap_or_default())).filter(|e| e.1.starts_with(&marca)).map(|e| (e.0, e.1[marca.len()..].to_string())).collect();
            v.sort();
            v
        };
        let quero = |v: &[(bool, &str)]| v.iter().map(|e| (e.0, e.1.to_string())).collect::<Vec<_>>();
        assert_eq!(ler(&mut c), quero(&[(true, "velho.txt")]));
        std::fs::rename(raiz.join(n("velho.txt")), raiz.join(n("Coração.txt"))).unwrap();
        assert_eq!(ler(&mut c), quero(&[(false, "velho.txt"), (true, "Coração.txt")]));
        std::fs::rename(raiz.join(n("Coração.txt")), raiz.join("Ação").join(n("Coração.txt"))).unwrap();
        assert_eq!(ler(&mut c), quero(&[(false, "Coração.txt"), (true, "Coração.txt")]), "mudou de pasta");
        std::fs::hard_link(raiz.join("Ação").join(n("Coração.txt")), raiz.join(n("outro.txt"))).unwrap();
        assert!(ler(&mut c).contains(&(true, "outro.txt".into())));
        for f in [raiz.join(n("outro.txt")), raiz.join("Ação").join(n("Coração.txt"))] {
            std::fs::remove_file(f).unwrap();
        }
        assert!(ler(&mut c).contains(&(false, "Coração.txt".into())));
        // O diário foi apagado e criado outra vez: o número é outro, e o NTFS recusa o velho.
        c.diario ^= 1;
        assert!(c.alcancar(&mut buf).is_none());

        // Um índice guardado: retoma de um ponto que o diário tem; de um que ele já esqueceu, ou de outro
        // diário, pede montagem, e o velho serve enquanto isso.
        let _pasta = sozinho();
        criar_pasta().unwrap();
        let disco = c.disco.clone();
        for (diario, usn, falta) in [(d.UsnJournalID, d.NextUsn, false), (d.UsnJournalID, d.FirstUsn - 1, true), (d.UsnJournalID ^ 1, d.NextUsn, true)] {
            let mut o = Obra::nova(RAIZ, 1);
            o.por(1 << 40, RAIZ, b"guardado.txt", false);
            o.gravar(&arquivo(&disco, "idx"), Cabeca { serie: disco.serie, diario, usn, quando: 1 }).unwrap();
            let mut g = Cuidado::novo(disco.clone());
            assert_eq!(g.falta, falta);
            g.acordar(&mut buf);
            assert!(g.vivo.is_some());
            g.dormir();
            drop(g);
            apagar();
            criar_pasta().unwrap();
        }
        apagar();
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn a_leitura_da_mft_traz_todos_os_nomes_e_nao_passa_do_fim() {
        // Um arquivo com o nome curto do MS-DOS e dois de verdade, e uma pasta.
        let mut b: Vec<u8> = vec![0; 16];
        let mut arquivo = |frn: u64, marcas: u32, nomes: &[(u32, u64, &str)], ultimo: bool| {
            let mut e: Vec<u8> = Vec::new();
            for (i, (flags, mae, nome)) in nomes.iter().enumerate() {
                let largo: Vec<u8> = nome.encode_utf16().flat_map(u16::to_le_bytes).collect();
                let tam = (24 + largo.len()).next_multiple_of(8);
                let mut x: Vec<u8> = [if i + 1 < nomes.len() { tam as u32 } else { 0 }, *flags].iter().flat_map(|v| v.to_le_bytes()).collect();
                x.extend(mae.to_le_bytes());
                x.extend((largo.len() as u64).to_le_bytes());
                x.extend(largo);
                x.resize(tam, 0);
                e.extend(x);
            }
            let mut topo: Vec<u8> = [1, if ultimo { 0 } else { 40 + e.len() as u32 }, 0, marcas].iter().flat_map(|v: &u32| v.to_le_bytes()).collect();
            topo.extend(frn.to_le_bytes());
            topo.extend([40u32, 0, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
            b.extend(topo);
            b.extend(e);
        };
        arquivo(50, 32, &[(2, 9, "LONGO~1.TXT"), (1, 9, "longo de verdade.txt"), (0, 8, "outro nome.txt")], false);
        arquivo(51, 16, &[(3, 9, "Pasta")], true);
        b[..8].copy_from_slice(&[2, 0, 0, 0, 16, 0, 0, 0]);
        let largo: Vec<u64> = b.chunks(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
        let ler = |n: usize| {
            let mut v = Vec::new();
            nomes(&largo, n, |f, m, a, nome| v.push((f, m, a, String::from_utf16(nome).unwrap())));
            v
        };
        let tudo = ler(b.len());
        assert_eq!(tudo, [(50, 9, 32, "longo de verdade.txt".to_string()), (50, 8, 32, "outro nome.txt".into()), (51, 9, 16, "Pasta".into())]);
        for n in 0..b.len() {
            assert!(tudo.starts_with(&ler(n)));
        }
    }

    /// Do começo ao fim num volume sem diário: monta, busca, avisa, solta e apaga tudo ao desligar.
    #[test]
    fn percorre_busca_e_some_ao_desligar() {
        static AVISOS: AtomicUsize = AtomicUsize::new(0);
        let _pasta = sozinho();
        let raiz = std::env::temp_dir().join(format!("matrix-indice-anda-{}", std::process::id()));
        std::fs::create_dir_all(raiz.join("Álbum de Viagem/dentro")).unwrap();
        std::fs::write(raiz.join("Álbum de Viagem/dentro/Praia do Sul.jpg"), vec![1; 5000]).unwrap();
        std::fs::write(raiz.join("Álbum de Viagem/lista.txt"), b"abc").unwrap();
        *DISCOS.lock().unwrap() = Some(vec![Disco { raiz: raiz.to_string_lossy().into_owned(), serie: 0xabc, ntfs: false, de_dentro: true }]);
        assert!(buscar("praia", 5).is_empty(), "desligado, não procura");
        let ate_quando = Instant::now();
        com_jogo(true);
        ligar(true);
        abrir();
        while !montando() && ate_quando.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(montando() && !pasta().exists(), "com jogo aberto nada é montado");
        com_jogo(false);
        procurar("praia sul", || drop(AVISOS.fetch_add(1, SeqCst)));
        let ate = Instant::now() + Duration::from_secs(20);
        while !resposta().is_some_and(|r| !r.1.is_empty()) && Instant::now() < ate {
            std::thread::sleep(Duration::from_millis(5));
        }
        let (texto, v) = resposta().expect("a resposta");
        assert_eq!((texto.as_str(), v.len()), ("praia sul", 1));
        assert_eq!((v[0].nome.as_str(), v[0].pasta, Path::new(&v[0].caminho)), ("Praia do Sul.jpg", false, raiz.join("Álbum de Viagem\\dentro\\Praia do Sul.jpg").as_path()));
        assert!(AVISOS.load(SeqCst) > 0 && !montando());
        assert_eq!(buscar("album", 5).len(), 1);
        fechar();
        assert!(resposta().is_none());
        assert_eq!(buscar("lista", 5).len(), 1, "aberto só para esta pergunta");

        let t = tamanho_da_pasta(Path::new(&raiz.to_string_lossy().replace('\\', "/"))).unwrap();
        assert_eq!((t.bytes, t.arquivos, t.pastas, t.fechadas), (5003, 2, 2, 0));
        assert!(t.no_disco >= 5000);
        assert_eq!(tamanho_da_pasta(&raiz.join("nada")), None);
        assert_eq!(tamanho_da_pasta(&raiz.join("Álbum de Viagem/lista.txt")), None);

        let dos_indices = pasta();
        assert!(dos_indices.is_dir());
        ligar(false);
        DONA.lock().unwrap().take().unwrap().join().unwrap();
        assert!(!dos_indices.exists() && quadro().volumes.is_empty());
        *DISCOS.lock().unwrap() = None;
        std::fs::remove_dir_all(raiz).unwrap();
    }
}

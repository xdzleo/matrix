//! O MOTOR DOS ARQUIVOS: lê uma pasta, põe em ordem, acha pelo nome e avisa quando ela muda. Nada aqui
//! desenha, e nada aqui escreve no disco.
//!
//! A LEITURA é a do núcleo do Windows (`NtQueryDirectoryFile`), que devolve um lote inteiro por pedido. O
//! `FindFirstFileW` lê por baixo do mesmo jeito, com lotes de 64 KB, e entrega um nome por chamada. O
//! primeiro lote sai na hora, pequeno, e a tela já tem o que mostrar; os seguintes são grandes.
//!
//! TUDO NUMA THREAD. Um disco dormindo ou uma rede que não responde seguram a thread, e não a tela. Quem
//! sai da pasta larga a leitura (`Leitura`), que para no lote seguinte, ou no meio do pedido preso.
//!
//! OS NOMES FICAM NUM BLOCO SÓ: cem mil textos soltos custariam o triplo da memória e do tempo.
//!
//! UMA JUNÇÃO PODE APONTAR PARA A PASTA ONDE ELA MESMA ESTÁ. Nada aqui desce sozinho pelas subpastas, e
//! entrar numa que volta leva ao lugar de verdade (`Leitura::nova`): o caminho não cresce sem fim.
use std::cmp::Ordering as Ordem2;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, CancelSynchronousIo, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent, WaitForMultipleObjects, INFINITE};

#[repr(C)]
struct Situacao {
    codigo: isize,
    bytes: usize,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryDirectoryFile(pasta: HANDLE, evento: HANDLE, rotina: *const core::ffi::c_void, contexto: *const core::ffi::c_void, situacao: *mut Situacao, dados: *mut core::ffi::c_void, tamanho: u32, classe: i32, um_so: u8, filtro: *const core::ffi::c_void, do_comeco: u8) -> i32;
}

/// `FileFullDirectoryInformation`: nome, atributos, datas e tamanhos. É a classe mais curta que traz a
/// marca de atalho do sistema (junção, link), no campo dos atributos estendidos.
const CLASSE: i32 = 2;
const ACABOU: i32 = 0x8000_0006u32 as i32;
/// A raiz vazia de um disco responde isto já no primeiro pedido.
const NENHUM: i32 = 0xC000_000Fu32 as i32;
/// O primeiro lote é o que aparece antes de tudo; na rede, é também o maior que todo servidor aceita.
const LOTE_CURTO: usize = 64 << 10;
const LOTE: usize = 1 << 20;

const JUNCAO: u32 = 0xA000_0003;
const LINK: u32 = 0xA000_000C;

/* ---------------- o que se leu ---------------- */

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    de: u32,
    letras: u16,
    pub atributos: u32,
    pub tamanho: u64,
    /// `FILETIME`: centenas de nanossegundos desde 1601, no horário de Greenwich.
    pub data: i64,
    marca: u32,
}

impl Item {
    pub fn pasta(&self) -> bool {
        self.atributos & FILE_ATTRIBUTE_DIRECTORY.0 != 0
    }
    pub fn oculto(&self) -> bool {
        self.atributos & FILE_ATTRIBUTE_HIDDEN.0 != 0
    }
    /// Uma junção ou um link, e não um arquivo da nuvem, que também usa marca.
    pub fn ligacao(&self) -> bool {
        self.atributos & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && matches!(self.marca, JUNCAO | LINK)
    }
    /// O conteúdo está na nuvem: lê-lo (uma miniatura) o baixaria.
    pub fn na_nuvem(&self) -> bool {
        self.atributos & (FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0 | FILE_ATTRIBUTE_RECALL_ON_OPEN.0) != 0
    }
}

/// Uma pasta lida, na ordem em que o disco a deu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dados {
    nomes: Vec<u16>,
    pub itens: Vec<Item>,
}

impl Dados {
    pub fn letras(&self, i: usize) -> &[u16] {
        self.itens.get(i).map_or(&[], |t| &self.nomes[t.de as usize..t.de as usize + t.letras as usize])
    }
    pub fn nome(&self, i: usize) -> String {
        String::from_utf16_lossy(self.letras(i))
    }
    /// O nome como o disco o tem, mesmo com uma letra que não é texto.
    pub fn arquivo(&self, i: usize) -> std::ffi::OsString {
        use std::os::windows::ffi::OsStringExt;
        std::ffi::OsString::from_wide(self.letras(i))
    }
    pub fn por(&mut self, nome: &[u16], atributos: u32, tamanho: u64, data: i64, marca: u32) {
        self.itens.push(Item { de: self.nomes.len() as u32, letras: nome.len() as u16, atributos, tamanho, data, marca });
        self.nomes.extend_from_slice(nome);
    }
    /// A memória que ele ocupa.
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        self.nomes.capacity() * 2 + self.itens.capacity() * std::mem::size_of::<Item>()
    }

    /// Um lote do Windows. Nada além do que ele diz ter escrito é lido.
    fn lote(&mut self, b: &[u8]) {
        let u32_em = |p: usize| b.get(p..p + 4).map_or(0, |v| u32::from_le_bytes(v.try_into().unwrap()));
        let i64_em = |p: usize| b.get(p..p + 8).map_or(0, |v| i64::from_le_bytes(v.try_into().unwrap()));
        let mut p = 0;
        loop {
            let (proximo, atributos, n) = (u32_em(p) as usize, u32_em(p + 56), u32_em(p + 60) as usize);
            let Some(nome) = b.get(p + 68..p + 68 + n) else { return };
            let de = self.nomes.len();
            self.nomes.extend(nome.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])));
            let letras = (self.nomes.len() - de) as u16;
            if matches!(self.nomes[de..], [0x2e] | [0x2e, 0x2e] | []) {
                self.nomes.truncate(de);
            } else {
                self.itens.push(Item { de: de as u32, letras, atributos, tamanho: i64_em(p + 40).max(0) as u64, data: i64_em(p + 24), marca: u32_em(p + 64) });
            }
            if proximo == 0 {
                return;
            }
            p += proximo;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Erro {
    SemPermissao,
    NaoExiste,
    /// O disco, o pendrive ou o cartão saiu, ou a unidade está vazia.
    SemDisco,
    Rede,
    /// Não é uma pasta.
    NaoEPasta,
    Outro(u32),
}

impl Erro {
    fn do_windows(codigo: u32) -> Erro {
        match codigo {
            5 | 1314 => Erro::SemPermissao,
            2 | 3 | 123 | 161 => Erro::NaoExiste,
            15 | 21 | 433 | 1006 | 1110 | 1112 | 1117 | 1167 => Erro::SemDisco,
            51 | 53 | 55 | 58 | 59 | 64 | 65 | 67 | 71 | 121 | 1203 | 1208 | 1222 | 1225 | 1231 | 1232 | 1236 | 1326 => Erro::Rede,
            267 => Erro::NaoEPasta,
            c => Erro::Outro(c),
        }
    }
    /// O que dizer, e o que fazer.
    pub fn frase(&self) -> (String, &'static str) {
        match self {
            Erro::SemPermissao => ("O Windows não deixa abrir esta pasta".into(), "Ela é de outra conta ou do próprio sistema."),
            Erro::NaoExiste => ("Esta pasta não está mais aqui".into(), "Ela foi apagada, movida ou mudou de nome."),
            Erro::SemDisco => ("O disco não está aqui".into(), "Ligue o pendrive ou o disco de novo: a pasta volta sozinha."),
            Erro::Rede => ("A rede não respondeu".into(), "O outro computador pode estar desligado ou pedindo senha."),
            Erro::NaoEPasta => ("Isto não é uma pasta".into(), ""),
            Erro::Outro(c) => (format!("O Windows não abriu esta pasta (erro {c})"), ""),
        }
    }
}

/* ---------------- os caminhos ---------------- */

fn largo(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// O caminho na forma que não tem o limite de 260 letras e aceita nome com ponto ou espaço no fim.
pub fn longo(p: &Path) -> PathBuf {
    let s = p.as_os_str().to_string_lossy();
    if s.starts_with(r"\\?\") || s.starts_with(r"\\.\") {
        return p.to_path_buf();
    }
    let mut novo = std::ffi::OsString::from(if s.starts_with(r"\\") { r"\\?\UNC" } else { r"\\?\" });
    if let Some(resto) = s.strip_prefix(r"\\") {
        novo.push(r"\");
        novo.push(resto);
    } else {
        novo.push(p.as_os_str());
    }
    PathBuf::from(novo)
}

/// A volta do `longo`: como a pessoa o lê.
fn curto(s: &str) -> String {
    match s.strip_prefix(r"\\?\UNC\") {
        Some(r) => format!(r"\\{r}"),
        None => s.strip_prefix(r"\\?\").unwrap_or(s).to_string(),
    }
}

/// O caminho de verdade de uma pasta aberta, com as junções desfeitas.
fn de_verdade(h: HANDLE) -> String {
    let mut b = vec![0u16; 512];
    loop {
        let n = unsafe { GetFinalPathNameByHandleW(h, &mut b, GETFINALPATHNAMEBYHANDLE_FLAGS(0)) } as usize;
        if n == 0 {
            return String::new();
        }
        if n < b.len() {
            return curto(&String::from_utf16_lossy(&b[..n]));
        }
        b.resize(n + 1, 0);
    }
}

/// Quando algo entrou na pasta ou saiu dela. A leitura e o aviso começam cada um na sua thread, e um arquivo
/// criado depois de uma e antes do outro não seria visto por ninguém: horas diferentes contam que houve um.
fn hora_da_pasta(h: HANDLE) -> u64 {
    let mut i = BY_HANDLE_FILE_INFORMATION::default();
    match unsafe { GetFileInformationByHandle(h, &mut i) } {
        Ok(()) => (i.ftLastWriteTime.dwHighDateTime as u64) << 32 | i.ftLastWriteTime.dwLowDateTime as u64,
        Err(_) => 0,
    }
}

/// `filho` é `pai`, ou está dentro dele?
pub fn dentro(pai: &str, filho: &str) -> bool {
    let limpo = |s: &str| s.trim_end_matches('\\').to_lowercase();
    let (p, f) = (limpo(pai), limpo(filho));
    !p.is_empty() && f.strip_prefix(&p).is_some_and(|r| r.is_empty() || r.starts_with('\\'))
}

/// A pasta aberta, solta sozinha.
struct Pasta(HANDLE);

impl Pasta {
    fn abrir(caminho: &Path, extras: FILE_FLAGS_AND_ATTRIBUTES) -> Result<Pasta, Erro> {
        // Uma letra sem barra ("D:") é a pasta corrente do disco, e não a raiz.
        let mut c = longo(caminho);
        if c.as_os_str().to_string_lossy().ends_with(':') {
            c.push(r"\");
        }
        // Ler a lista e poder esperar por ela; os outros continuam podendo tudo, até apagar.
        let h = unsafe { CreateFileW(PCWSTR(largo(&c).as_ptr()), FILE_LIST_DIRECTORY.0 | SYNCHRONIZE.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | extras, None) };
        h.map(Pasta).map_err(|_| Erro::do_windows(unsafe { GetLastError() }.0))
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/* ---------------- a leitura ---------------- */

/// Sem a janela do Windows pedindo para pôr um disco na unidade.
pub fn sem_perguntas() {
    use windows::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS};
    let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, None) };
}

/// Lê a pasta inteira. `parte` recebe o primeiro lote, se houver outro depois dele.
fn ler_aberta(h: HANDLE, na_rede: bool, para: &AtomicBool, mut parte: impl FnMut(&Dados)) -> Result<Dados, Erro> {
    let mut d = Dados::default();
    // De oito em oito, para os números do Windows caírem alinhados.
    let mut lote = vec![0u64; LOTE_CURTO / 8];
    let mut primeiro = true;
    loop {
        let mut s = Situacao { codigo: 0, bytes: 0 };
        let r = unsafe { NtQueryDirectoryFile(h, HANDLE::default(), std::ptr::null(), std::ptr::null(), &mut s, lote.as_mut_ptr().cast(), (lote.len() * 8) as u32, CLASSE, 0, std::ptr::null(), primeiro as u8) };
        if para.load(Ordering::Acquire) {
            return Err(Erro::Outro(995));
        }
        if r == ACABOU || r == NENHUM && primeiro {
            d.nomes.shrink_to_fit();
            d.itens.shrink_to_fit();
            return Ok(d);
        }
        if r < 0 {
            return Err(match unsafe { RtlNtStatusToDosError(NTSTATUS(r)) } {
                // Pedir a lista a um arquivo comum abre, e só aqui se descobre.
                87 if primeiro => Erro::NaoEPasta,
                c => Erro::do_windows(c),
            });
        }
        let cabe = lote.len() * 8;
        d.lote(unsafe { std::slice::from_raw_parts(lote.as_ptr().cast::<u8>(), s.bytes.min(cabe)) });
        if primeiro {
            primeiro = false;
            // Um lote que mal encheu é a pasta toda: não vale mostrar duas vezes.
            if s.bytes > cabe * 3 / 4 {
                parte(&d);
            }
            if !na_rede {
                lote = vec![0u64; LOTE / 8];
            }
        }
    }
}

fn na_rede(caminho: &Path) -> bool {
    let s = caminho.to_string_lossy();
    if s.starts_with(r"\\") {
        return true;
    }
    let raiz: Vec<u16> = s.chars().take(2).collect::<String>().encode_utf16().chain([0x5c, 0]).collect();
    unsafe { GetDriveTypeW(PCWSTR(raiz.as_ptr())) == 4 }
}

/// Lê aqui mesmo, sem thread.
#[cfg(test)]
pub fn ler(caminho: &Path) -> Result<Dados, Erro> {
    ler_aberta(Pasta::abrir(caminho, FILE_FLAGS_AND_ATTRIBUTES(0))?.0, na_rede(caminho), &AtomicBool::new(false), |_| ())
}

/// O que se quer ver, e como.
#[derive(Clone, Debug, PartialEq)]
pub struct Pedido {
    pub caminho: PathBuf,
    /// O caminho de verdade da pasta de onde se veio, se o item era uma junção.
    pub vindo_de: Option<String>,
    pub ordem: Ordem,
    pub inverso: bool,
    pub ocultos: bool,
    /// Sem mostrar o primeiro lote: é uma releitura do que já está na tela.
    pub calada: bool,
}

pub enum Chegou {
    /// O primeiro lote, já em ordem.
    Parte(Arc<Dados>, Vec<u32>),
    Pronta(Lida),
    Falhou(Erro),
}

pub struct Lida {
    /// Onde se está: outro caminho, se a junção voltava para trás.
    pub onde: PathBuf,
    pub real: String,
    pub dados: Arc<Dados>,
    pub ordem: Vec<u32>,
    pub levou: Duration,
    /// A hora da pasta antes da leitura: ver `hora_da_pasta`.
    pub hora: u64,
}

/// Uma leitura em andamento. Largada, para.
pub struct Leitura {
    para: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Leitura {
    pub fn nova(p: Pedido, dizer: impl Fn(Chegou) + Send + 'static) -> Leitura {
        let para = Arc::new(AtomicBool::new(false));
        let parou = para.clone();
        let thread = std::thread::Builder::new().name("matrix-pasta".into()).spawn(move || {
            sem_perguntas();
            let t = Instant::now();
            let feito = (|| {
                let mut aberta = Pasta::abrir(&p.caminho, FILE_FLAGS_AND_ATTRIBUTES(0))?;
                let (mut onde, real) = (p.caminho.clone(), de_verdade(aberta.0));
                // A junção leva a uma pasta de cima (ou a esta mesma): vai para ela, e não mais fundo.
                if p.vindo_de.as_ref().is_some_and(|de| dentro(&real, de)) {
                    onde = PathBuf::from(&real);
                    aberta = Pasta::abrir(&onde, FILE_FLAGS_AND_ATTRIBUTES(0))?;
                }
                let hora = hora_da_pasta(aberta.0);
                let dados = ler_aberta(aberta.0, na_rede(&onde), &parou, |d| {
                    if !p.calada {
                        dizer(Chegou::Parte(Arc::new(d.clone()), ordenar(d, p.ordem, p.inverso, p.ocultos)));
                    }
                })?;
                let ordem = ordenar(&dados, p.ordem, p.inverso, p.ocultos);
                Ok(Lida { onde, real, dados: Arc::new(dados), ordem, levou: t.elapsed(), hora })
            })();
            if !parou.load(Ordering::Acquire) {
                dizer(feito.map_or_else(Chegou::Falhou, Chegou::Pronta));
            }
        });
        Leitura { para, thread: thread.ok() }
    }
}

impl Drop for Leitura {
    fn drop(&mut self) {
        self.para.store(true, Ordering::Release);
        // Presa num disco ou numa rede que não responde, ela sai do pedido; sem pedido, isto não faz nada.
        if let Some(t) = self.thread.take().filter(|t| !t.is_finished()) {
            unsafe {
                let _ = CancelSynchronousIo(HANDLE(t.as_raw_handle()));
            }
        }
    }
}

/* ---------------- a ordem ---------------- */

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Ordem {
    #[default]
    Nome,
    Tipo,
    Data,
    Tamanho,
}

impl Ordem {
    pub const TODAS: [Ordem; 4] = [Ordem::Nome, Ordem::Tipo, Ordem::Data, Ordem::Tamanho];
    pub fn nome(self) -> &'static str {
        ["Nome", "Tipo", "Data", "Tamanho"][self as usize]
    }
    pub fn seguinte(self) -> Ordem {
        Self::TODAS[(self as usize + 1) % 4]
    }
}

/// O peso de uma letra na ordem: sinais, números e letras, sem diferença de maiúscula nem de acento.
fn peso(c: u16) -> u16 {
    const NUMERO: u16 = 0x200;
    const LETRA: u16 = 0x300;
    match c {
        0x61..=0x7a => LETRA + c - 0x61,
        0x41..=0x5a => LETRA + c - 0x41,
        0x30..=0x39 => NUMERO + 1 + c - 0x30,
        0..=0x7f => c,
        _ => match char::from_u32(c as u32).map(crate::smooth::busca::fold) {
            Some(f @ 'a'..='z') => LETRA + f as u16 - 0x61,
            Some(f) => (f as u32).saturating_add(0x400).min(0xffff) as u16,
            None => c,
        },
    }
}

/// O nome virado numa fila de números que se comparam direto: "2" antes de "10".
fn chave(nome: &[u16], para: &mut Vec<u16>) {
    let numero = |c: &u16| (0x30..=0x39).contains(c);
    let mut i = 0;
    while i < nome.len() {
        if !numero(&nome[i]) {
            para.push(peso(nome[i]));
            i += 1;
            continue;
        }
        let fim = i + nome[i..].iter().take_while(|c| numero(c)).count();
        let zeros = nome[i..fim].iter().take_while(|c| **c == 0x30).count().min(fim - i - 1);
        // Primeiro quantos algarismos ele tem, depois quais são.
        para.push(0x200);
        para.push((fim - i - zeros) as u16);
        para.extend(nome[i + zeros..fim].iter().map(|c| peso(*c)));
        i = fim;
    }
}

/// O que vem depois do último ponto; uma pasta não tem.
pub fn tipo<'a>(d: &'a Dados, i: usize) -> &'a [u16] {
    let n = d.letras(i);
    match n.iter().rposition(|c| *c == 0x2e) {
        Some(p) if p > 0 && !d.itens[i].pasta() => &n[p + 1..],
        _ => &[],
    }
}

/// A pasta em ordem: as pastas primeiro e, em cada parte, pelo que se pediu. Data e tamanho começam pelo
/// maior, que é o que se procura; empatados, vale o nome.
pub fn ordenar(d: &Dados, ordem: Ordem, inverso: bool, ocultos: bool) -> Vec<u32> {
    let mut chaves: Vec<u16> = Vec::with_capacity(d.nomes.len() + d.itens.len() * 4);
    struct Um {
        // As quatro primeiras letras decidem quase sempre, sem ir buscar o resto.
        comeco: u64,
        de: u32,
        ate: u32,
        i: u32,
    }
    let mut v: Vec<Um> = Vec::with_capacity(d.itens.len());
    for (i, t) in d.itens.iter().enumerate() {
        if t.oculto() && !ocultos {
            continue;
        }
        let de = chaves.len();
        if ordem == Ordem::Tipo {
            chave(tipo(d, i), &mut chaves);
            chaves.push(0);
        }
        chave(d.letras(i), &mut chaves);
        let comeco = (0..4).fold(0u64, |s, n| s << 16 | chaves.get(de + n).copied().unwrap_or(0) as u64);
        v.push(Um { comeco, de: de as u32, ate: chaves.len() as u32, i: i as u32 });
    }
    let pelo_nome = |a: &Um, b: &Um| {
        a.comeco.cmp(&b.comeco).then_with(|| chaves[a.de as usize..a.ate as usize].cmp(&chaves[b.de as usize..b.ate as usize])).then_with(|| d.letras(a.i as usize).cmp(d.letras(b.i as usize)))
    };
    v.sort_by(|a, b| {
        let (x, y) = (&d.itens[a.i as usize], &d.itens[b.i as usize]);
        let em_ordem = match ordem {
            Ordem::Data => y.data.cmp(&x.data),
            // O tamanho de uma pasta é outra conta (`arquivos_indice`): entre elas, o nome.
            Ordem::Tamanho if !x.pasta() => y.tamanho.cmp(&x.tamanho),
            _ => Ordem2::Equal,
        }
        .then_with(|| pelo_nome(a, b));
        y.pasta().cmp(&x.pasta()).then(if inverso { em_ordem.reverse() } else { em_ordem })
    });
    v.into_iter().map(|u| u.i).collect()
}

/// Os que têm todas as palavras da busca no nome, na mesma ordem. Sem diferença de acento nem maiúscula.
pub fn filtrar(d: &Dados, ordem: &[u32], busca: &str) -> Vec<u32> {
    let palavras: Vec<Vec<u16>> = busca.split_whitespace().map(|p| p.encode_utf16().map(peso).collect()).collect();
    if palavras.is_empty() {
        return ordem.to_vec();
    }
    let mut nome: Vec<u16> = Vec::with_capacity(260);
    ordem
        .iter()
        .copied()
        .filter(|&i| {
            nome.clear();
            nome.extend(d.letras(i as usize).iter().map(|c| peso(*c)));
            palavras.iter().all(|p| nome.len() >= p.len() && (0..=nome.len() - p.len()).any(|s| nome[s] == p[0] && nome[s..s + p.len()] == p[..]))
        })
        .collect()
}

/* ---------------- a pasta muda ---------------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aviso {
    Mudou,
    /// Não dá mais para ouvi-la: a pasta foi apagada ou o disco saiu.
    Perdeu,
}

/// Ouve uma pasta até ser largado. A pasta fica aberta, e um disco com algo aberto não sai pelo "remover com
/// segurança": quem tem a janela pergunta ao Windows por `alca` e larga antes.
pub struct Vigia {
    pub alca: usize,
    para: HANDLE,
    thread: Option<std::thread::JoinHandle<()>>,
}

// A alça é de um evento, que serve a qualquer thread.
unsafe impl Send for Vigia {}

impl Vigia {
    /// Abre fora daqui: numa rede lenta, isso demora. `pronto` recebe a pasta aberta e a
    /// hora dela, já com o aviso valendo.
    pub fn novo(caminho: PathBuf, dizer: impl Fn(Aviso) + Send + 'static, pronto: impl FnOnce(usize, u64) + Send + 'static) -> Option<Vigia> {
        let para = unsafe { CreateEventW(None, true, false, None) }.ok()?;
        let fim = para.0 as usize;
        let thread = std::thread::Builder::new().name("matrix-pasta-muda".into()).spawn(move || {
            sem_perguntas();
            let Ok(p) = Pasta::abrir(&caminho, FILE_FLAG_OVERLAPPED) else { return };
            unsafe { ouvir(p.0, HANDLE(fim as *mut _), dizer, pronto) };
        });
        if thread.is_err() {
            unsafe {
                let _ = CloseHandle(para);
            }
        }
        Some(Vigia { alca: 0, para, thread: Some(thread.ok()?) })
    }

    /// Larga e espera a pasta ser fechada, por pouco tempo: é a resposta ao "remover com segurança".
    pub fn largar_ja(mut self) {
        unsafe {
            let _ = SetEvent(self.para);
        }
        let ate = Instant::now() + Duration::from_millis(800);
        while self.thread.as_ref().is_some_and(|t| !t.is_finished()) && Instant::now() < ate {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.thread = self.thread.take().filter(|t| !t.is_finished());
    }
}

impl Drop for Vigia {
    fn drop(&mut self) {
        let (para, thread) = (self.para.0 as usize, self.thread.take());
        unsafe {
            let _ = SetEvent(self.para);
        }
        // O evento só pode ser fechado depois de a thread sair, e ela pode estar presa na rede.
        match thread.filter(|t| !t.is_finished()) {
            None => unsafe {
                let _ = CloseHandle(HANDLE(para as *mut _));
            },
            Some(t) => {
                let _ = std::thread::Builder::new().name("matrix-pasta-fim".into()).stack_size(64 << 10).spawn(move || {
                    let _ = t.join();
                    unsafe {
                        let _ = CloseHandle(HANDLE(para as *mut _));
                    }
                });
            }
        }
    }
}

unsafe fn ouvir(pasta: HANDLE, para: HANDLE, dizer: impl Fn(Aviso), pronto: impl FnOnce(usize, u64)) {
    let mut pronto = Some(pronto);
    let Ok(evento) = CreateEventW(None, true, false, None) else { return };
    let mut nomes = vec![0u32; 4096];
    let mudancas = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_ATTRIBUTES;
    loop {
        let mut o = OVERLAPPED { hEvent: evento, ..Default::default() };
        let _ = ResetEvent(evento);
        if ReadDirectoryChangesW(pasta, nomes.as_mut_ptr().cast(), (nomes.len() * 4) as u32, false, mudancas, None, Some(&mut o), None).is_err() {
            dizer(Aviso::Perdeu);
            break;
        }
        if let Some(f) = pronto.take() {
            f(pasta.0 as usize, hora_da_pasta(pasta));
        }
        let quem = WaitForMultipleObjects(&[para, evento], false, INFINITE);
        let mut n = 0;
        if quem != WAIT_EVENT(1) {
            let _ = CancelIoEx(pasta, Some(&o));
            // O Windows ainda escreve em `nomes` até confirmar que parou.
            let _ = GetOverlappedResult(pasta, &o, &mut n, true);
            break;
        }
        // Zero letras é "mudou tanto que não coube": também é mudança.
        if GetOverlappedResult(pasta, &o, &mut n, false).is_err() {
            dizer(Aviso::Perdeu);
            break;
        }
        dizer(Aviso::Mudou);
    }
    let _ = CloseHandle(evento);
}

/// Uma fila que se pode esperar, para os testes e a medição.
#[cfg(test)]
pub fn esperar(p: Pedido) -> (Leitura, mpsc::Receiver<(Instant, Chegou)>) {
    let (tx, rx) = mpsc::channel();
    (Leitura::nova(p, move |c| drop(tx.send((Instant::now(), c)))), rx)
}

#[cfg(test)]
pub mod testes {
    use super::*;

    /// Uma pasta de teste, apagada no fim.
    pub struct Rascunho(pub PathBuf);
    impl Rascunho {
        pub fn novo(nome: &str) -> Rascunho {
            let p = std::env::temp_dir().join(format!("matrix-arquivos-{nome}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(longo(&p));
            std::fs::create_dir_all(&p).unwrap();
            Rascunho(p)
        }
        fn por(&self, nome: &str, bytes: usize) -> PathBuf {
            let p = self.0.join(nome);
            std::fs::write(longo(&p), vec![1u8; bytes]).unwrap();
            p
        }
    }
    impl Drop for Rascunho {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(longo(&self.0));
        }
    }

    /// O bash liga nos filhos o privilégio de cópia de segurança, que lê até o que é proibido. No Matrix ele
    /// está desligado, e o teste tem de ver o mesmo que a pessoa.
    pub fn sem_copia_de_seguranca() {
        use windows::Win32::Security::*;
        use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        unsafe {
            let (mut t, mut quem) = (HANDLE::default(), LUID::default());
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &mut t).unwrap();
            LookupPrivilegeValueW(None, SE_BACKUP_NAME, &mut quem).unwrap();
            let p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: quem, Attributes: TOKEN_PRIVILEGES_ATTRIBUTES(0) }] };
            let _ = AdjustTokenPrivileges(t, false, Some(&p), 0, None, None);
            let _ = CloseHandle(t);
        }
    }

    fn pedido(p: &Path) -> Pedido {
        Pedido { caminho: p.into(), vindo_de: None, ordem: Ordem::Nome, inverso: false, ocultos: false, calada: false }
    }
    fn ate_o_fim(p: Pedido) -> Result<Lida, Erro> {
        let (_l, rx) = esperar(p);
        loop {
            match rx.recv_timeout(Duration::from_secs(20)).unwrap().1 {
                Chegou::Parte(..) => {}
                Chegou::Pronta(l) => return Ok(l),
                Chegou::Falhou(e) => return Err(e),
            }
        }
    }
    fn nomes(d: &Dados, o: &[u32]) -> Vec<String> {
        o.iter().map(|i| d.nome(*i as usize)).collect()
    }
    fn de(lista: &[(&str, bool, u64, i64)]) -> Dados {
        let mut d = Dados::default();
        for (n, pasta, t, quando) in lista {
            d.por(&n.encode_utf16().collect::<Vec<_>>(), if *pasta { 0x10 } else { 0x80 }, *t, *quando, 0);
        }
        d
    }

    #[test]
    fn a_ordem_e_a_que_a_pessoa_espera() {
        let d = de(&[("foto 10.png", false, 5, 3), ("Foto 2.png", false, 9, 1), ("água.txt", false, 1, 2), ("zebra", true, 0, 9), ("Ato", true, 0, 1), ("foto 02.png", false, 7, 5), ("azul.txt", false, 9, 9), ("b.TXT", false, 2, 8)]);
        let v = |o, inv| nomes(&d, &ordenar(&d, o, inv, false));
        assert_eq!(v(Ordem::Nome, false), ["Ato", "zebra", "água.txt", "azul.txt", "b.TXT", "Foto 2.png", "foto 02.png", "foto 10.png"]);
        assert_eq!(v(Ordem::Nome, true)[..3], ["zebra", "Ato", "foto 10.png"], "a pasta continua em cima de cabeça para baixo");
        assert_eq!(v(Ordem::Data, false), ["zebra", "Ato", "azul.txt", "b.TXT", "foto 02.png", "foto 10.png", "água.txt", "Foto 2.png"]);
        assert_eq!(v(Ordem::Tamanho, false), ["Ato", "zebra", "azul.txt", "Foto 2.png", "foto 02.png", "foto 10.png", "b.TXT", "água.txt"]);
        assert_eq!(v(Ordem::Tipo, false), ["Ato", "zebra", "Foto 2.png", "foto 02.png", "foto 10.png", "água.txt", "azul.txt", "b.TXT"]);
    }

    #[test]
    fn a_busca_acha_pedacos_sem_acento_e_na_ordem() {
        let d = de(&[("Ação 2.mkv", false, 0, 0), ("acao final.mkv", false, 0, 0), ("Reação.txt", false, 0, 0), ("x", false, 0, 0)]);
        let o = ordenar(&d, Ordem::Nome, false, false);
        assert_eq!(nomes(&d, &filtrar(&d, &o, "ACAO")), ["Ação 2.mkv", "acao final.mkv", "Reação.txt"]);
        assert_eq!(nomes(&d, &filtrar(&d, &o, "mkv acao")), ["Ação 2.mkv", "acao final.mkv"]);
        assert_eq!(filtrar(&d, &o, "  "), o);
        assert!(filtrar(&d, &o, "nome maior do que qualquer um deles").is_empty());
    }

    /// Um lote cortado ou estragado não lê fora dele.
    #[test]
    fn um_lote_cortado_nao_derruba() {
        let mut d = Dados::default();
        d.lote(&[]);
        d.lote(&[0xff; 67]);
        let mut b = vec![0u8; 80];
        b[60] = 200;
        d.lote(&b);
        assert!(d.itens.is_empty());
        b[60] = 4;
        b[0] = 0xff;
        b[68] = 0x61;
        b[70] = 0x62;
        d.lote(&b);
        assert_eq!(d.nome(0), "ab");
    }

    #[test]
    fn le_a_mesma_pasta_que_o_windows_da() {
        let r = Rascunho::novo("mesma");
        for n in 0..900 {
            r.por(&format!("um nome comprido para passar do primeiro lote {n}.txt"), n % 7);
        }
        std::fs::create_dir(r.0.join("dentro")).unwrap();
        let (_l, rx) = esperar(pedido(&r.0));
        let mut partes = 0;
        let l = loop {
            match rx.recv_timeout(Duration::from_secs(20)).unwrap().1 {
                Chegou::Parte(d, o) => {
                    partes += 1;
                    assert!(!o.is_empty() && o.len() == d.itens.len() && d.itens.len() < 901);
                }
                Chegou::Pronta(l) => break l,
                Chegou::Falhou(e) => panic!("{e:?}"),
            }
        };
        assert_eq!(partes, 1, "uma pasta grande mostra o começo antes do fim");
        let mut meus: Vec<_> = (0..l.dados.itens.len()).map(|i| (l.dados.nome(i), l.dados.itens[i].tamanho, l.dados.itens[i].pasta())).collect();
        let mut dele: Vec<_> = std::fs::read_dir(&r.0).unwrap().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().unwrap().len(), e.path().is_dir())).collect();
        meus.sort();
        dele.sort();
        assert_eq!(meus, dele);
        assert_eq!(l.ordem.len(), 901);
        assert_eq!(l.dados.nome(l.ordem[0] as usize), "dentro");
        assert_eq!(l.onde, r.0);
    }

    #[test]
    fn vazia_escondido_caminho_longo_e_o_que_nao_abre() {
        sem_copia_de_seguranca();
        let r = Rascunho::novo("casos");
        assert!(ate_o_fim(pedido(&r.0)).unwrap().ordem.is_empty());
        let e = r.por("escondido.txt", 1);
        r.por("à vista.txt", 1);
        let nome = largo(&e);
        unsafe { SetFileAttributesW(PCWSTR(nome.as_ptr()), FILE_ATTRIBUTE_HIDDEN).unwrap() };
        assert_eq!(ate_o_fim(pedido(&r.0)).unwrap().ordem.len(), 1);
        assert_eq!(ate_o_fim(Pedido { ocultos: true, ..pedido(&r.0) }).unwrap().ordem.len(), 2);
        // Bem além das 260 letras.
        let mut fundo = r.0.clone();
        for _ in 0..8 {
            fundo.push("uma pasta de nome comprido para passar do limite antigo");
        }
        std::fs::create_dir_all(longo(&fundo)).unwrap();
        std::fs::write(longo(&fundo.join("lá no fundo.txt")), b"x").unwrap();
        assert!(fundo.as_os_str().len() > 400);
        let l = ate_o_fim(pedido(&fundo)).unwrap();
        assert_eq!(nomes(&l.dados, &l.ordem), ["lá no fundo.txt"]);
        // Um nome que o Windows comum não abriria.
        std::fs::create_dir(longo(&r.0).join("ponto no fim.")).unwrap();
        assert!(ate_o_fim(pedido(&r.0.join("ponto no fim."))).unwrap().ordem.is_empty());
        assert_eq!(ate_o_fim(pedido(&r.0.join("não há"))).err(), Some(Erro::NaoExiste));
        assert_eq!(ate_o_fim(pedido(&r.0.join("à vista.txt"))).err(), Some(Erro::NaoEPasta));
        assert_eq!(ate_o_fim(pedido(Path::new(r"C:\System Volume Information"))).err(), Some(Erro::SemPermissao));
        // Uma letra sem disco nenhum.
        let livre = ('A'..='Z').rev().find(|l| !Path::new(&format!(r"{l}:\")).exists() && unsafe { GetLogicalDrives() } & 1 << (*l as u32 - 65) == 0).unwrap();
        assert_eq!(ate_o_fim(pedido(Path::new(&format!(r"{livre}:\")))).err(), Some(Erro::NaoExiste));
    }

    /// Entrar numa junção que volta não aprofunda o caminho.
    #[test]
    fn a_juncao_que_volta_nao_faz_laco() {
        let r = Rascunho::novo("juncao");
        let dentro_dela = r.0.join("a").join("b");
        std::fs::create_dir_all(&dentro_dela).unwrap();
        std::fs::create_dir(r.0.join("fora")).unwrap();
        let ligar = |de: PathBuf, para: &Path| assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(de).arg(para).output().unwrap().status.success());
        ligar(dentro_dela.join("volta"), &r.0);
        ligar(dentro_dela.join("outra"), &r.0.join("fora"));
        let b = ate_o_fim(pedido(&dentro_dela)).unwrap();
        assert!(b.dados.itens.iter().all(|t| t.ligacao() && t.pasta()));
        let ir = |nome: &str| ate_o_fim(Pedido { vindo_de: Some(b.real.clone()), ..pedido(&dentro_dela.join(nome)) }).unwrap();
        let volta = ir("volta");
        assert!(volta.onde.to_string_lossy().eq_ignore_ascii_case(&volta.real) && dentro(&volta.real, &b.real), "{:?}", volta.onde);
        assert_eq!(nomes(&volta.dados, &volta.ordem), ["a", "fora"]);
        assert_eq!(ir("outra").onde, dentro_dela.join("outra"), "a que não volta continua no caminho dela");
        // As junções saem antes, para o rascunho apagar só o que é dele.
        std::fs::remove_dir(dentro_dela.join("volta")).unwrap();
        std::fs::remove_dir(dentro_dela.join("outra")).unwrap();
    }

    #[test]
    fn dentro_e_so_dentro() {
        assert!(dentro(r"C:\a", r"c:\A\b") && dentro(r"C:\", r"C:\x") && dentro(r"C:\a\", r"C:\a"));
        assert!(!dentro(r"C:\a", r"C:\ab") && !dentro("", r"C:\"));
        assert_eq!(longo(Path::new(r"\\pc\pasta")), PathBuf::from(r"\\?\UNC\pc\pasta"));
        assert_eq!(curto(r"\\?\UNC\pc\pasta"), r"\\pc\pasta");
        assert_eq!(curto(r"\\?\C:\x"), r"C:\x");
    }

    #[test]
    fn a_pasta_avisa_quando_muda_e_quando_some() {
        let r = Rascunho::novo("muda");
        let p = r.0.join("ouvida");
        std::fs::create_dir(&p).unwrap();
        let (tx, rx) = mpsc::channel();
        let (px, pronto) = mpsc::channel();
        let v = Vigia::novo(p.clone(), move |a| drop(tx.send(a)), move |h, _| drop(px.send(h))).unwrap();
        assert!(pronto.recv_timeout(Duration::from_secs(5)).unwrap() != 0);
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(p.join("novo.txt"), b"x").unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Aviso::Mudou));
        std::fs::remove_file(p.join("novo.txt")).unwrap();
        // Apagada com a gente ouvindo: o aviso chega, e ela some de verdade.
        std::fs::remove_dir(&p).unwrap();
        let ate = Instant::now() + Duration::from_secs(5);
        while rx.recv_timeout(ate.saturating_duration_since(Instant::now())).expect("a pasta apagada não avisou") != Aviso::Perdeu {}
        drop(v);
        assert!(!p.exists());
        // Largada, a pasta fica livre na hora.
        let v = Vigia::novo(r.0.clone(), |_| (), |_, _| ()).unwrap();
        v.largar_ja();
        std::fs::rename(&r.0, r.0.with_extension("outra")).unwrap();
        std::fs::rename(r.0.with_extension("outra"), &r.0).unwrap();
    }

    /// Largar uma leitura não espera por ela.
    #[test]
    fn largar_nao_segura() {
        let t = Instant::now();
        for _ in 0..40 {
            drop(Leitura::nova(pedido(Path::new(r"C:\Windows\System32")), |_| ()));
        }
        assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    }

    /// MATRIX_MEDIR=pasta cargo test medir_o_motor -- --ignored --nocapture
    /// A pasta recebe as de teste (100, 10 mil e 100 mil arquivos), feitas uma vez.
    #[test]
    #[ignore]
    fn medir_o_motor() {
        use windows::Win32::Storage::FileSystem::{FindFirstFileW, FindNextFileW, WIN32_FIND_DATAW};
        let raiz = PathBuf::from(std::env::var("MATRIX_MEDIR").unwrap());
        for quantos in [100usize, 10_000, 100_000] {
            let p = raiz.join(quantos.to_string());
            if !p.join("pronta").exists() {
                std::fs::create_dir_all(&p).unwrap();
                for n in 0..quantos - 1 {
                    let nome = format!("{} {}.{}", ["Foto da viagem", "Relatório", "captura", "Ação", "nota"][n % 5], n.wrapping_mul(7919) % quantos, ["png", "txt", "mkv", "zip", "log"][n % 5]);
                    if !p.join(&nome).exists() {
                        std::fs::write(p.join(nome), vec![0u8; n % 9]).unwrap();
                    }
                }
                std::fs::write(p.join("pronta"), b"").unwrap();
            }
            let ms = |d: Duration| d.as_secs_f64() * 1000.;
            let mut t: [Vec<f64>; 6] = Default::default();
            let mut memoria = 0;
            for rodada in 0..23 {
                let caminho = p.clone();
                let mut achou = || {
                    let ini = Instant::now();
                    let filtro: Vec<u16> = largo(&caminho.join("*"));
                    let mut d = WIN32_FIND_DATAW::default();
                    let mut nomes = Vec::new();
                    unsafe {
                        let h = FindFirstFileW(PCWSTR(filtro.as_ptr()), &mut d).unwrap();
                        let um = ini.elapsed();
                        loop {
                            let n = d.cFileName.iter().position(|c| *c == 0).unwrap_or(260);
                            nomes.push((d.cFileName[..n].to_vec(), d.dwFileAttributes, d.nFileSizeLow));
                            if FindNextFileW(h, &mut d).is_err() {
                                break;
                            }
                        }
                        let _ = FindClose(h);
                        (um, ini.elapsed(), nomes.len())
                    }
                };
                // Alternados, e os três primeiros ficam de fora.
                let (a, b, n) = achou();
                assert!(n >= quantos);
                let ini = Instant::now();
                let d = ler(&p).unwrap();
                let lido = ini.elapsed();
                memoria = d.bytes();
                let ini = Instant::now();
                let (_l, rx) = esperar(pedido(&p));
                let mut primeira = None;
                let fim = loop {
                    let (quando, c) = rx.recv().unwrap();
                    primeira.get_or_insert(quando - ini);
                    if let Chegou::Pronta(l) = c {
                        assert_eq!(l.ordem.len(), quantos);
                        break quando - ini;
                    }
                };
                let ini = Instant::now();
                let o = ordenar(&d, Ordem::Nome, false, false);
                std::hint::black_box(filtrar(&d, &o, "foto 77"));
                let procurar = ini.elapsed();
                if rodada >= 3 {
                    for (v, x) in t.iter_mut().zip([a, b, lido, primeira.unwrap(), fim, procurar]) {
                        v.push(ms(x));
                    }
                }
            }
            for (v, nome) in t.iter_mut().zip(["FindFirstFileW, primeiro nome", "FindFirstFileW, todos", "motor, todos", "motor na thread, primeira linha em ordem", "motor na thread, tudo em ordem", "pôr em ordem e buscar"]) {
                v.sort_by(f64::total_cmp);
                println!("{quantos:>6}  {nome:<42} mediana {:>8.3} ms  pior {:>8.3} ms", v[v.len() / 2], v[v.len() - 1]);
            }
            println!("{quantos:>6}  memória da lista {} KB", memoria >> 10);
        }
    }
}

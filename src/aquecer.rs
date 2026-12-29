//! ABRIR JOGO SEM ESPERAR O DISCO. O que um jogo lê para abrir é quase sempre a mesma coisa. O Matrix anota da primeira
//! vez (que arquivos, que trechos), e das outras traz tudo para a RAM no clique, ao lado da abertura: o jogo leva uns
//! 300 ms até pedir o primeiro, e 400 MB chegam em 50.
//!
//! SÓ OS DADOS. Trazer também os programas e bibliotecas foi medido: mais que o dobro de leitura, e nenhum ganho.
//!
//! NADA ENTRA NO JOGO, e por isso vale para todos: 32 bits, com proteção, de qualquer loja. Quem conta o que foi lido é o
//! Windows (o provedor `Kernel-File`), e só enquanto um jogo sem receita abre.
//!
//! A RAM NÃO FICA PRESA: o trecho entra na reserva de arquivos do Windows, que a devolve a quem precisar.
//!
//! A receita guarda só caminhos e trechos da pasta do jogo.
use std::{collections::HashMap, os::windows::{ffi::OsStrExt, io::AsRawHandle}, path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering::*}, time::{Duration, Instant}};
use windows::{core::*, Win32::{Foundation::*, Storage::FileSystem::QueryDosDeviceW, System::{Diagnostics::Etw::*, Memory::*, SystemInformation::*, Threading::GetCurrentProcess}}};

/// O máximo que uma receita traz.
const MAXIMO: u64 = 2 << 30;
/// Com menos RAM livre que isto, o jogo precisa dela mais do que da pressa.
const RAM: u64 = 6 << 30;
const VERSAO: &str = "1";

#[derive(Clone, Debug, PartialEq)]
pub struct Trecho { pub arquivo: String, pub de: u64, pub n: u64 }
fn programa(p: &str) -> bool { let p = p.to_lowercase(); p.ends_with(".exe") || p.ends_with(".dll") }

fn receita(alvo: &str) -> Option<PathBuf> {
    let h = alvo.to_lowercase().bytes().fold(0xCBF2_9CE4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01B3));
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Vitrine").join("abertura").join(format!("{h:016x}.txt")))
}
fn ler(alvo: &str) -> Option<Vec<Trecho>> { de_texto(&std::fs::read_to_string(receita(alvo)?).ok()?) }
fn de_texto(t: &str) -> Option<Vec<Trecho>> {
    let mut l = t.lines();
    if l.next() != Some(VERSAO) { return None; }
    Some(l.filter_map(|l| { let mut c = l.splitn(3, '\t'); Some(Trecho { de: c.next()?.parse().ok()?, n: c.next()?.parse().ok()?, arquivo: c.next()?.into() }) }).collect())
}
fn em_texto(v: &[Trecho]) -> String { std::iter::once(format!("{VERSAO}\n")).chain(v.iter().map(|t| format!("{}\t{}\t{}\n", t.de, t.n, t.arquivo))).collect() }
/// A receita existe e é desta versão do jogo: uma atualização muda os arquivos, e ela é anotada de novo. No de loja não há
/// data para olhar, e ela vale menos tempo.
fn em_dia(alvo: &str) -> bool {
    let quando = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
    receita(alvo).and_then(|p| quando(&p)).is_some_and(|r| quando(Path::new(alvo)).is_none_or(|j| j <= r) && r.elapsed().is_ok_and(|t| t < Duration::from_secs(if Path::new(alvo).is_file() { 60 } else { 14 } * 86400)))
}
/// O jogo vai abrir agora. `loja`: quem o abre é o cliente dela, e ele demora mais a aparecer.
pub fn abrindo(alvo: &str, raiz: &Path, loja: bool) {
    if em_dia(alvo) { no_clique(alvo); } else { anotar(alvo, raiz, Duration::from_secs(if loja { 90 } else { 15 })); }
}

/// Junta os vizinhos e põe tudo na ordem em que o jogo precisou, até o máximo.
fn juntar(lidos: Vec<Trecho>) -> Vec<Trecho> {
    let mut por: HashMap<String, Vec<(u64, u64, usize)>> = HashMap::new();
    for (i, t) in lidos.into_iter().enumerate() { por.entry(t.arquivo).or_default().push((t.de, t.de + t.n, i)); }
    let mut todos: Vec<(usize, Trecho)> = Vec::new();
    for (arquivo, mut v) in por {
        v.sort_unstable();
        let mut j: Vec<(u64, u64, usize)> = Vec::new();
        for (de, ate, i) in v { match j.last_mut() { Some(u) if de <= u.1 + 65536 => { u.1 = u.1.max(ate); u.2 = u.2.min(i); } _ => j.push((de, ate, i)) } }
        todos.extend(j.into_iter().map(|(de, ate, i)| (i, Trecho { arquivo: arquivo.clone(), de, n: ate - de })));
    }
    todos.sort_unstable_by_key(|t| t.0);
    let mut resta = MAXIMO;
    todos.into_iter().map_while(|(_, mut t)| { t.n = t.n.min(resta); resta -= t.n; (t.n != 0).then_some(t) }).collect()
}

/* ---------------- trazer para a RAM ---------------- */

struct Mapa { m: HANDLE, v: MEMORY_MAPPED_VIEW_ADDRESS }
impl Drop for Mapa { fn drop(&mut self) { unsafe { if !self.v.Value.is_null() { let _ = UnmapViewOfFile(self.v); } let _ = CloseHandle(self.m); } } }
fn mapear(f: &std::fs::File, de: u64, n: usize) -> Option<Mapa> {
    unsafe {
        let m = CreateFileMappingW(HANDLE(f.as_raw_handle()), None, PAGE_READONLY, 0, 0, None).ok()?;
        let v = MapViewOfFile(m, FILE_MAP_READ, (de >> 32) as u32, de as u32, n);
        let r = Mapa { m, v };
        (!r.v.Value.is_null()).then_some(r)
    }
}
fn trazer(t: &Trecho) -> u64 {
    let Ok(f) = std::fs::File::open(&t.arquivo) else { return 0 };
    let Ok(tam) = f.metadata().map(|m| m.len()) else { return 0 };
    // O arquivo pode ter mudado numa atualização: só o que ainda existe.
    let (de, ate) = (t.de & !65535, (t.de + t.n).min(tam));
    if de >= ate { return 0; }
    let n = (ate - de) as usize;
    let Some(m) = mapear(&f, de, n) else { return 0 };
    let r = [WIN32_MEMORY_RANGE_ENTRY { VirtualAddress: m.v.Value, NumberOfBytes: n }];
    unsafe { let _ = PrefetchVirtualMemory(GetCurrentProcess(), &r, 0); }
    n as u64
}
/// Muda a cada clique: o que ainda se trazia para o jogo de antes para.
static VEZ: AtomicU64 = AtomicU64::new(0);
fn cabe() -> bool { let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() }; unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() && m.ullAvailPhys > RAM }
/// Num HD, a cabeça do disco pularia entre os ajudantes e o jogo: um só, em ordem.
fn ajudantes(arquivo: &str) -> usize {
    use windows::Win32::{Storage::FileSystem::*, System::{Ioctl::*, IO::DeviceIoControl}};
    let Some(disco) = arquivo.get(..2).filter(|d| d.ends_with(':')) else { return 1 };
    unsafe {
        let Ok(h) = CreateFileW(&HSTRING::from(format!("\\\\.\\{disco}")), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) else { return 1 };
        let q = STORAGE_PROPERTY_QUERY { PropertyId: StorageDeviceSeekPenaltyProperty, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
        let (mut d, mut n) = (DEVICE_SEEK_PENALTY_DESCRIPTOR::default(), 0);
        let ok = DeviceIoControl(h, IOCTL_STORAGE_QUERY_PROPERTY, Some(&q as *const _ as _), std::mem::size_of_val(&q) as u32, Some(&mut d as *mut _ as _), std::mem::size_of_val(&d) as u32, Some(&mut n), None).is_ok();
        let _ = CloseHandle(h);
        if ok && !d.IncursSeekPenalty.as_bool() { 6 } else { 1 }
    }
}
/// Traz a receita de `alvo`. Devolve os bytes, ou `None` se não há receita.
fn aquecer(alvo: &str, vez: u64) -> Option<u64> {
    let v = ler(alvo)?;
    let n = ajudantes(&v.first()?.arquivo);
    if !cabe() { return Some(0); }
    // Pedaços de 16 MB, na ordem em que o jogo os lê.
    let v: Vec<Trecho> = v.into_iter().flat_map(|t| (0..t.n.div_ceil(16 << 20)).map(move |i| Trecho { arquivo: t.arquivo.clone(), de: t.de + (i << 24), n: t.n.saturating_sub(i << 24).min(16 << 20) })).collect();
    let (i, soma) = (AtomicU64::new(0), AtomicU64::new(0));
    std::thread::scope(|s| for _ in 0..n { s.spawn(|| while let Some(t) = v.get(i.fetch_add(1, Relaxed) as usize) { if VEZ.load(Relaxed) != vez { break; } soma.fetch_add(trazer(t), Relaxed); }); });
    Some(soma.into_inner())
}
/// O clique: tudo para este jogo, já, ao lado da abertura dele.
fn no_clique(alvo: &str) {
    let (alvo, vez) = (alvo.to_string(), VEZ.fetch_add(1, AcqRel) + 1);
    std::thread::spawn(move || { let t = Instant::now(); if let Some(n) = aquecer(&alvo, vez) { eprintln!("aquecer: {} MB em {:.0} ms", n >> 20, t.elapsed().as_secs_f64() * 1e3); } });
}
/* ---------------- anotar a receita ---------------- */

const ARQUIVOS: GUID = GUID::from_u128(0xEDD08927_9CC4_4E65_B970_C2560FB5C289);
const SESSAO: &str = "Matrix.Abertura";
#[derive(Default)]
struct Anotado { nomes: Vec<String>, abertos: HashMap<u64, u32>, /** (processo, o número do nome, de, quanto): o PC inteiro passa por aqui, e só no fim se sabe quem é o jogo. */ lidos: Vec<(u32, u32, u64, u64)>, /** Os que não se traz: escritos, abertos só para um, ou lidos sem passar pela reserva do Windows. */ fora: std::collections::HashSet<u32>, cheio: bool }
#[repr(C)]
struct Propriedades { p: EVENT_TRACE_PROPERTIES, nome: [u16; 64] }
fn propriedades() -> Propriedades {
    let mut p: Propriedades = unsafe { std::mem::zeroed() };
    p.p.Wnode.BufferSize = std::mem::size_of::<Propriedades>() as u32;
    p.p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.p.Wnode.ClientContext = 1;
    p.p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    (p.p.BufferSize, p.p.MinimumBuffers, p.p.MaximumBuffers, p.p.FlushTimer) = (128, 64, 512, 1);
    p.p.LoggerNameOffset = std::mem::offset_of!(Propriedades, nome) as u32;
    p
}
unsafe extern "system" fn evento(e: *mut EVENT_RECORD) {
    let e = &*e;
    let a = &mut *(e.UserContext as *mut Anotado);
    let d = std::slice::from_raw_parts(e.UserData as *const u8, if e.UserData.is_null() { 0 } else { e.UserDataLength as usize });
    let q = |i: usize| d.get(i..i + 8).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or_default()));
    if e.EventHeader.EventDescriptor.Version == 0 { return; }
    match e.EventHeader.EventDescriptor.Id {
        12 if d.len() > 34 => {
            let nome: Vec<u16> = d[32..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
            let nome = String::from_utf16_lossy(&nome);
            let (jeito, divide) = (q(16) >> 32, q(24) >> 32);
            const SEM_RESERVA: u64 = 8;
            const LER_JUNTO: u64 = 1;
            if jeito & SEM_RESERVA != 0 || divide & LER_JUNTO == 0 { a.fora.insert(a.nomes.len() as u32); }
            a.abertos.insert(q(8), a.nomes.len() as u32);
            a.nomes.push(nome);
        }
        16 if d.len() >= 40 => if let Some(n) = a.abertos.get(&q(16)) { a.fora.insert(*n); },
        15 if d.len() >= 40 => if a.lidos.len() >= 2_000_000 { a.cheio = true; } else if let Some(n) = a.abertos.get(&q(16)) { a.lidos.push((e.EventHeader.ProcessId, *n, q(0), q(32) >> 32)); },
        _ => {}
    }
}
/// `\Device\HarddiskVolume3` → `C:`.
fn discos() -> Vec<(String, String)> {
    ('A'..='Z').filter_map(|l| unsafe {
        let mut b = [0u16; 300];
        let n = QueryDosDeviceW(&HSTRING::from(format!("{l}:")), Some(&mut b));
        (n > 0).then(|| (String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]) + "\\", format!("{l}:\\")))
    }).collect()
}
/// O programa deste processo, se ele ainda vive.
fn programa_de(pid: u32) -> Option<String> {
    use windows::Win32::System::Threading::*;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok().map(|_| String::from_utf16_lossy(&b[..n as usize]))
    }
}
/// Menos que isto é configuração, registro ou save: não pesa, e o jogo pode querer o arquivo só para ele.
const PEQUENO: u64 = 1 << 20;
/// Do que se anotou, o que o jogo leu na pasta dele. O JOGO É QUEM RODA DE LÁ: um antivírus, a busca do Windows e o cliente
/// da loja também leem a pasta. Um que já fechou não conta: a abertura que não vingou não ensina nada.
fn deste_jogo(a: Anotado, raiz: &Path, discos: &[(String, String)], programa_de: impl Fn(u32) -> Option<String>, tamanho: impl Fn(&str) -> u64) -> Vec<Trecho> {
    let dos = |p: &str| discos.iter().find_map(|(d, l)| p.strip_prefix(d.as_str()).map(|r| format!("{l}{r}")));
    let raiz = format!("{}\\", raiz.to_string_lossy().trim_end_matches('\\').to_lowercase());
    let dela = |p: &str| p.to_lowercase().starts_with(&raiz);
    // O mesmo arquivo aberto duas vezes tem dois números: escrito num deles, não serve em nenhum.
    let fora: std::collections::HashSet<&String> = a.fora.iter().map(|n| &a.nomes[*n as usize]).collect();
    let (mut donos, mut bons): (HashMap<u32, bool>, HashMap<u32, Option<String>>) = Default::default();
    let mut lidos = Vec::new();
    for (pid, p, de, n) in a.lidos {
        if n == 0 || !*donos.entry(pid).or_insert_with(|| programa_de(pid).is_some_and(|p| dela(&p))) { continue; }
        let arquivo = bons.entry(p).or_insert_with(|| { let p = &a.nomes[p as usize]; dos(p).filter(|d| dela(d) && !programa(d) && !fora.contains(p) && tamanho(d) >= PEQUENO) });
        if let Some(arquivo) = arquivo { lidos.push(Trecho { arquivo: arquivo.clone(), de, n }); }
    }
    juntar(lidos)
}
/// Uma sessão que tenha sobrado de um Matrix que caiu continuaria ouvindo o disco para sempre.
pub fn limpar() { unsafe { let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), &HSTRING::from(SESSAO), &mut propriedades().p, EVENT_TRACE_CONTROL_STOP); } }
/// Anota os primeiros segundos desta abertura, sem fazer ninguém esperar.
fn anotar(alvo: &str, raiz: &Path, tempo: Duration) {
    // Um por vez: com outro jogo sendo anotado, este fica para a próxima abertura.
    static ANOTANDO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    struct Livre;
    impl Drop for Livre { fn drop(&mut self) { ANOTANDO.store(false, SeqCst); } }
    if ANOTANDO.swap(true, SeqCst) { return; }
    let livre = Livre;
    let (alvo, raiz) = (alvo.to_string(), raiz.to_path_buf());
    std::thread::spawn(move || unsafe {
        let _livre = livre;
        let nome = HSTRING::from(SESSAO);
        limpar();
        let (mut p, mut s) = (propriedades(), CONTROLTRACE_HANDLE::default());
        if StartTraceW(&mut s, &nome, &mut p.p) != ERROR_SUCCESS { return; }
        // Nomes, aberturas, leituras e escritas.
        if EnableTraceEx2(s, &ARQUIVOS, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, 4, 0x10 | 0x80 | 0x100 | 0x200, 0, 0, None) == ERROR_SUCCESS {
            let mut a = Box::<Anotado>::default();
            let mut l = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(nome.as_ptr() as *mut _), Context: &mut *a as *mut _ as *mut _, ..Default::default() };
            l.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            l.Anonymous2.EventRecordCallback = Some(evento);
            let h = OpenTraceW(&mut l);
            if h.Value != u64::MAX {
                let fim = std::thread::spawn(move || { std::thread::sleep(tempo); let mut p = propriedades(); let _ = ControlTraceW(s, PCWSTR::null(), &mut p.p, EVENT_TRACE_CONTROL_STOP); p.p.EventsLost + p.p.RealTimeBuffersLost });
                let _ = ProcessTrace(&[h], None, None);
                let _ = CloseTrace(h);
                let perdidos = fim.join().unwrap_or(1);
                // Uma receita pela metade valeria semanas: sem tudo, tenta-se de novo na próxima.
                if perdidos != 0 || a.cheio { eprintln!("aquecer: anotação incompleta ({perdidos} perdidos)"); return; }
                let v = deste_jogo(*a, &raiz, &discos(), programa_de, |p| std::fs::metadata(p).map_or(0, |m| m.len()));
                if let Some(p) = receita(&alvo).filter(|_| !v.is_empty()) {
                    let _ = p.parent().map(std::fs::create_dir_all);
                    let novo = p.with_extension("novo");
                    if std::fs::write(&novo, em_texto(&v)).is_ok() { let _ = std::fs::rename(&novo, &p); }
                    eprintln!("aquecer: receita de {} arquivos e {} MB", v.len(), v.iter().map(|t| t.n).sum::<u64>() >> 20);
                }
                return;
            }
        }
        let _ = ControlTraceW(s, PCWSTR::null(), &mut propriedades().p, EVENT_TRACE_CONTROL_STOP);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(a: &str, de: u64, n: u64) -> Trecho { Trecho { arquivo: a.into(), de, n } }
    #[test]
    fn a_receita_vai_e_volta() {
        let v = vec![t("C:\\a b\\x.bin", 0, 1), t("C:\\ç\\d.bin", 65536, 99)];
        assert_eq!(de_texto(&em_texto(&v)), Some(v));
        assert!(de_texto("0\n1\t2\tx").is_none() && de_texto("").is_none());
    }
    #[test]
    fn os_vizinhos_se_juntam_na_ordem_de_uso_e_ha_um_teto() {
        assert_eq!(juntar(vec![t("b", 9 << 20, 5), t("a", 0, 10), t("b", 100_000, 10), t("b", 0, 50_000)]), [t("b", 9 << 20, 5), t("a", 0, 10), t("b", 0, 100_010)]);
        assert_eq!(juntar(vec![t("a", 0, MAXIMO - 1), t("b", 0, 9), t("c", 0, 9)]), [t("a", 0, MAXIMO - 1), t("b", 0, 1)]);
    }
    #[test]
    fn so_entra_o_que_o_jogo_leu() {
        let nomes = ["Jogo\\d.bin", "Jogo\\j.dll", "Fora\\save.dat", "Jogo\\escrito.log", "Jogo\\mini.ini", "Jogo\\escrito.log"].map(|p| format!("\\Device\\V1\\{p}")).to_vec();
        let a = Anotado { nomes, lidos: vec![(9, 0, 0, 70), (9, 1, 0, 7), (9, 2, 0, 7), (9, 3, 0, 7), (9, 4, 0, 7), (8, 0, 500_000, 700), (7, 0, 900_000, 7)], fora: [5].into(), ..Default::default() };
        // O 8 é um antivírus, e o 7 já fechou.
        let quem = |p| match p { 9 => Some("C:\\jogo\\bin\\J.exe".into()), 8 => Some("C:\\Windows\\av.exe".into()), _ => None };
        assert_eq!(deste_jogo(a, Path::new("c:\\jogo"), &[("\\Device\\V1\\".into(), "C:\\".into())], quem, |p| if p.ends_with("ini") { 9 } else { 2 << 20 }), [t("C:\\Jogo\\d.bin", 0, 70)]);
    }
}

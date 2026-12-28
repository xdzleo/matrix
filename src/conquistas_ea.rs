//! As conquistas dos jogos da EA (feitos para o Origin) com um crack que não as guarda.
//!
//! O jogo avisa a conquista chamando `OriginGrantAchievement`, com o NÚMERO dela, mesmo sem o
//! Origin: a função é do kit da EA e vem dentro do executável. O Origin não está lá, ela
//! responde erro, e a conquista se perde. O crack (visto no RUNE) só troca `OriginStartup`.
//!
//! Aqui o Matrix faz o papel do Origin SÓ NISSO: anota o número quando o jogo o pede e deixa a
//! chamada seguir como antes. O resultado vai para um arquivo no formato do Goldberg
//! (`%APPDATA%\GSE Saves\<appid>\achievements.json`), que o vigia dos repacks já lê.
//!
//! NADA É GRAVADO NA PASTA DO JOGO. A anotação é um trecho de 38 bytes na memória do processo,
//! e some com ele. Nada de licença, conta ou login é tocado.
//!
//! O QUE DECIDE É O KIT DA EA, não o nome do jogo: a função é achada pelo texto que ela mesma
//! registra ao entrar ("OriginGrantAchievement entered"). Conferido no Burnout Paradise
//! Remastered (32 bits, OriginSDK 10.5.2.4): os números vão de 1 a 56 e são os da Steam
//! (`Achievement_GOSCC_<número>`); no código, a comparação com 500 takedowns leva ao 23.
//!
//! SÓ COM O CRACK AO LADO e sem anti-cheat na pasta: um jogo comprado nunca é tocado.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::Debug::{FlushInstructionCache, ReadProcessMemory, WriteProcessMemory};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;

const TEXTO: &[u8] = b"OriginGrantAchievement entered\0";
/// Começo da página do Matrix no jogo: quem a encontra depois sabe que já está lá.
const MARCA: &[u8; 8] = b"MatrixEA";
const NUMEROS: usize = 1024;
const PAGINA: usize = 4096;

/// O crack da EA que não guarda conquistas, ao lado do executável.
fn crack_ao_lado(exe: &Path) -> bool {
    let Some(dir) = exe.parent().filter(|d| d.is_absolute()) else { return false };
    if !["origin_emu.dll", "rune.ini"].iter().any(|n| dir.join(n).is_file()) { return false; }
    !std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
        n.starts_with("easyanticheat") || n.starts_with("battleye") || n.starts_with("eaanticheat")
    })
}

/* ------------------------------------------------------------------ */
/* Onde o jogo pede a conquista                                       */
/* ------------------------------------------------------------------ */

/// Os dois endereços, contados do começo do programa na memória.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ponto {
    /// O salto de 5 bytes por onde o jogo chama a função (o compilador deixa um para cada).
    salto: u32,
    funcao: u32,
}

fn u16_em(b: &[u8], i: usize) -> Option<u16> { b.get(i..i + 2).map(|c| u16::from_le_bytes([c[0], c[1]])) }
fn u32_em(b: &[u8], i: usize) -> Option<u32> { b.get(i..i + 4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])) }

/// Acha a função no executável de 32 bits. `None`: não é um jogo do kit da EA, é de 64 bits
/// (não conferido em nenhum), ou o desenho não é o conhecido. Na dúvida, não se mexe.
fn ponto(b: &[u8]) -> Option<Ponto> {
    let pe = u32_em(b, 0x3c)? as usize;
    if b.get(pe..pe + 4)? != b"PE\0\0" || u16_em(b, pe + 4)? != 0x14c { return None; }
    let base = u32_em(b, pe + 24 + 28)?;
    let tabela = pe + 24 + u16_em(b, pe + 20)? as usize;
    // (onde na memória, onde no arquivo, tamanho, tem código)
    let partes: Vec<(u32, usize, usize, bool)> = (0..u16_em(b, pe + 6)? as usize)
        .filter_map(|i| {
            let o = tabela + i * 40;
            let (tam, em) = (u32_em(b, o + 16)? as usize, u32_em(b, o + 20)? as usize);
            Some((u32_em(b, o + 12)?, em, tam.min(b.len().saturating_sub(em)), u32_em(b, o + 36)? & 0x2000_0000 != 0))
        })
        .collect();
    let na_memoria = |i: usize| partes.iter().find(|p| (p.1..p.1 + p.2).contains(&i)).map(|p| p.0 + (i - p.1) as u32);
    let texto = na_memoria(achar(b, TEXTO)?)?;
    let mut empurra = [0x68u8; 5];
    empurra[1..].copy_from_slice(&base.wrapping_add(texto).to_le_bytes());
    let codigo = || partes.iter().filter(|p| p.3).map(|p| (p.0, &b[p.1..p.1 + p.2]));
    // O começo da função: guarda a pilha e, logo depois, empurra o texto.
    let funcao = codigo().find_map(|(em, c)| {
        let i = achar(c, &empurra)?;
        (i >= 3 && matches!(c[i - 3..i], [0x55, 0x89, 0xe5] | [0x55, 0x8b, 0xec])).then(|| em + i as u32 - 3)
    })?;
    // O salto fica isolado entre bytes de enchimento; bytes soltos parecidos não ficam.
    let mut saltos = codigo().flat_map(|(em, c)| {
        (1..c.len().saturating_sub(5)).filter(move |&i| {
            c[i] == 0xe9 && c[i - 1] == 0xcc && c[i + 5] == 0xcc
                && (em + i as u32 + 5).wrapping_add(u32::from_le_bytes([c[i + 1], c[i + 2], c[i + 3], c[i + 4]])) == funcao
        }).map(move |i| em + i as u32)
    });
    let salto = saltos.next()?;
    // Cabe num bloco alinhado de 8 bytes: a troca é uma escrita só, nunca meio salto.
    (saltos.next().is_none() && salto % 8 <= 3).then_some(Ponto { salto, funcao })
}

fn achar(b: &[u8], o_que: &[u8]) -> Option<usize> {
    let primeiro = *o_que.first()?;
    let mut de = 0;
    while let Some(i) = b.get(de..)?.iter().position(|&x| x == primeiro) {
        if b[de + i..].starts_with(o_que) { return Some(de + i); }
        de += i + 1;
    }
    None
}

/// O executável visto como memória, sem carregar 130 MB dele.
fn com_o_arquivo<T>(exe: &Path, f: impl FnOnce(&[u8]) -> T) -> Option<T> {
    use std::os::windows::io::AsRawHandle;
    let arquivo = std::fs::File::open(exe).ok()?;
    let tam = arquivo.metadata().ok()?.len() as usize;
    if tam == 0 { return None; }
    unsafe {
        let mapa = CreateFileMappingW(HANDLE(arquivo.as_raw_handle()), None, PAGE_READONLY, 0, 0, None).ok()?;
        let v = MapViewOfFile(mapa, FILE_MAP_READ, 0, 0, 0);
        let r = (!v.Value.is_null()).then(|| f(std::slice::from_raw_parts(v.Value as *const u8, tam)));
        if !v.Value.is_null() { let _ = UnmapViewOfFile(v); }
        let _ = CloseHandle(mapa);
        r
    }
}

/// O Matrix consegue ver as conquistas deste jogo da EA? `None`: não é um deles.
pub fn funciona(exe: &Path) -> Option<bool> {
    crack_ao_lado(exe).then(|| com_o_arquivo(exe, ponto).flatten().is_some())
}

/* ------------------------------------------------------------------ */
/* Dentro do processo                                                 */
/* ------------------------------------------------------------------ */

/// O trecho que anota: `código` onde ele fica, `anotados` onde marca, `funcao` para onde segue.
fn trecho(codigo: u32, anotados: u32, funcao: u32) -> Vec<u8> {
    // Guarda as marcas e o eax; o número é o 5º valor da chamada (dois de 8 bytes antes dele).
    let mut c = vec![0x9c, 0x50, 0x8b, 0x44, 0x24, 0x1c, 0x3d];
    c.extend((NUMEROS as u32).to_le_bytes());
    c.extend([0x73, 0x08, 0xf0, 0x0f, 0xab, 0x05]); // fora da faixa pula; senão, liga o bit
    c.extend(anotados.to_le_bytes());
    c.extend([0x58, 0x9d, 0xe9]);
    c.extend(funcao.wrapping_sub(codigo + c.len() as u32 + 4).to_le_bytes());
    c
}

struct Preso { processo: HANDLE, anotados: usize }
impl Drop for Preso { fn drop(&mut self) { unsafe { let _ = CloseHandle(self.processo); } } }

impl Preso {
    fn novo(pid: u32, exe: &Path, p: Ponto) -> Option<Self> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE | PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE, false, pid).ok()?;
            let mut s = Self { processo: h, anotados: 0 };
            let base = base_do(pid, exe)?;
            let (salto, funcao) = (base + p.salto as usize, (base as u32).wrapping_add(p.funcao));
            let bloco = salto & !7;
            let mut b = [0u8; 8];
            if !s.ler(bloco, &mut b) { return None; }
            let i = salto - bloco;
            if b[i] != 0xe9 { return None; }
            let vai = (salto as u32 + 5).wrapping_add(u32_em(&b, i + 1)?);
            if vai != funcao {
                // O Matrix fechou e voltou com o jogo aberto: o trecho dele ainda está lá.
                let pagina = (vai as usize).checked_sub(16)?;
                let mut m = [0u8; 8];
                if pagina % PAGINA != 0 || !s.ler(pagina, &mut m) || &m != MARCA { return None; }
                s.anotados = pagina + PAGINA;
                return Some(s);
            }
            let pagina = VirtualAllocEx(h, None, PAGINA * 2, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
            if pagina == 0 || pagina + PAGINA * 2 > u32::MAX as usize { return None; }
            let codigo = pagina as u32 + 16;
            let mut tudo = MARCA.to_vec();
            tudo.resize(16, 0xcc);
            tudo.extend(trecho(codigo, (pagina + PAGINA) as u32, funcao));
            let mut antes = PAGE_PROTECTION_FLAGS::default();
            b[i + 1..i + 5].copy_from_slice(&codigo.wrapping_sub(salto as u32 + 5).to_le_bytes());
            let pronto = s.escrever(pagina, &tudo)
                && VirtualProtectEx(h, pagina as *const _, PAGINA, PAGE_EXECUTE_READ, &mut antes).is_ok()
                && VirtualProtectEx(h, bloco as *const _, 8, PAGE_EXECUTE_READWRITE, &mut antes).is_ok();
            if !pronto { let _ = VirtualFreeEx(h, pagina as *mut _, 0, MEM_RELEASE); return None; }
            let trocou = s.escrever(bloco, &b);
            let mut _depois = PAGE_PROTECTION_FLAGS::default();
            let _ = VirtualProtectEx(h, bloco as *const _, 8, antes, &mut _depois);
            let _ = FlushInstructionCache(h, Some(bloco as *const _), 8);
            if !trocou { let _ = VirtualFreeEx(h, pagina as *mut _, 0, MEM_RELEASE); return None; }
            s.anotados = pagina + PAGINA;
            Some(s)
        }
    }
    fn ler(&self, de: usize, em: &mut [u8]) -> bool {
        unsafe { ReadProcessMemory(self.processo, de as *const _, em.as_mut_ptr().cast(), em.len(), None).is_ok() }
    }
    fn escrever(&self, em: usize, o_que: &[u8]) -> bool {
        unsafe { WriteProcessMemory(self.processo, em as *const _, o_que.as_ptr().cast(), o_que.len(), None).is_ok() }
    }
    fn vivo(&self) -> bool { unsafe { WaitForSingleObject(self.processo, 0) == WAIT_TIMEOUT } }
    fn numeros(&self) -> Option<Vec<u32>> {
        let mut b = [0u8; NUMEROS / 8];
        self.ler(self.anotados, &mut b).then(|| (0..NUMEROS as u32).filter(|n| b[*n as usize / 8] & (1 << (n % 8)) != 0).collect())
    }
}

/// Onde o executável foi posto na memória deste processo.
fn base_do(pid: u32, exe: &Path) -> Option<usize> {
    unsafe {
        let foto = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid).ok()?;
        let mut m = MODULEENTRY32W { dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
        // O primeiro é sempre o próprio programa.
        let ok = Module32FirstW(foto, &mut m).is_ok();
        let _ = CloseHandle(foto);
        let fim = m.szExePath.iter().position(|&c| c == 0).unwrap_or(m.szExePath.len());
        (ok && mesmo(&String::from_utf16_lossy(&m.szExePath[..fim]), exe)).then_some(m.modBaseAddr as usize)
    }
}

fn mesmo(a: &str, exe: &Path) -> bool { a.to_lowercase() == exe.to_string_lossy().replace('/', "\\").to_lowercase() }

fn processos_de(exe: &Path) -> Vec<u32> {
    let Some(nome) = exe.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return Vec::new() };
    let mut v = Vec::new();
    unsafe {
        let Ok(foto) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return v };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ha = Process32FirstW(foto, &mut e).is_ok();
        while ha {
            let fim = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            if String::from_utf16_lossy(&e.szExeFile[..fim]).to_lowercase() == nome { v.push(e.th32ProcessID); }
            ha = Process32NextW(foto, &mut e).is_ok();
        }
        let _ = CloseHandle(foto);
    }
    v
}

/* ------------------------------------------------------------------ */
/* Que jogo é, e como as conquistas dele se chamam                    */
/* ------------------------------------------------------------------ */

/// Os nomes que o jogo dá a si mesmo, do mais certo ao menos.
fn nomes_do_jogo(exe: &Path) -> Vec<String> {
    let Some(dir) = exe.parent() else { return Vec::new() };
    let mut v = Vec::new();
    // O instalador da EA vai junto com todo jogo dela.
    if let Ok(b) = std::fs::read(dir.join("__Installer").join("installerdata.xml")) {
        let t = String::from_utf8_lossy(&b).into_owned();
        let achado = t.split("<gameTitle ").skip(1).find(|p| p.starts_with("locale=\"en_US\"")).and_then(|p| p.split_once('>')).and_then(|(_, r)| r.split_once('<'));
        if let Some((n, _)) = achado { v.push(n.replace("&amp;", "&").replace("&apos;", "'").trim().to_string()); }
    }
    if let Ok(b) = std::fs::read(dir.join("rune.ini")) {
        let t = String::from_utf8_lossy(&b).into_owned();
        if let Some(n) = t.lines().find_map(|l| l.trim().strip_prefix("ProductId=")) { v.push(n.trim().to_string()); }
    }
    if let Some(n) = dir.file_name().and_then(|n| n.to_str()) { v.push(n.split(" [").next().unwrap_or(n).to_string()); }
    v.retain(|n| !n.is_empty());
    v
}

/// O appid da Steam deste jogo da EA (a lista, os nomes e os ícones vêm de lá). Usa a rede só
/// na primeira vez de cada jogo.
pub fn appid(exe: &Path) -> Option<u32> {
    static SABIDOS: Mutex<Option<HashMap<PathBuf, u32>>> = Mutex::new(None);
    if !crack_ao_lado(exe) { return None; }
    if let Some(n) = SABIDOS.lock().unwrap().as_ref().and_then(|m| m.get(exe).copied()) { return Some(n); }
    let nomes = nomes_do_jogo(exe);
    let guardado = crate::conquistas_extra::pasta_dos_dados().join(format!("ea-{:08x}.txt", crate::atalhos::crc32(nomes.first()?.to_lowercase().as_bytes())));
    let lido = std::fs::read_to_string(&guardado).ok().and_then(|t| t.trim().parse().ok());
    let n = lido.or_else(|| {
        let n = nomes.iter().find_map(|n| crate::ponte_steam::appid_pelo_nome(n))?;
        let _ = std::fs::create_dir_all(guardado.parent()?);
        let _ = std::fs::write(&guardado, n.to_string());
        Some(n)
    })?;
    SABIDOS.lock().unwrap().get_or_insert_with(HashMap::new).insert(exe.to_path_buf(), n);
    Some(n)
}

/// Número -> nome interno na Steam. A EA usa o mesmo número no fim do nome
/// (`Achievement_GOSCC_23`); dois nomes com o mesmo número não casam com nenhum.
fn por_numero<'a>(nomes: impl Iterator<Item = &'a String>) -> BTreeMap<u32, String> {
    let mut out: BTreeMap<u32, Option<String>> = BTreeMap::new();
    for n in nomes {
        let digitos = n.len() - n.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let Ok(num) = n[n.len() - digitos..].parse::<u32>() else { continue };
        out.entry(num).and_modify(|v| *v = None).or_insert_with(|| Some(n.clone()));
    }
    out.into_iter().filter_map(|(k, v)| Some((k, v?))).collect()
}

/* ------------------------------------------------------------------ */
/* O vigia                                                            */
/* ------------------------------------------------------------------ */

pub struct Vigia {
    exe: PathBuf,
    ponto: Ponto,
    nomes: BTreeMap<u32, String>,
    arquivo: PathBuf,
    preso: Option<Preso>,
    vistos: HashSet<u32>,
}

impl Vigia {
    /// `None` quando não é um jogo da EA com o crack que perde as conquistas.
    pub fn de(exe: &Path) -> Option<Self> {
        if !crack_ao_lado(exe) { return None; }
        let ponto = com_o_arquivo(exe, ponto).flatten()?;
        let appid = appid(exe)?;
        let nomes = por_numero(crate::conquistas_extra::steam_schema(appid).keys());
        if nomes.is_empty() { return None; }
        let arquivo = PathBuf::from(std::env::var_os("APPDATA")?).join("GSE Saves").join(appid.to_string()).join("achievements.json");
        // A lista toda, trancada: o arquivo existe antes da primeira conquista.
        marcar(&arquivo, nomes.values(), &[], 0);
        eprintln!("conquistas da EA: {} na lista, em {}", nomes.len(), arquivo.display());
        Some(Self { exe: exe.to_path_buf(), ponto, nomes, arquivo, preso: None, vistos: HashSet::new() })
    }

    /// O número fica na memória do jogo, e ninguém avisa: olha-se. Com o jogo ouvido é uma leitura de
    /// 128 bytes, dez por segundo; antes dele, a procura do processo, que é cara, fica espaçada.
    pub fn de_novo_em(&self) -> std::time::Duration {
        std::time::Duration::from_millis(if self.preso.is_some() { 100 } else { 1500 })
    }

    /// Uma olhada: as que o jogo pediu vão para o arquivo. Devolve as que já eram da pessoa
    /// antes, para não virarem aviso.
    ///
    /// AO ABRIR, O JOGO PEDE DE NOVO TODAS AS QUE O SAVE TEM. Com um save antigo, a primeira
    /// leitura traria dezenas de avisos: três ou mais de uma vez só entram caladas.
    pub fn volta(&mut self) -> Option<(PathBuf, Vec<String>)> {
        if self.preso.as_ref().is_some_and(|p| !p.vivo()) { self.preso = None; self.vistos.clear(); }
        if self.preso.is_none() {
            self.preso = processos_de(&self.exe).into_iter().find_map(|pid| Preso::novo(pid, &self.exe, self.ponto));
            if self.preso.is_some() { eprintln!("conquistas da EA: ouvindo {}", self.exe.display()); }
        }
        let agora = self.preso.as_ref()?.numeros()?;
        let primeira = self.vistos.is_empty();
        let pedidas: Vec<&String> = agora.iter().filter(|n| !self.vistos.contains(n)).filter_map(|n| self.nomes.get(n)).collect();
        if !pedidas.is_empty() {
            let hora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            // Sem conseguir gravar, elas continuam por ver, e a próxima volta tenta de novo.
            let novas = marcar(&self.arquivo, self.nomes.values(), &pedidas, hora)?;
            self.vistos.extend(agora);
            if primeira && novas.len() >= 3 { return Some((self.arquivo.clone(), novas)); }
        }
        None
    }
}

/// Põe no arquivo as que faltam na lista e marca as pedidas. O que já estava obtido fica com a
/// hora que tinha. Devolve as que mudaram; `None` se o arquivo não pôde ser lido ou gravado.
fn marcar<'a>(arquivo: &Path, todas: impl Iterator<Item = &'a String>, pedidas: &[&String], hora: u64) -> Option<Vec<String>> {
    use serde_json::{json, Map, Value};
    let mut m: Map<String, Value> = match std::fs::read(arquivo) {
        Ok(b) => serde_json::from_slice(&b).ok()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Map::new(),
        Err(_) => return None,
    };
    let mut mudou = false;
    for n in todas { if !m.contains_key(n) { m.insert(n.clone(), json!({"earned": false, "earned_time": 0})); mudou = true; } }
    let mut novas = Vec::new();
    for n in pedidas {
        if m.get(*n).is_some_and(|v| v["earned"] == json!(true)) { continue; }
        m.insert((*n).clone(), json!({"earned": true, "earned_time": hora}));
        novas.push((*n).clone());
    }
    if mudou || !novas.is_empty() {
        std::fs::create_dir_all(arquivo.parent()?).ok()?;
        let novo = arquivo.with_extension("matrix-novo");
        std::fs::write(&novo, serde_json::to_vec_pretty(&m).ok()?).ok()?;
        if std::fs::rename(&novo, arquivo).is_err() { let _ = std::fs::remove_file(&novo); return None; }
    }
    Some(novas)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn o_numero_do_fim_do_nome_e_o_da_ea() {
        let n: Vec<String> = ["Achievement_GOSCC_1", "Achievement_GOSCC_23", "OUTRA_23", "SEM_NUMERO"].map(String::from).to_vec();
        assert_eq!(por_numero(n.iter()), BTreeMap::from([(1, "Achievement_GOSCC_1".to_string())]), "número repetido não casa");
    }

    #[test]
    fn o_arquivo_guarda_as_antigas_e_marca_so_as_novas() {
        let d = std::env::temp_dir().join(format!("matrix-ea-{}", std::process::id()));
        let f = d.join("9").join("achievements.json");
        let t: Vec<String> = ["A_1", "A_2", "A_3"].map(String::from).to_vec();
        assert_eq!(marcar(&f, t.iter(), &[], 0), Some(vec![]));
        assert_eq!(marcar(&f, t.iter(), &[&t[1]], 100), Some(vec!["A_2".into()]));
        assert_eq!(marcar(&f, t.iter(), &[&t[1], &t[2]], 200), Some(vec!["A_3".into()]), "a antiga não é novidade");
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
        assert_eq!((v["A_1"]["earned"].as_bool(), v["A_2"]["earned_time"].as_u64(), v["A_3"]["earned_time"].as_u64()), (Some(false), Some(100), Some(200)));
        std::fs::write(&f, "{\"A_1\":").unwrap();
        assert_eq!(marcar(&f, t.iter(), &[&t[0]], 300), None, "arquivo quebrado não é trocado");
        assert_eq!(std::fs::read(&f).unwrap(), b"{\"A_1\":");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn sem_o_crack_ou_com_anti_cheat_nada_e_tocado() {
        let d = std::env::temp_dir().join(format!("matrix-ea-crack-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let exe = d.join("j.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        assert_eq!(funciona(&exe), None, "comprado");
        std::fs::write(d.join("rune.ini"), "[Settings]\r\nProductId=Um Jogo\r\n").unwrap();
        assert_eq!(funciona(&exe), Some(false), "não é do kit da EA");
        assert_eq!(nomes_do_jogo(&exe)[0], "Um Jogo");
        std::fs::create_dir_all(d.join("EasyAntiCheat")).unwrap();
        assert_eq!(funciona(&exe), None, "anti-cheat");
        assert!(ponto(&[]).is_none() && ponto(&[0; 64]).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Só lê o executável: `EXE=<jogo da EA>`.
    #[test]
    #[ignore = "EXE=<executável de um jogo da EA>"]
    fn acha_o_ponto_num_jogo_de_verdade() {
        let exe = PathBuf::from(std::env::var_os("EXE").unwrap());
        let t = std::time::Instant::now();
        println!("PONTO {:x?} em {:?}", com_o_arquivo(&exe, ponto).flatten(), t.elapsed());
        println!("NOMES {:?} APPID {:?}", nomes_do_jogo(&exe), appid(&exe));
        if let Some(n) = appid(&exe) { let l = por_numero(crate::conquistas_extra::steam_schema(n).keys()); println!("LISTA {} {:?} {:?}", l.len(), l.first_key_value(), l.last_key_value()); }
    }

    /// O vigia inteiro com um jogo de mentira de 32 bits já aberto (`EXE`), que pede as
    /// conquistas de verdade. Usa `APPDATA` de teste.
    #[test]
    #[ignore = "EXE=<jogo de mentira aberto> APPDATA=<pasta descartável>"]
    fn ouve_um_processo_de_verdade() {
        let exe = PathBuf::from(std::env::var_os("EXE").unwrap());
        let seg: u64 = std::env::var("SEGUNDOS").ok().and_then(|s| s.parse().ok()).unwrap_or(12);
        let vigia = crate::conquistas_extra::RepackWatch::start(&exe.to_string_lossy());
        let t = std::time::Instant::now();
        while t.elapsed().as_secs() < seg {
            if let Some((e, _)) = vigia.poll() { println!("AVISO {:.1}s {} | {}", t.elapsed().as_secs_f32(), e.key, e.title); }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        println!("FIM");
    }
}

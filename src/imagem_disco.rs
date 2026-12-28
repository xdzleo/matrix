//! Montar a imagem de disco (`.iso`, `.img`) falando direto com o Windows.
//!
//! Antes eram três PowerShell por instalação (montar, achar a letra, desmontar), cada um abrindo um
//! programa inteiro. A `virtdisk.dll` é o que o `Mount-DiskImage` e o duplo clique no Explorer
//! chamam por baixo.
//!
//! A MONTAGEM É DESTE PROCESSO: sem a marca de "permanente", o Windows desmonta quando a alça fecha.
//! Se o Matrix cair no meio de uma instalação, o disco some junto, em vez de ficar no PC da pessoa.
//!
//! O QUE JÁ ESTAVA MONTADO CONTINUA: a imagem que a pessoa abriu é só usada. A pergunta vem antes
//! de montar porque o Windows aceita montar de novo o que já está montado, sem dizer que já estava,
//! e desmontar o segundo pedido derrubaria o disco dela.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::{GetLogicalDrives, QueryDosDeviceW};
use windows::Win32::Storage::Vhd::*;

/// Quanto esperar pela letra. Medido: ela já existe quando a montagem volta; é a folga de um PC lento.
const LETRA: Duration = Duration::from_secs(10);

/// Uma imagem montada. Ao soltar, desmonta (só o que foi montado aqui).
pub struct Montada {
    raiz: PathBuf,
    /// `None`: já estava montada, e fica como estava.
    alca: Option<Alca>,
}

impl Montada {
    /// A raiz do disco: `F:\`.
    pub fn raiz(&self) -> &Path { &self.raiz }
}

impl Drop for Montada {
    fn drop(&mut self) {
        if let Some(a) = &self.alca {
            let r = unsafe { DetachVirtualDisk(a.0, DETACH_VIRTUAL_DISK_FLAG_NONE, 0) };
            if r != ERROR_SUCCESS { eprintln!("imagem de disco: desmontar: {}", r.to_hresult().message()); }
        }
    }
}

struct Alca(HANDLE);
impl Drop for Alca {
    fn drop(&mut self) { unsafe { let _ = CloseHandle(self.0); } }
}

/// Monta só para leitura, ou acha onde ela já está montada. `Err`: o motivo, para mostrar à pessoa.
pub fn montar(imagem: &Path) -> Result<Montada, String> {
    // O tipo dito, e não adivinhado: pela extensão, um `.img` não seria reconhecido.
    let tipo = VIRTUAL_STORAGE_TYPE { DeviceId: VIRTUAL_STORAGE_TYPE_DEVICE_ISO, VendorId: VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT };
    let mut h = HANDLE::default();
    let r = unsafe { OpenVirtualDisk(&tipo, &HSTRING::from(imagem.as_os_str()), VIRTUAL_DISK_ACCESS_READ, OPEN_VIRTUAL_DISK_FLAG_NONE, None, &mut h) };
    if r != ERROR_SUCCESS { return Err(motivo(r)); }
    let alca = Alca(h);
    let montada = match disco(&alca) {
        Some(d) => Montada { raiz: raiz(&d)?, alca: None },
        None => {
            let r = unsafe { AttachVirtualDisk(alca.0, None, ATTACH_VIRTUAL_DISK_FLAG_READ_ONLY, 0, None, None) };
            if r != ERROR_SUCCESS { return Err(motivo(r)); }
            // Daqui em diante qualquer saída desmonta.
            let mut m = Montada { raiz: PathBuf::new(), alca: Some(alca) };
            let d = m.alca.as_ref().and_then(disco).ok_or("o Windows montou a imagem de disco e não disse onde")?;
            m.raiz = raiz(&d)?;
            m
        }
    };
    // Imagem cortada no começo monta assim mesmo, e só a leitura mostra que não há nada dentro.
    match std::fs::read_dir(&montada.raiz) {
        Ok(_) => Ok(montada),
        Err(_) => Err(CORROMPIDA.into()),
    }
}

const CORROMPIDA: &str = "a imagem de disco está corrompida ou incompleta: baixe de novo";

fn motivo(e: WIN32_ERROR) -> String {
    match e {
        ERROR_FILE_CORRUPT | ERROR_DISK_CORRUPT => CORROMPIDA.into(),
        ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION => "a imagem de disco está em uso por outro programa".into(),
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => "a imagem de disco não está mais no lugar".into(),
        _ => format!("o Windows não montou a imagem de disco: {} ({})", e.to_hresult().message().trim(), e.0),
    }
}

/// O aparelho onde a imagem está montada, no nome que o núcleo usa (`\Device\CdRom1`).
fn disco(alca: &Alca) -> Option<String> {
    let mut nome = [0u16; 260];
    let mut bytes = std::mem::size_of_val(&nome) as u32;
    if unsafe { GetVirtualDiskPhysicalPath(alca.0, &mut bytes, PWSTR(nome.as_mut_ptr())) } != ERROR_SUCCESS { return None; }
    let nome = String::from_utf16_lossy(&nome[..nome.iter().position(|c| *c == 0)?]);
    alvo(nome.strip_prefix(r"\\.\")?)
}

/// Para onde aponta um nome do Windows (`CDROM1`, `F:`), sem encostar no disco.
fn alvo(nome: &str) -> Option<String> {
    let mut v = [0u16; 1024];
    let nome = HSTRING::from(nome);
    if unsafe { QueryDosDeviceW(PCWSTR(nome.as_ptr()), Some(&mut v)) } == 0 { return None; }
    // Uma lista de textos; o primeiro é o que vale agora.
    Some(String::from_utf16_lossy(&v[..v.iter().position(|c| *c == 0)?]))
}

/// A raiz do disco: a letra que aponta para o mesmo aparelho.
fn raiz(disco: &str) -> Result<PathBuf, String> {
    let inicio = Instant::now();
    loop {
        let em_uso = unsafe { GetLogicalDrives() };
        let letra = (b'A'..=b'Z').filter(|l| em_uso & (1 << (l - b'A')) != 0).map(char::from)
            .find(|l| alvo(&format!("{l}:")).is_some_and(|a| a.eq_ignore_ascii_case(disco)));
        if let Some(l) = letra { return Ok(PathBuf::from(format!("{l}:\\"))); }
        if inicio.elapsed() > LETRA { return Err("o Windows montou a imagem de disco e não deu uma letra a ela".into()); }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::windows::process::CommandExt;

    /// Uma imagem ISO 9660 mínima com estes arquivos na raiz (nomes 8.3 em maiúsculas).
    pub(crate) fn imagem(arquivos: &[(&str, &[u8])]) -> Vec<u8> {
        const S: usize = 2048;
        fn dos_dois(n: u32) -> [u8; 8] { let mut b = [0; 8]; b[..4].copy_from_slice(&n.to_le_bytes()); b[4..].copy_from_slice(&n.to_be_bytes()); b }
        fn dos_dois16(n: u16) -> [u8; 4] { let (l, b) = (n.to_le_bytes(), n.to_be_bytes()); [l[0], l[1], b[0], b[1]] }
        fn registro(nome: &[u8], setor: usize, bytes: usize, pasta: bool) -> Vec<u8> {
            let mut r = vec![0u8; (33 + nome.len()).next_multiple_of(2)];
            r[0] = r.len() as u8;
            r[2..10].copy_from_slice(&dos_dois(setor as u32));
            r[10..18].copy_from_slice(&dos_dois(bytes as u32));
            r[18..21].copy_from_slice(&[126, 1, 1]);
            r[25] = if pasta { 2 } else { 0 };
            r[28..32].copy_from_slice(&dos_dois16(1));
            r[32] = nome.len() as u8;
            r[33..33 + nome.len()].copy_from_slice(nome);
            r
        }
        let mut setor = 21;
        let mut dir = [registro(&[0], 20, S, true), registro(&[1], 20, S, true)].concat();
        let mut corpo = Vec::new();
        for (nome, bytes) in arquivos {
            dir.extend(registro(format!("{nome};1").as_bytes(), setor, bytes.len(), false));
            corpo.extend_from_slice(bytes);
            corpo.resize(corpo.len().next_multiple_of(S), 0);
            setor = 21 + corpo.len() / S;
        }
        // Sobra no fim: o Windows recusa imagem pequena demais.
        let total = (setor + 1).max(200);
        let mut s = vec![0u8; total * S];
        let p = &mut s[16 * S..17 * S];
        p[..7].copy_from_slice(b"\x01CD001\x01");
        p[8..72].fill(b' ');
        p[40..51].copy_from_slice(b"MATRIXTESTE");
        p[80..88].copy_from_slice(&dos_dois(total as u32));
        p[120..124].copy_from_slice(&dos_dois16(1));
        p[124..128].copy_from_slice(&dos_dois16(1));
        p[128..132].copy_from_slice(&dos_dois16(S as u16));
        p[132..140].copy_from_slice(&dos_dois(10));
        p[140..144].copy_from_slice(&18u32.to_le_bytes());
        p[148..152].copy_from_slice(&19u32.to_be_bytes());
        p[156..190].copy_from_slice(&registro(&[0], 20, S, true));
        p[190..813].fill(b' ');
        p[881] = 1;
        s[17 * S..17 * S + 7].copy_from_slice(b"\xffCD001\x01");
        s[18 * S..18 * S + 8].copy_from_slice(&[1, 0, 20, 0, 0, 0, 1, 0]);
        s[19 * S..19 * S + 8].copy_from_slice(&[1, 0, 0, 0, 0, 20, 0, 1]);
        s[20 * S..20 * S + dir.len()].copy_from_slice(&dir);
        s[21 * S..21 * S + corpo.len()].copy_from_slice(&corpo);
        s
    }

    /// Com um destes na raiz, o Windows não abre o aviso de disco inserido na tela de quem usa o PC
    /// (`AutoplayHandlers\CancelAutoplay\Files`).
    pub(crate) const SEM_AVISO: (&str, &[u8]) = ("SFC2.ICO", b"nada");

    pub(crate) struct Pasta(pub PathBuf);
    impl Pasta {
        pub(crate) fn nova(nome: &str) -> Self {
            let p = std::env::temp_dir().join(format!("matrix-imagem-{nome}-{}", std::process::id()));
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        pub(crate) fn gravar(&self, nome: &str, bytes: &[u8]) -> PathBuf { let p = self.0.join(nome); std::fs::write(&p, bytes).unwrap(); p }
    }
    impl Drop for Pasta { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    fn montado(p: &Path) -> bool {
        let tipo = VIRTUAL_STORAGE_TYPE { DeviceId: VIRTUAL_STORAGE_TYPE_DEVICE_ISO, VendorId: VIRTUAL_STORAGE_TYPE_VENDOR_MICROSOFT };
        let mut h = HANDLE::default();
        assert_eq!(unsafe { OpenVirtualDisk(&tipo, &HSTRING::from(p.as_os_str()), VIRTUAL_DISK_ACCESS_READ, OPEN_VIRTUAL_DISK_FLAG_NONE, None, &mut h) }, ERROR_SUCCESS);
        disco(&Alca(h)).is_some()
    }

    fn powershell(comando: &str) -> String {
        let s = std::process::Command::new("powershell.exe").args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", comando])
            .creation_flags(0x0800_0000).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().unwrap();
        String::from_utf8_lossy(&s.stdout).trim().to_string()
    }
    /// O caminho antigo, palavra por palavra: serve de régua.
    fn montar_antigo(iso: &Path) -> Option<(PathBuf, bool)> {
        let p = iso.display().to_string().replace('\'', "''");
        let s = powershell(&format!(
            "$m = $false; if (-not (Get-DiskImage -ImagePath '{p}').Attached) {{ Mount-DiskImage -ImagePath '{p}' | Out-Null; $m = $true }}; \
             $l = $null; for ($i = 0; $i -lt 40 -and -not $l; $i++) {{ $l = (Get-DiskImage -ImagePath '{p}' | Get-Volume).DriveLetter; \
             if (-not $l) {{ Start-Sleep -Milliseconds 250 }} }}; \"$l|$m\""));
        let (letra, montei) = s.lines().last()?.split_once('|')?;
        Some((PathBuf::from(format!("{}:\\", letra.trim().chars().next()?)), montei.trim().eq_ignore_ascii_case("true")))
    }
    fn desmontar_antigo(iso: &Path) {
        powershell(&format!("Dismount-DiskImage -ImagePath '{}' | Out-Null", iso.display().to_string().replace('\'', "''")));
    }
    fn lista(raiz: &Path) -> Vec<(String, Vec<u8>)> {
        let mut v: Vec<_> = std::fs::read_dir(raiz).unwrap().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap())).collect();
        v.sort();
        v
    }

    /// Nada chega a montar aqui: o Windows recusa ao abrir.
    #[test]
    fn a_imagem_que_nao_abre_diz_o_motivo() {
        let d = Pasta::nova("recusa");
        let boa = imagem(&[SEM_AVISO]);
        for (nome, bytes) in [("lixo.iso", vec![0x55; 400_000]), ("vazia.iso", Vec::new()), ("cortada.iso", boa[..boa.len() - 700].to_vec())] {
            assert_eq!(montar(&d.gravar(nome, &bytes)).err().as_deref(), Some(CORROMPIDA), "{nome}");
        }
        assert_eq!(montar(&d.0.join("sumiu.iso")).err().as_deref(), Some("a imagem de disco não está mais no lugar"));
        let p = d.gravar("em uso.iso", &boa);
        let _preso = std::fs::OpenOptions::new().read(true).write(true).open(&p).unwrap();
        assert_eq!(montar(&p).err().as_deref(), Some("a imagem de disco está em uso por outro programa"));
        assert!(motivo(ERROR_ACCESS_DENIED).ends_with("(5)"));
    }

    #[test]
    #[ignore = "monta discos de verdade (uma imagem de 400 KB, por instantes)"]
    fn monta_le_e_desmonta_como_o_powershell() {
        let d = Pasta::nova("igual");
        let bytes = imagem(&[("LEIA.TXT", "conteúdo do disco".as_bytes()), SEM_AVISO]);
        for nome in ["simples.iso", "disco.img", "D'água “João” & 100% [1].iso", "MAIÚSCULA.ISO"] {
            let p = d.gravar(nome, &bytes);
            let (raiz, montei) = montar_antigo(&p).unwrap_or_else(|| panic!("antigo: {nome}"));
            assert!(montei);
            let deles = lista(&raiz);
            // Montada por outro: usamos, e continua montada depois de soltar.
            let m = montar(&p).unwrap();
            assert_eq!((m.raiz(), m.alca.is_none()), (raiz.as_path(), true), "{nome}");
            drop(m);
            assert!(montado(&p), "{nome}: não era nossa");
            desmontar_antigo(&p);
            assert!(!montado(&p));
            let m = montar(&p).unwrap();
            assert!(m.alca.is_some() && montado(&p));
            assert_eq!(lista(m.raiz()), deles, "{nome}");
            assert!(std::fs::write(m.raiz().join("X"), b"x").is_err(), "só leitura");
            // Um arquivo ainda aberto lá dentro não segura o disco.
            let _aberto = std::fs::File::open(m.raiz().join("LEIA.TXT")).unwrap();
            drop(m);
            assert!(!montado(&p), "{nome}: ficou montada");
        }
        // O começo certo e o resto faltando: monta, não se lê, e não fica para trás.
        let p = d.gravar("so o comeco.iso", &bytes[..18 * 2048]);
        assert_eq!(montar(&p).err().as_deref(), Some(CORROMPIDA));
        assert!(!montado(&p));
    }

    #[test]
    #[ignore = "a metade do teste de baixo que cai de propósito"]
    fn cair_montado() {
        let Some(p) = std::env::var_os("MATRIX_IMAGEM_CAIR") else { return };
        let m = montar(Path::new(&p)).unwrap();
        assert!(m.raiz().exists());
        std::process::abort();
    }

    #[test]
    #[ignore = "monta um disco de verdade e derruba o processo que o montou"]
    fn cair_no_meio_nao_deixa_o_disco() {
        let d = Pasta::nova("queda");
        let p = d.gravar("queda.iso", &imagem(&[SEM_AVISO]));
        let s = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "imagem_disco::tests::cair_montado", "--ignored"])
            .env("MATRIX_IMAGEM_CAIR", &p).creation_flags(0x0800_0000).output().unwrap();
        assert!(!s.status.success(), "o filho tinha de cair: {}", String::from_utf8_lossy(&s.stdout));
        let t = Instant::now();
        while montado(&p) && t.elapsed() < Duration::from_secs(5) { std::thread::sleep(Duration::from_millis(5)); }
        println!("solta {:.0?} depois da queda", t.elapsed());
        assert!(!montado(&p));
    }

    #[test]
    #[ignore = "mede: monta discos de verdade"]
    fn quanto_leva_montar() {
        let d = Pasta::nova("mede");
        let p = d.gravar("mede.iso", &imagem(&[SEM_AVISO]));
        let mediana = |nome: &str, mut v: Vec<f64>| { v.sort_by(f64::total_cmp); println!("{nome}: mediana {:.1} ms, pior {:.1} ms ({} rodadas)", v[v.len() / 2], v[v.len() - 1], v.len()); };
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1e3;
        // Alternados, para a carga do PC pesar igual nos dois. Poucas voltas do antigo: são segundos cada.
        let (mut am, mut asa, mut m, mut s) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for _ in 0..5 {
            let t = Instant::now(); let r = montar_antigo(&p).unwrap(); lista(&r.0); am.push(ms(t));
            let t = Instant::now(); desmontar_antigo(&p); asa.push(ms(t));
            for _ in 0..5 {
                let t = Instant::now(); let r = montar(&p).unwrap(); lista(r.raiz()); m.push(ms(t));
                let t = Instant::now(); drop(r); s.push(ms(t));
            }
        }
        mediana("PowerShell, montar", am); mediana("PowerShell, desmontar", asa);
        mediana("direto, montar", m); mediana("direto, desmontar", s);
    }
}

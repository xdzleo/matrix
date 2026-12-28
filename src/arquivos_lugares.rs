//! OS LUGARES DA COLUNA DA ESQUERDA: as pastas da pessoa, as do Matrix e os discos com o espaço livre.
//!
//! Um disco dormindo demora segundos para dizer quanto tem, e um da rede, muito mais: tudo vai numa thread,
//! e cada disco aparece logo, com o espaço chegando depois.
use std::path::{Path, PathBuf};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use windows::Win32::UI::Shell::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grupo {
    Seus,
    DoMatrix,
    Discos,
}

impl Grupo {
    pub fn nome(self) -> &'static str {
        ["Lugares", "Do Matrix", "Discos"][self as usize]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lugar {
    pub grupo: Grupo,
    pub nome: String,
    pub caminho: PathBuf,
    /// O sinal na fonte do Windows.
    pub sinal: &'static str,
    /// Livre e total, em bytes. Só nos discos, e depois de lido.
    pub espaco: Option<(u64, u64)>,
}

fn conhecida(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
        s.filter(|s| !s.is_empty()).map(PathBuf::from)
    }
}

pub fn downloads() -> Option<PathBuf> {
    conhecida(&FOLDERID_Downloads)
}

/// As pastas dos jogos que o Matrix baixa.
pub fn dos_jogos() -> Vec<PathBuf> {
    let Some(raiz) = std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Vitrine")) else { return Vec::new() };
    crate::download::Prefs::ler(&raiz).pastas_de_jogos(&raiz)
}

fn ha(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_dir())
}

/// As pastas. As do Matrix, só as que existem.
pub fn pastas() -> Vec<Lugar> {
    let lugar = |grupo, nome: &str, caminho: PathBuf, sinal| Lugar { grupo, nome: nome.into(), caminho, sinal, espaco: None };
    let mut v: Vec<Lugar> = [
        ("Área de trabalho", FOLDERID_Desktop, "\u{E8FC}"),
        ("Downloads", FOLDERID_Downloads, "\u{E896}"),
        ("Documentos", FOLDERID_Documents, "\u{E8A5}"),
        ("Imagens", FOLDERID_Pictures, "\u{E8B9}"),
        ("Vídeos", FOLDERID_Videos, "\u{E714}"),
    ]
    .iter()
    .filter_map(|(n, id, s)| Some(lugar(Grupo::Seus, n, conhecida(id)?, *s)))
    .collect();
    let mut do_matrix = Vec::new();
    let jogos = dos_jogos();
    let varias = jogos.len() > 1;
    for p in jogos {
        // Duas pastas de jogos: a letra do disco diz qual é qual.
        let nome = if varias { format!("Jogos ({})", p.to_string_lossy().chars().take(2).collect::<String>()) } else { "Jogos".into() };
        do_matrix.push(lugar(Grupo::DoMatrix, &nome, p, "\u{E7FC}"));
    }
    do_matrix.push(lugar(Grupo::DoMatrix, "Saves da nuvem", crate::saves::pasta_todos(), "\u{E753}"));
    if let Some(p) = std::env::var_os("LOCALAPPDATA") {
        do_matrix.push(lugar(Grupo::DoMatrix, "Cópias dos saves", PathBuf::from(p).join(r"Vitrine\saves-backup"), "\u{E777}"));
    }
    if let Some(p) = conhecida(&FOLDERID_Pictures) {
        do_matrix.push(lugar(Grupo::DoMatrix, "Capturas", p.join("Vitrine"), "\u{E722}"));
    }
    if let Some(p) = conhecida(&FOLDERID_Videos) {
        do_matrix.push(lugar(Grupo::DoMatrix, "Clipes", p.join("Vitrine"), "\u{E786}"));
    }
    v.extend(do_matrix.into_iter().filter(|l| ha(&l.caminho)));
    v
}

const DA_REDE: u32 = 4;

/// Os discos, sem o espaço nem o nome: isto não espera por disco nenhum. Uma unidade de CD vazia também entra.
fn discos() -> Vec<(Lugar, bool)> {
    let quais = unsafe { GetLogicalDrives() };
    (0..26u32)
        .filter(|n| quais & 1 << n != 0)
        .map(|n| {
            let letra = (b'A' + n as u8) as char;
            let caminho = PathBuf::from(format!(r"{letra}:\"));
            let tipo = unsafe { GetDriveTypeW(PCWSTR(largo(&caminho).as_ptr())) };
            let (nome, sinal) = match tipo {
                2 => ("Removível", "\u{E88E}"),
                DA_REDE => ("Rede", "\u{E968}"),
                5 => ("CD ou DVD", "\u{E958}"),
                _ => ("Disco", "\u{EDA2}"),
            };
            (Lugar { grupo: Grupo::Discos, nome: format!("{nome} ({letra}:)"), caminho, sinal, espaco: None }, tipo == DA_REDE)
        })
        .collect()
}

fn largo(p: &Path) -> Vec<u16> {
    p.to_string_lossy().encode_utf16().chain(Some(0)).collect()
}

fn medir(l: &mut Lugar) {
    let raiz = largo(&l.caminho);
    let (mut livre, mut total, mut nome) = (0u64, 0u64, [0u16; 64]);
    unsafe {
        if GetDiskFreeSpaceExW(PCWSTR(raiz.as_ptr()), Some(&mut livre), Some(&mut total), None).is_ok() && total > 0 {
            l.espaco = Some((livre, total));
        }
        if GetVolumeInformationW(PCWSTR(raiz.as_ptr()), Some(&mut nome), None, None, None, None).is_ok() && nome[0] != 0 {
            let n = nome.iter().position(|c| *c == 0).unwrap_or(nome.len());
            let letra = l.caminho.to_string_lossy().chars().next().unwrap_or(' ');
            l.nome = format!("{} ({letra}:)", String::from_utf16_lossy(&nome[..n]));
        }
    }
}

/// Lê tudo e entrega a lista cada vez mais completa; a rede fica por último. Para se `dizer` devolver `false`.
pub fn levantar(dizer: impl Fn(Vec<Lugar>) -> bool) {
    crate::arquivos_motor::sem_perguntas();
    let mut v = pastas();
    let de = v.len();
    let (discos, na_rede): (Vec<Lugar>, Vec<bool>) = discos().into_iter().unzip();
    v.extend(discos);
    if !dizer(v.clone()) {
        return;
    }
    for quais in [false, true] {
        for (i, _) in na_rede.iter().enumerate().filter(|r| *r.1 == quais) {
            medir(&mut v[de + i]);
            if quais && !dizer(v.clone()) {
                return;
            }
        }
        if !quais && !dizer(v.clone()) {
            return;
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn os_lugares_e_os_discos_desta_maquina() {
        let vezes = std::cell::RefCell::new(Vec::new());
        levantar(|v| {
            vezes.borrow_mut().push(v);
            true
        });
        let vezes = vezes.into_inner();
        let (primeira, ultima) = (&vezes[0], vezes.last().unwrap());
        assert!(primeira.iter().all(|l| l.espaco.is_none()), "os discos aparecem antes de medidos");
        assert_eq!(primeira.len(), ultima.len());
        let c = ultima.iter().find(|l| l.caminho == Path::new(r"C:\")).expect("sem o C:");
        let (livre, total) = c.espaco.expect("sem o espaço do C:");
        assert!(livre < total && c.nome.ends_with("(C:)"));
        assert!(ultima.iter().filter(|l| l.grupo == Grupo::Seus).count() >= 4);
        assert!(ultima.iter().filter(|l| l.grupo == Grupo::DoMatrix).all(|l| l.caminho.is_dir()));
        assert!(ultima.is_sorted_by_key(|l| l.grupo as u8));
        let n = std::cell::Cell::new(0);
        levantar(|_| {
            n.set(n.get() + 1);
            false
        });
        assert_eq!(n.get(), 1, "largado, para");
    }
}
